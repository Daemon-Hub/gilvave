use std::{net::IpAddr, time::Duration};

use gilvave_core::proxy::ProxyFailure;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

use super::{BoxedStream, ResolvedUpstream};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn handshake_socks5(
    mut stream: TcpStream,
    upstream: &ResolvedUpstream,
    target_host: &str,
    target_port: u16,
) -> Result<BoxedStream, ProxyFailure> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        let has_username = upstream.username.is_some();
        let greeting: &[u8] = if has_username {
            &[0x05, 0x02, 0x00, 0x02]
        } else {
            &[0x05, 0x01, 0x00]
        };

        stream
            .write_all(greeting)
            .await
            .map_err(|e| ProxyFailure::Unreachable {
                detail: format!("Failed writing SOCKS5 greeting: {e}"),
            })?;

        let mut method_resp = [0u8; 2];
        stream
            .read_exact(&mut method_resp)
            .await
            .map_err(|e| ProxyFailure::Unreachable {
                detail: format!("Failed reading SOCKS5 method response: {e}"),
            })?;

        if method_resp[0] != 0x05 {
            return Err(ProxyFailure::Unreachable {
                detail: "Invalid SOCKS5 version in greeting reply".to_string(),
            });
        }

        match method_resp[1] {
            0x00 => {}
            0x02 => {
                let Some(username) = upstream.username.as_ref() else {
                    return Err(ProxyFailure::AuthFailed);
                };
                let user_bytes = username.as_str().as_bytes();
                let pass_bytes = upstream
                    .password
                    .as_ref()
                    .map(|p| p.expose().as_bytes())
                    .unwrap_or_default();

                if user_bytes.len() > 255 || pass_bytes.len() > 255 {
                    return Err(ProxyFailure::AuthFailed);
                }

                let mut auth_req = Vec::with_capacity(3 + user_bytes.len() + pass_bytes.len());
                auth_req.push(0x01);
                auth_req.push(user_bytes.len() as u8);
                auth_req.extend_from_slice(user_bytes);
                auth_req.push(pass_bytes.len() as u8);
                auth_req.extend_from_slice(pass_bytes);

                stream
                    .write_all(&auth_req)
                    .await
                    .map_err(|e| ProxyFailure::Unreachable {
                        detail: format!("Failed writing SOCKS5 auth request: {e}"),
                    })?;

                let mut auth_resp = [0u8; 2];
                stream
                    .read_exact(&mut auth_resp)
                    .await
                    .map_err(|e| ProxyFailure::Unreachable {
                        detail: format!("Failed reading SOCKS5 auth response: {e}"),
                    })?;

                if auth_resp[0] != 0x01 || auth_resp[1] != 0x00 {
                    return Err(ProxyFailure::AuthFailed);
                }
            }
            0xff => return Err(ProxyFailure::AuthFailed),
            other => {
                return Err(ProxyFailure::Unreachable {
                    detail: format!("Unsupported SOCKS5 auth method {other:#x}"),
                });
            }
        }

        let bare_host = target_host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(target_host);

        let mut connect_req = Vec::with_capacity(7 + bare_host.len());
        connect_req.extend_from_slice(&[0x05, 0x01, 0x00]);

        if let Ok(ip) = bare_host.parse::<IpAddr>() {
            match ip {
                IpAddr::V4(v4) => {
                    connect_req.push(0x01);
                    connect_req.extend_from_slice(&v4.octets());
                }
                IpAddr::V6(v6) => {
                    connect_req.push(0x04);
                    connect_req.extend_from_slice(&v6.octets());
                }
            }
        } else {
            let domain_bytes = bare_host.as_bytes();
            if domain_bytes.is_empty() || domain_bytes.len() > 255 {
                return Err(ProxyFailure::PolicyDenied {
                    detail: "Target hostname exceeds SOCKS5 domain length limit".to_string(),
                });
            }
            // Send ATYP=DOMAIN so DNS resolution always happens on the proxy side.
            connect_req.push(0x03);
            connect_req.push(domain_bytes.len() as u8);
            connect_req.extend_from_slice(domain_bytes);
        }
        connect_req.extend_from_slice(&target_port.to_be_bytes());

        stream
            .write_all(&connect_req)
            .await
            .map_err(|e| ProxyFailure::Unreachable {
                detail: format!("Failed writing SOCKS5 CONNECT request: {e}"),
            })?;
        stream
            .flush()
            .await
            .map_err(|e| ProxyFailure::Unreachable {
                detail: format!("Failed flushing SOCKS5 CONNECT request: {e}"),
            })?;

        let mut reply_hdr = [0u8; 4];
        stream
            .read_exact(&mut reply_hdr)
            .await
            .map_err(|e| ProxyFailure::Unreachable {
                detail: format!("Failed reading SOCKS5 CONNECT reply: {e}"),
            })?;

        if reply_hdr[0] != 0x05 {
            return Err(ProxyFailure::Unreachable {
                detail: "Invalid SOCKS5 version in CONNECT reply".to_string(),
            });
        }
        if reply_hdr[1] != 0x00 {
            return Err(ProxyFailure::Unreachable {
                detail: format!("SOCKS5 CONNECT rejected with code {:#x}", reply_hdr[1]),
            });
        }

        match reply_hdr[3] {
            0x01 => {
                let mut skip = [0u8; 6];
                stream
                    .read_exact(&mut skip)
                    .await
                    .map_err(|e| ProxyFailure::Unreachable {
                        detail: format!("Failed draining SOCKS5 IPv4 bind address: {e}"),
                    })?;
            }
            0x03 => {
                let mut len = [0u8; 1];
                stream
                    .read_exact(&mut len)
                    .await
                    .map_err(|e| ProxyFailure::Unreachable {
                        detail: format!("Failed reading SOCKS5 domain bind length: {e}"),
                    })?;
                let mut skip = vec![0u8; len[0] as usize + 2];
                stream
                    .read_exact(&mut skip)
                    .await
                    .map_err(|e| ProxyFailure::Unreachable {
                        detail: format!("Failed draining SOCKS5 domain bind address: {e}"),
                    })?;
            }
            0x04 => {
                let mut skip = [0u8; 18];
                stream
                    .read_exact(&mut skip)
                    .await
                    .map_err(|e| ProxyFailure::Unreachable {
                        detail: format!("Failed draining SOCKS5 IPv6 bind address: {e}"),
                    })?;
            }
            atyp => {
                return Err(ProxyFailure::Unreachable {
                    detail: format!("Invalid SOCKS5 ATYP {atyp:#x} in reply"),
                });
            }
        }

        Ok(Box::new(stream) as BoxedStream)
    })
    .await
    .map_err(|_| ProxyFailure::Timeout)?
}
