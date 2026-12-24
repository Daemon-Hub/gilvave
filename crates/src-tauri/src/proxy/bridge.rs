use std::{
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gilvave_core::proxy::{ProxyFailure, ProxyStatus};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
};

use super::{
    peer_check::is_authorized_local_peer,
    policy::TargetPolicy,
    upstream::{ResolvedUpstream, connect_via_upstream, http::find_header_end},
};

const MAX_CLIENT_HEADER_BYTES: usize = 8192;
const CLIENT_HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const TUNNEL_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_CONCURRENT_TUNNELS: usize = 128;

pub struct BridgeHandle {
    pub port: u16,
    shutdown_tx: watch::Sender<bool>,
}

impl BridgeHandle {
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

impl Drop for BridgeHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn start_bridge(
    upstream_rx: watch::Receiver<Option<ResolvedUpstream>>,
    policy: Arc<TargetPolicy>,
    status_cb: Arc<dyn Fn(ProxyStatus) + Send + Sync>,
) -> Result<BridgeHandle, String> {
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed binding local proxy bridge on 127.0.0.1: {e}"))?;
    std_listener
        .set_nonblocking(true)
        .map_err(|e| format!("Failed configuring non-blocking proxy bridge socket: {e}"))?;

    let port = std_listener
        .local_addr()
        .map_err(|e| format!("Failed querying local proxy bridge port: {e}"))?
        .port();

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let loop_fut = async move {
        let listener = match TcpListener::from_std(std_listener) {
            Ok(l) => l,
            Err(err) => {
                tracing::error!(?err, "Failed converting proxy bridge listener to Tokio");
                return;
            }
        };
        run_accept_loop(listener, port, upstream_rx, policy, status_cb, shutdown_rx).await;
    };

    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(loop_fut);
    } else {
        tauri::async_runtime::spawn(loop_fut);
    }

    Ok(BridgeHandle { port, shutdown_tx })
}

async fn run_accept_loop(
    listener: TcpListener,
    local_port: u16,
    upstream_rx: watch::Receiver<Option<ResolvedUpstream>>,
    policy: Arc<TargetPolicy>,
    status_cb: Arc<dyn Fn(ProxyStatus) + Send + Sync>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_TUNNELS));

    loop {
        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, peer_addr)) => {
                        let Ok(permit) = semaphore.clone().try_acquire_owned() else {
                            drop(stream);
                            continue;
                        };
                        let upstream_rx = upstream_rx.clone();
                        let policy = Arc::clone(&policy);
                        let status_cb = Arc::clone(&status_cb);
                        tokio::spawn(async move {
                            let _permit = permit;
                            handle_client(stream, peer_addr, local_port, upstream_rx, policy, status_cb).await;
                        });
                    }
                    Err(err) => {
                        tracing::warn!(?err, "Proxy bridge accept failed");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
}

async fn handle_client(
    mut client: TcpStream,
    peer_addr: SocketAddr,
    local_port: u16,
    upstream_rx: watch::Receiver<Option<ResolvedUpstream>>,
    policy: Arc<TargetPolicy>,
    status_cb: Arc<dyn Fn(ProxyStatus) + Send + Sync>,
) {
    if !peer_addr.ip().is_loopback() || !is_authorized_local_peer(peer_addr.port(), local_port) {
        let _ = write_http_error(&mut client, 403, "Forbidden", "Unauthorized local peer").await;
        return;
    }

    let _ = client.set_nodelay(true);

    let (buf, header_end) = match read_client_headers(&mut client).await {
        Ok(res) => res,
        Err(ClientReadError::Timeout) => {
            let _ =
                write_http_error(&mut client, 408, "Request Timeout", "Header read timeout").await;
            return;
        }
        Err(ClientReadError::TooLarge) => {
            let _ = write_http_error(
                &mut client,
                431,
                "Request Header Fields Too Large",
                "Headers exceed 8 KiB",
            )
            .await;
            return;
        }
        Err(ClientReadError::ClosedOrIo) => return,
    };

    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut req = httparse::Request::new(&mut headers);
    let parsed_complete = matches!(
        req.parse(&buf[..header_end]),
        Ok(httparse::Status::Complete(_))
    );
    if !parsed_complete {
        let _ = write_http_error(&mut client, 400, "Bad Request", "Malformed HTTP request").await;
        return;
    }

    let method = req.method.unwrap_or("");
    if !method.eq_ignore_ascii_case("CONNECT") {
        let _ = write_http_error(
            &mut client,
            405,
            "Method Not Allowed",
            "Only CONNECT tunneling is permitted",
        )
        .await;
        return;
    }

    let Some((target_host, target_port)) = req.path.and_then(parse_connect_authority) else {
        let _ =
            write_http_error(&mut client, 400, "Bad Request", "Invalid CONNECT authority").await;
        return;
    };

    if let Err(policy_err) = policy.check_target(target_host, target_port) {
        let _ = write_http_error(&mut client, 403, "Forbidden", policy_err.message()).await;
        return;
    }

    let upstream = upstream_rx.borrow().clone();
    let Some(upstream) = upstream else {
        status_cb(ProxyStatus::Unreachable {
            failure: ProxyFailure::Unreachable {
                detail: "Proxy upstream is not configured".to_string(),
            },
        });
        let _ = write_http_error(
            &mut client,
            502,
            "Bad Gateway",
            "Proxy upstream is unavailable",
        )
        .await;
        return;
    };

    let effective_host = if policy.is_compiled_server(target_host, target_port) {
        upstream
            .server_host_override
            .as_ref()
            .map_or(target_host, |ov| ov.as_str())
    } else {
        target_host
    };

    let scheme = upstream.endpoint.scheme;
    match connect_via_upstream(&upstream, effective_host, target_port).await {
        Ok(mut upstream_io) => {
            if client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .is_err()
                || client.flush().await.is_err()
            {
                return;
            }

            let leftover = &buf[header_end..];
            if !leftover.is_empty()
                && (upstream_io.write_all(leftover).await.is_err()
                    || upstream_io.flush().await.is_err())
            {
                return;
            }

            status_cb(ProxyStatus::Active { scheme });
            relay_with_idle_timeout(client, upstream_io).await;
        }
        Err(failure) => {
            let is_timeout = matches!(failure, ProxyFailure::Timeout);
            status_cb(ProxyStatus::Unreachable { failure });
            if is_timeout {
                let _ =
                    write_http_error(&mut client, 504, "Gateway Timeout", "Proxy timed out").await;
            } else {
                let _ = write_http_error(&mut client, 502, "Bad Gateway", "Upstream proxy failed")
                    .await;
            }
        }
    }
}

enum ClientReadError {
    Timeout,
    TooLarge,
    ClosedOrIo,
}

async fn read_client_headers(client: &mut TcpStream) -> Result<(Vec<u8>, usize), ClientReadError> {
    tokio::time::timeout(CLIENT_HEADER_TIMEOUT, async {
        let mut buf = Vec::with_capacity(512);
        let mut chunk = [0u8; 1024];
        loop {
            if let Some(end) = find_header_end(&buf) {
                return Ok((buf, end));
            }
            if buf.len() >= MAX_CLIENT_HEADER_BYTES {
                return Err(ClientReadError::TooLarge);
            }
            let n = client
                .read(&mut chunk)
                .await
                .map_err(|_| ClientReadError::ClosedOrIo)?;
            if n == 0 {
                return Err(ClientReadError::ClosedOrIo);
            }
            buf.extend_from_slice(&chunk[..n]);
        }
    })
    .await
    .map_err(|_| ClientReadError::Timeout)?
}

fn parse_connect_authority(authority: &str) -> Option<(&str, u16)> {
    let trimmed = authority.trim();
    if let Some(after_open) = trimmed.strip_prefix('[') {
        let (ipv6, rest) = after_open.split_once(']')?;
        let port_str = rest.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok().filter(|&p| p > 0)?;
        Some((ipv6, port))
    } else {
        let (host, port_str) = trimmed.rsplit_once(':')?;
        if host.is_empty() || host.contains(':') {
            return None;
        }
        let port = port_str.parse::<u16>().ok().filter(|&p| p > 0)?;
        Some((host, port))
    }
}

async fn write_http_error(
    client: &mut TcpStream,
    code: u16,
    reason: &str,
    body: &str,
) -> io::Result<()> {
    let payload = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    client.write_all(payload.as_bytes()).await?;
    client.flush().await
}

async fn relay_with_idle_timeout<U>(client: TcpStream, upstream: U)
where
    U: AsyncRead + AsyncWrite + Unpin,
{
    let last_active = Arc::new(AtomicU64::new(now_epoch_secs()));
    let mut tracked_client = IdleTrackedStream {
        inner: client,
        last_active: Arc::clone(&last_active),
    };
    let mut tracked_upstream = IdleTrackedStream {
        inner: upstream,
        last_active: Arc::clone(&last_active),
    };

    let idle_watchdog = async {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let elapsed = now_epoch_secs().saturating_sub(last_active.load(Ordering::Relaxed));
            if elapsed >= TUNNEL_IDLE_TIMEOUT.as_secs() {
                break;
            }
        }
    };

    tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut tracked_client, &mut tracked_upstream) => {}
        _ = idle_watchdog => {}
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct IdleTrackedStream<S> {
    inner: S,
    last_active: Arc<AtomicU64>,
}

impl<S: AsyncRead + Unpin> AsyncRead for IdleTrackedStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let res = Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(&res, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            self.last_active.store(now_epoch_secs(), Ordering::Relaxed);
        }
        res
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for IdleTrackedStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let res = Pin::new(&mut self.inner).poll_write(cx, buf);
        if matches!(&res, Poll::Ready(Ok(n)) if *n > 0) {
            self.last_active.store(now_epoch_secs(), Ordering::Relaxed);
        }
        res
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
