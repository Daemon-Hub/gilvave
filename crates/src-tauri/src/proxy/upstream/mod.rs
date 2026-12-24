pub mod http;
pub mod https;
pub mod socks5;

use std::{
    fmt, io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use gilvave_core::proxy::{
    ManualProxy, ProxyEndpoint, ProxyFailure, ProxyHost, ProxyScheme, ProxySecret, ProxyUsername,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};

const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

pub trait ProxyIo: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> ProxyIo for T {}

pub type BoxedStream = Box<dyn ProxyIo>;

#[derive(Clone)]
pub struct ResolvedUpstream {
    pub endpoint: ProxyEndpoint,
    pub username: Option<ProxyUsername>,
    pub password: Option<ProxySecret>,
    pub strict: bool,
    pub server_host_override: Option<ProxyHost>,
}

impl ResolvedUpstream {
    pub fn from_manual(manual: &ManualProxy, password: Option<ProxySecret>) -> Self {
        Self {
            endpoint: manual.endpoint.clone(),
            username: manual.username.clone(),
            password,
            strict: manual.strict,
            server_host_override: manual.server_host_override.clone(),
        }
    }
}

impl fmt::Debug for ResolvedUpstream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedUpstream")
            .field("endpoint", &self.endpoint)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("strict", &self.strict)
            .field("server_host_override", &self.server_host_override)
            .finish()
    }
}

pub struct PrefixedStream<S> {
    inner: S,
    prefix: Vec<u8>,
    offset: usize,
}

impl<S> PrefixedStream<S> {
    pub fn new(inner: S, prefix: Vec<u8>) -> Self {
        Self {
            inner,
            prefix,
            offset: 0,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for PrefixedStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.offset < self.prefix.len() {
            let remaining = &self.prefix[self.offset..];
            let to_copy = remaining.len().min(buf.remaining());
            buf.put_slice(&remaining[..to_copy]);
            self.offset += to_copy;
            if self.offset == self.prefix.len() {
                self.prefix.clear();
                self.prefix.shrink_to_fit();
                self.offset = 0;
            }
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PrefixedStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

pub fn format_authority(host: &str, port: u16) -> String {
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    if bare.contains(':') {
        format!("[{bare}]:{port}")
    } else {
        format!("{bare}:{port}")
    }
}

pub async fn connect_via_upstream(
    upstream: &ResolvedUpstream,
    target_host: &str,
    target_port: u16,
) -> Result<BoxedStream, ProxyFailure> {
    let proxy_addr = (
        upstream.endpoint.host.as_str(),
        upstream.endpoint.port.get(),
    );
    let tcp = tokio::time::timeout(TCP_CONNECT_TIMEOUT, TcpStream::connect(proxy_addr))
        .await
        .map_err(|_| ProxyFailure::Timeout)?
        .map_err(|e| ProxyFailure::Unreachable {
            detail: format!("Failed connecting to proxy {}: {e}", upstream.endpoint),
        })?;

    let _ = tcp.set_nodelay(true);

    match upstream.endpoint.scheme {
        ProxyScheme::Http => {
            http::handshake_http_connect(tcp, upstream, target_host, target_port).await
        }
        ProxyScheme::Https => {
            https::connect_https_proxy(tcp, upstream, target_host, target_port).await
        }
        ProxyScheme::Socks5 => {
            socks5::handshake_socks5(tcp, upstream, target_host, target_port).await
        }
    }
}
