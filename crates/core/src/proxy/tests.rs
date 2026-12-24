#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroU16;

use super::*;

#[test]
fn host_rejects_control_chars_and_paths() {
    assert!(ProxyHost::try_new("").is_err());
    assert!(ProxyHost::try_new("   ").is_err());
    assert!(ProxyHost::try_new("proxy.example.com\r\nX: y").is_err());
    assert!(ProxyHost::try_new("proxy.example.com\0evil").is_err());
    assert!(ProxyHost::try_new("proxy.example.com/path").is_err());
    assert!(ProxyHost::try_new("user@proxy.example.com").is_err());
    assert!(ProxyHost::try_new("proxy.example.com:8080").is_err());
    let too_long = "a".repeat(254);
    assert!(ProxyHost::try_new(&too_long).is_err());
}

#[test]
fn host_allows_loopback_and_lan_and_normalizes_idn() {
    assert_eq!(
        ProxyHost::try_new("127.0.0.1").unwrap().as_str(),
        "127.0.0.1"
    );
    assert_eq!(
        ProxyHost::try_new("localhost").unwrap().as_str(),
        "localhost"
    );
    assert_eq!(ProxyHost::try_new("[::1]").unwrap().as_str(), "::1");
    assert_eq!(
        ProxyHost::try_new("192.168.43.1").unwrap().as_str(),
        "192.168.43.1"
    );

    let idn = ProxyHost::try_new("прокси.рф").unwrap();
    assert_eq!(idn.as_str(), "xn--h1adldfi.xn--p1ai");
    assert!(ProxyHost::is_idn_converted("прокси.рф", &idn));

    let ascii = ProxyHost::try_new("Proxy.Example.COM").unwrap();
    assert_eq!(ascii.as_str(), "proxy.example.com");
    assert!(!ProxyHost::is_idn_converted("Proxy.Example.COM", &ascii));
}

#[test]
fn credentials_validate_and_redact_debug() {
    assert!(ProxyUsername::try_new("").is_err());
    assert!(ProxyUsername::try_new("user:pass").is_err());
    assert!(ProxyUsername::try_new("user\r\n").is_err());
    assert!(ProxyUsername::try_new(&"u".repeat(256)).is_err());
    assert_eq!(ProxyUsername::try_new("alice").unwrap().as_str(), "alice");

    assert!(ProxySecret::try_new("").is_err());
    assert!(ProxySecret::try_new("p\n").is_err());
    assert!(ProxySecret::try_new("p\0").is_err());
    assert!(ProxySecret::try_new("p".repeat(256)).is_err());

    let secret = ProxySecret::try_new("super-secret-value").unwrap();
    assert_eq!(secret.expose(), "super-secret-value");
    let dbg = format!("{secret:?}");
    assert!(!dbg.contains("super-secret-value"));
    assert!(dbg.contains("REDACTED"));

    let change = ProxyPasswordChange::Set(secret);
    let change_dbg = format!("{change:?}");
    assert!(!change_dbg.contains("super-secret-value"));
    assert!(change_dbg.contains("REDACTED"));
}

#[test]
fn parse_proxy_uri_variants_and_errors() {
    let parsed = parse_proxy_uri("socks5://user%401:p%3Aass@127.0.0.1:10808").unwrap();
    assert_eq!(parsed.endpoint.scheme, ProxyScheme::Socks5);
    assert_eq!(parsed.endpoint.host.as_str(), "127.0.0.1");
    assert_eq!(parsed.endpoint.port.get(), 10808);
    assert_eq!(parsed.username.as_ref().map(|u| u.as_str()), Some("user@1"));
    assert_eq!(parsed.password.as_ref().map(|p| p.expose()), Some("p:ass"));

    let ipv6 = parse_proxy_uri("https://[::1]").unwrap();
    assert_eq!(ipv6.endpoint.scheme, ProxyScheme::Https);
    assert_eq!(ipv6.endpoint.host.as_str(), "::1");
    assert_eq!(ipv6.endpoint.port.get(), 443);
    assert_eq!(ipv6.endpoint.authority(), "[::1]:443");

    assert!(parse_proxy_uri("http://example.com:0").is_err());
    assert!(parse_proxy_uri("ftp://example.com:21").is_err());
}

#[test]
fn serde_roundtrip_and_backward_compat_server_host_override() {
    let mode = ProxyMode::Manual(ManualProxy {
        endpoint: ProxyEndpoint {
            scheme: ProxyScheme::Socks5,
            host: ProxyHost::try_new("127.0.0.1").unwrap(),
            port: NonZeroU16::new(1080).unwrap(),
        },
        username: Some(ProxyUsername::try_new("gilvave").unwrap()),
        strict: true,
        server_host_override: Some(ProxyHost::try_new("10.34.91.61").unwrap()),
    });
    let json = serde_json::to_string(&mode).unwrap();
    let decoded: ProxyMode = serde_json::from_str(&json).unwrap();
    assert_eq!(mode, decoded);

    // Omitted server_host_override must deserialize cleanly as None.
    let legacy_json = r#"{"mode":"manual","endpoint":{"scheme":"http","host":"127.0.0.1","port":8080},"strict":true}"#;
    let legacy: ProxyMode = serde_json::from_str(legacy_json).unwrap();
    match legacy {
        ProxyMode::Manual(m) => assert!(m.server_host_override.is_none()),
        _ => panic!("expected Manual"),
    }

    let bad_json =
        r#"{"mode":"manual","endpoint":{"scheme":"http","host":"bad\nhost","port":8080}}"#;
    assert!(serde_json::from_str::<ProxyMode>(bad_json).is_err());
}
