use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gilvave_core::proxy::ProxyFailure;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::{BoxedStream, PrefixedStream, ResolvedUpstream, format_authority};

const MAX_CONNECT_RESPONSE_BYTES: usize = 8192;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn handshake_http_connect<S>(
    mut stream: S,
    upstream: &ResolvedUpstream,
    target_host: &str,
    target_port: u16,
) -> Result<BoxedStream, ProxyFailure>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let authority = format_authority(target_host, target_port);
    let mut request = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: Keep-Alive\r\n"
    );

    if let Some(username) = upstream.username.as_ref() {
        let pass = upstream
            .password
            .as_ref()
            .map(|p| p.expose())
            .unwrap_or_default();
        let raw_creds = format!("{}:{pass}", username.as_str());
        let encoded = STANDARD.encode(raw_creds.as_bytes());
        request.push_str("Proxy-Authorization: Basic ");
        request.push_str(&encoded);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");

    tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|e| ProxyFailure::Unreachable {
                detail: format!("Failed writing HTTP CONNECT request: {e}"),
            })?;
        stream
            .flush()
            .await
            .map_err(|e| ProxyFailure::Unreachable {
                detail: format!("Failed flushing HTTP CONNECT request: {e}"),
            })?;

        let mut buf = Vec::with_capacity(512);
        let mut chunk = [0u8; 1024];
        let header_end = loop {
            if let Some(pos) = find_header_end(&buf) {
                break pos;
            }
            if buf.len() >= MAX_CONNECT_RESPONSE_BYTES {
                return Err(ProxyFailure::Unreachable {
                    detail: "HTTP proxy CONNECT response exceeded 8 KiB".to_string(),
                });
            }
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| ProxyFailure::Unreachable {
                    detail: format!("Failed reading HTTP proxy response: {e}"),
                })?;
            if n == 0 {
                return Err(ProxyFailure::Unreachable {
                    detail: "HTTP proxy closed connection during CONNECT handshake".to_string(),
                });
            }
            buf.extend_from_slice(&chunk[..n]);
        };

        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut resp = httparse::Response::new(&mut headers);
        match resp.parse(&buf[..header_end]) {
            Ok(httparse::Status::Complete(_)) => {}
            Ok(httparse::Status::Partial) => {
                return Err(ProxyFailure::Unreachable {
                    detail: "Incomplete HTTP proxy response".to_string(),
                });
            }
            Err(err) => {
                return Err(ProxyFailure::Unreachable {
                    detail: format!("Invalid HTTP proxy response: {err}"),
                });
            }
        }

        let code = resp.code.unwrap_or(0);
        if (200..=299).contains(&code) {
            let leftover = buf[header_end..].to_vec();
            Ok(Box::new(PrefixedStream::new(stream, leftover)) as BoxedStream)
        } else if code == 407 {
            Err(ProxyFailure::AuthFailed)
        } else {
            let reason = resp.reason.unwrap_or("Unexpected status");
            Err(ProxyFailure::Unreachable {
                detail: format!("HTTP proxy returned {code} {reason}"),
            })
        }
    })
    .await
    .map_err(|_| ProxyFailure::Timeout)?
}

pub fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|idx| idx + 4)
}
