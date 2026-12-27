#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod bridge_tests {
    use std::{
        num::NonZeroU16,
        sync::{Arc, Mutex},
    };

    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use gilvave_core::proxy::{
        ManualProxy, ProxyEndpoint, ProxyHost, ProxyScheme, ProxySecret, ProxyStatus, ProxyUsername,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::watch,
    };

    use crate::proxy::{
        bridge::start_bridge,
        policy::TargetPolicy,
        upstream::{ResolvedUpstream, http::find_header_end},
    };

    async fn spawn_echo_target() -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 256];
                    if let Ok(n) = sock.read(&mut buf).await
                        && n > 0
                    {
                        let _ = sock.write_all(&buf[..n]).await;
                    }
                });
            }
        });
        (port, handle)
    }

    async fn spawn_mock_http_proxy(
        expected_auth: Option<(&str, &str)>,
        forward_target_port: u16,
    ) -> (u16, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        let expected_hdr = expected_auth
            .map(|(u, p)| format!("Basic {}", STANDARD.encode(format!("{u}:{p}").as_bytes())));
        let seen_targets = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen_targets);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let expected = expected_hdr.clone();
                let seen = Arc::clone(&seen_clone);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 512];
                    let end = loop {
                        if let Some(pos) = find_header_end(&buf) {
                            break pos;
                        }
                        let n = client.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    };
                    let header_str = String::from_utf8_lossy(&buf[..end]);
                    if let Some(first_line) = header_str.lines().next()
                        && let Some(target) = first_line.split_whitespace().nth(1)
                    {
                        seen.lock().unwrap().push(target.to_string());
                    }
                    if let Some(ref exp) = expected {
                        let ok = header_str.lines().any(|line| {
                            line.to_ascii_lowercase()
                                .starts_with("proxy-authorization:")
                                && line.contains(exp.as_str())
                        });
                        if !ok {
                            let _ = client
                                .write_all(b"HTTP/1.1 407 Proxy Auth Required\r\nContent-Length: 0\r\n\r\n")
                                .await;
                            return;
                        }
                    }
                    let mut target = TcpStream::connect(("127.0.0.1", forward_target_port))
                        .await
                        .unwrap();
                    client
                        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                        .await
                        .unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut target).await;
                });
            }
        });
        (port, seen_targets, handle)
    }

    async fn spawn_mock_socks5_proxy(
        expected_user: &str,
        expected_pass: &str,
        forward_target_port: u16,
    ) -> (u16, Arc<Mutex<Vec<u8>>>, tokio::task::JoinHandle<()>) {
        let seen_atyp = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen_atyp);
        let user_owned = expected_user.to_string();
        let pass_owned = expected_pass.to_string();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let seen = Arc::clone(&seen_clone);
                let user = user_owned.clone();
                let pass = pass_owned.clone();
                tokio::spawn(async move {
                    let mut hdr = [0u8; 2];
                    if client.read_exact(&mut hdr).await.is_err() {
                        return;
                    }
                    let mut methods = vec![0u8; hdr[1] as usize];
                    client.read_exact(&mut methods).await.unwrap();
                    client.write_all(&[0x05, 0x02]).await.unwrap();

                    let mut auth_ver = [0u8; 2];
                    client.read_exact(&mut auth_ver).await.unwrap();
                    let mut ubuf = vec![0u8; auth_ver[1] as usize];
                    client.read_exact(&mut ubuf).await.unwrap();
                    let mut plen = [0u8; 1];
                    client.read_exact(&mut plen).await.unwrap();
                    let mut pbuf = vec![0u8; plen[0] as usize];
                    client.read_exact(&mut pbuf).await.unwrap();

                    if ubuf != user.as_bytes() || pbuf != pass.as_bytes() {
                        let _ = client.write_all(&[0x01, 0x01]).await;
                        return;
                    }
                    client.write_all(&[0x01, 0x00]).await.unwrap();

                    let mut req = [0u8; 4];
                    client.read_exact(&mut req).await.unwrap();
                    seen.lock().unwrap().push(req[3]);
                    match req[3] {
                        0x03 => {
                            let mut dlen = [0u8; 1];
                            client.read_exact(&mut dlen).await.unwrap();
                            let mut rest = vec![0u8; dlen[0] as usize + 2];
                            client.read_exact(&mut rest).await.unwrap();
                        }
                        0x01 => {
                            let mut rest = [0u8; 6];
                            client.read_exact(&mut rest).await.unwrap();
                        }
                        _ => return,
                    }

                    let mut target = TcpStream::connect(("127.0.0.1", forward_target_port))
                        .await
                        .unwrap();
                    client
                        .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
                        .await
                        .unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut target).await;
                });
            }
        });
        (port, seen_atyp, handle)
    }

    async fn send_bridge_raw(bridge_port: u16, raw: &[u8]) -> (String, Option<TcpStream>) {
        let mut s = TcpStream::connect(("127.0.0.1", bridge_port))
            .await
            .unwrap();
        s.write_all(raw).await.unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 512];
        loop {
            if let Some(end) = find_header_end(&buf) {
                let hdr = String::from_utf8_lossy(&buf[..end]).into_owned();
                return (hdr, Some(s));
            }
            let n = s.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                return (String::from_utf8_lossy(&buf).into_owned(), None);
            }
            buf.extend_from_slice(&tmp[..n]);
        }
    }

    #[tokio::test]
    async fn bridge_tunnels_http_proxy_with_auth_and_rejects_bad_password() {
        let (echo_port, echo_h) = spawn_echo_target().await;
        let (proxy_port, _seen, proxy_h) =
            spawn_mock_http_proxy(Some(("alice", "s3cr3t")), echo_port).await;

        let upstream = ResolvedUpstream::from_manual(
            &ManualProxy {
                endpoint: ProxyEndpoint {
                    scheme: ProxyScheme::Http,
                    host: ProxyHost::try_new("127.0.0.1").unwrap(),
                    port: NonZeroU16::new(proxy_port).unwrap(),
                },
                username: Some(ProxyUsername::try_new("alice").unwrap()),
                strict: true,
                server_host_override: None,
            },
            Some(ProxySecret::try_new("s3cr3t").unwrap()),
        );
        let (tx, rx) = watch::channel(Some(upstream));
        let policy = Arc::new(TargetPolicy::with_allowlist(vec![(
            "dev.gilvave.internal".to_string(),
            3131,
        )]));
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let statuses_cb = Arc::clone(&statuses);
        let bridge = start_bridge(
            rx,
            policy,
            Arc::new(move |st| statuses_cb.lock().unwrap().push(st)),
        )
        .unwrap();

        let (hdr, sock_opt) = send_bridge_raw(
            bridge.port,
            b"CONNECT dev.gilvave.internal:3131 HTTP/1.1\r\nHost: dev.gilvave.internal:3131\r\n\r\n",
        )
        .await;
        assert!(hdr.starts_with("HTTP/1.1 200"));
        let mut sock = sock_opt.unwrap();
        sock.write_all(b"ping").await.unwrap();
        let mut reply = [0u8; 4];
        sock.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"ping");

        // Wrong password must fail closed (502 + AuthFailed status, no direct fallback).
        let bad_upstream = ResolvedUpstream::from_manual(
            &ManualProxy {
                endpoint: ProxyEndpoint {
                    scheme: ProxyScheme::Http,
                    host: ProxyHost::try_new("127.0.0.1").unwrap(),
                    port: NonZeroU16::new(proxy_port).unwrap(),
                },
                username: Some(ProxyUsername::try_new("alice").unwrap()),
                strict: true,
                server_host_override: None,
            },
            Some(ProxySecret::try_new("wrong").unwrap()),
        );
        tx.send(Some(bad_upstream)).unwrap();
        let (hdr_bad, _) = send_bridge_raw(
            bridge.port,
            b"CONNECT dev.gilvave.internal:3131 HTTP/1.1\r\nHost: dev.gilvave.internal:3131\r\n\r\n",
        )
        .await;
        assert!(hdr_bad.starts_with("HTTP/1.1 502"));
        assert!(
            statuses
                .lock()
                .unwrap()
                .iter()
                .any(|s| matches!(s, ProxyStatus::Unreachable { .. }))
        );

        bridge.shutdown();
        proxy_h.abort();
        echo_h.abort();
    }

    #[tokio::test]
    async fn bridge_tunnels_socks5_with_remote_dns_and_enforces_policy() {
        let (echo_port, echo_h) = spawn_echo_target().await;
        let (socks_port, seen_atyp, socks_h) =
            spawn_mock_socks5_proxy("bob", "pass123", echo_port).await;

        let upstream = ResolvedUpstream::from_manual(
            &ManualProxy {
                endpoint: ProxyEndpoint {
                    scheme: ProxyScheme::Socks5,
                    host: ProxyHost::try_new("127.0.0.1").unwrap(),
                    port: NonZeroU16::new(socks_port).unwrap(),
                },
                username: Some(ProxyUsername::try_new("bob").unwrap()),
                strict: true,
                server_host_override: None,
            },
            Some(ProxySecret::try_new("pass123").unwrap()),
        );
        let (tx, rx) = watch::channel(Some(upstream));
        let policy = Arc::new(TargetPolicy::with_allowlist(vec![(
            "dev.gilvave.internal".to_string(),
            3131,
        )]));
        let bridge = start_bridge(rx, policy, Arc::new(|_| {})).unwrap();

        // Policy blocks non-CONNECT, private IPs, and non-allowlisted loopback.
        let (get_hdr, _) =
            send_bridge_raw(bridge.port, b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n").await;
        assert!(get_hdr.starts_with("HTTP/1.1 405"));

        for blocked in [
            "127.0.0.1:9999",
            "10.0.0.1:443",
            "192.168.1.1:443",
            "169.254.169.254:443",
            "example.com:80",
        ] {
            let req = format!("CONNECT {blocked} HTTP/1.1\r\nHost: {blocked}\r\n\r\n");
            let (hdr, _) = send_bridge_raw(bridge.port, req.as_bytes()).await;
            assert!(
                hdr.starts_with("HTTP/1.1 403"),
                "expected 403 for {blocked}, got {hdr}"
            );
        }

        // Allowlisted dev.gilvave.internal:3131 passes and uses SOCKS5 ATYP=0x03 (remote DNS).
        let (ok_hdr, sock_opt) = send_bridge_raw(
            bridge.port,
            b"CONNECT dev.gilvave.internal:3131 HTTP/1.1\r\nHost: dev.gilvave.internal:3131\r\n\r\n",
        )
        .await;
        assert!(ok_hdr.starts_with("HTTP/1.1 200"));
        let mut sock = sock_opt.unwrap();
        sock.write_all(b"pong").await.unwrap();
        let mut reply = [0u8; 4];
        sock.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"pong");
        assert_eq!(&*seen_atyp.lock().unwrap(), &[0x03]);

        // When upstream is removed (None), bridge fails closed with 502.
        tx.send(None).unwrap();
        let (down_hdr, _) = send_bridge_raw(
            bridge.port,
            b"CONNECT dev.gilvave.internal:3131 HTTP/1.1\r\nHost: dev.gilvave.internal:3131\r\n\r\n",
        )
        .await;
        assert!(down_hdr.starts_with("HTTP/1.1 502"));

        bridge.shutdown();
        socks_h.abort();
        echo_h.abort();
    }

    #[tokio::test]
    async fn bridge_rewrites_compiled_server_host_override_only() {
        let (echo_port, echo_h) = spawn_echo_target().await;
        let (proxy_port, seen_targets, proxy_h) = spawn_mock_http_proxy(None, echo_port).await;

        let upstream = ResolvedUpstream::from_manual(
            &ManualProxy {
                endpoint: ProxyEndpoint {
                    scheme: ProxyScheme::Http,
                    host: ProxyHost::try_new("127.0.0.1").unwrap(),
                    port: NonZeroU16::new(proxy_port).unwrap(),
                },
                username: None,
                strict: true,
                server_host_override: Some(ProxyHost::try_new("10.34.91.61").unwrap()),
            },
            None,
        );
        let (_tx, rx) = watch::channel(Some(upstream));
        let policy = Arc::new(TargetPolicy::with_allowlist(vec![(
            "dev.gilvave.internal".to_string(),
            3131,
        )]));
        let bridge = start_bridge(rx, policy, Arc::new(|_| {})).unwrap();

        // Compiled server target is rewritten to server_host_override.
        let (srv_hdr, _) = send_bridge_raw(
            bridge.port,
            b"CONNECT dev.gilvave.internal:3131 HTTP/1.1\r\nHost: dev.gilvave.internal:3131\r\n\r\n",
        )
        .await;
        assert!(srv_hdr.starts_with("HTTP/1.1 200"));

        // Non-server public target is NOT rewritten.
        let (ext_hdr, _) = send_bridge_raw(
            bridge.port,
            b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n",
        )
        .await;
        assert!(ext_hdr.starts_with("HTTP/1.1 200"));

        // Direct private target outside compiled server allowlist is still denied.
        let (priv_hdr, _) = send_bridge_raw(
            bridge.port,
            b"CONNECT 10.34.91.61:443 HTTP/1.1\r\nHost: 10.34.91.61:443\r\n\r\n",
        )
        .await;
        assert!(priv_hdr.starts_with("HTTP/1.1 403"));

        let recorded = seen_targets.lock().unwrap().clone();
        assert_eq!(
            recorded,
            vec![
                "10.34.91.61:3131".to_string(),
                "example.com:443".to_string()
            ]
        );

        bridge.shutdown();
        proxy_h.abort();
        echo_h.abort();
    }
}
