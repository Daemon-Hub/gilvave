use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use gilvave_core::{
    error::{ErrorCode, ErrorInfo},
    settings::{BASE_HTTP_URL, BASE_WS_URL},
};

const ALLOWED_EXTERNAL_PORTS: [u16; 3] = [443, 3478, 5349];

#[derive(Debug, Clone)]
pub struct TargetPolicy {
    allowlist: Vec<(String, u16)>,
}

impl TargetPolicy {
    pub fn from_compiled_endpoints() -> Self {
        let mut allowlist = Vec::with_capacity(2);
        for raw in [BASE_HTTP_URL, BASE_WS_URL] {
            if let Ok(parsed) = url::Url::parse(raw)
                && let Some(host) = parsed.host_str()
                && let Some(port) = parsed.port_or_known_default()
            {
                let bare = strip_ipv6_brackets(host).to_ascii_lowercase();
                if !allowlist.iter().any(|(h, p)| h == &bare && *p == port) {
                    allowlist.push((bare, port));
                }
            }
        }
        Self { allowlist }
    }

    #[cfg(test)]
    pub fn with_allowlist(entries: Vec<(String, u16)>) -> Self {
        let allowlist = entries
            .into_iter()
            .map(|(h, p)| (strip_ipv6_brackets(&h).to_ascii_lowercase(), p))
            .collect();
        Self { allowlist }
    }

    pub fn is_compiled_server(&self, host: &str, port: u16) -> bool {
        let bare_lower = strip_ipv6_brackets(host.trim()).to_ascii_lowercase();
        self.allowlist.iter().any(|(allowed_host, allowed_port)| {
            *allowed_host == bare_lower && *allowed_port == port
        })
    }

    pub fn check_target(&self, host: &str, port: u16) -> Result<(), ErrorInfo> {
        let trimmed = host.trim();
        if trimmed.is_empty() || trimmed.len() > 253 {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyPolicyDenied,
                "Invalid target host length",
            ));
        }
        if trimmed
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || b.is_ascii_whitespace())
        {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyPolicyDenied,
                "Target host contains forbidden characters",
            ));
        }
        if port == 0 {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyPolicyDenied,
                "Target port 0 is forbidden",
            ));
        }

        let bare_lower = strip_ipv6_brackets(trimmed).to_ascii_lowercase();
        if self.allowlist.iter().any(|(allowed_host, allowed_port)| {
            *allowed_host == bare_lower && *allowed_port == port
        }) {
            return Ok(());
        }

        if bare_lower == "localhost" || bare_lower.ends_with(".localhost") {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyPolicyDenied,
                "Localhost target is blocked by bridge policy",
            ));
        }

        if let Ok(ip) = bare_lower.parse::<IpAddr>()
            && is_forbidden_ip(ip)
        {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyPolicyDenied,
                "Private or loopback target IP is blocked by bridge policy",
            ));
        }

        if !ALLOWED_EXTERNAL_PORTS.contains(&port) {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyPolicyDenied,
                format!("Target port {port} is not allowed through bridge"),
            ));
        }

        Ok(())
    }
}

fn strip_ipv6_brackets(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host)
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_forbidden_v4(mapped);
            }
            is_forbidden_v6(v6)
        }
    }
}

fn is_forbidden_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_unspecified()
        // 0.0.0.0/8 ("this network")
        || o[0] == 0
        // 100.64.0.0/10 (CGNAT)
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
        // 198.18.0.0/15 (benchmarking)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
}

fn is_forbidden_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // fc00::/7 (Unique Local)
        || (s[0] & 0xfe00) == 0xfc00
        // fe80::/10 (Link-Local)
        || (s[0] & 0xffc0) == 0xfe80
}
