use std::num::NonZeroU16;

use crate::error::{ErrorCode, ErrorInfo};

use super::types::{ProxyEndpoint, ProxyHost, ProxyScheme, ProxySecret, ProxyUsername};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedProxyUri {
    pub endpoint: ProxyEndpoint,
    pub username: Option<ProxyUsername>,
    pub password: Option<ProxySecret>,
}

pub fn parse_proxy_uri(input: &str) -> Result<ParsedProxyUri, ErrorInfo> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ErrorInfo::from_code(
            ErrorCode::ProxyInvalidHost,
            "Proxy URI cannot be empty",
        ));
    }

    let (scheme, rest) = if let Some((raw_scheme, after_sep)) = trimmed.split_once("://") {
        let scheme = match raw_scheme.to_ascii_lowercase().as_str() {
            "http" => ProxyScheme::Http,
            "https" => ProxyScheme::Https,
            "socks5" | "socks5h" => ProxyScheme::Socks5,
            _ => {
                return Err(ErrorInfo::from_code(
                    ErrorCode::ProxyInvalidHost,
                    "Unsupported proxy scheme (expected http, https, or socks5)",
                ));
            }
        };
        (scheme, after_sep)
    } else {
        (ProxyScheme::Http, trimmed)
    };

    let authority_part = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority_part.is_empty() {
        return Err(ErrorInfo::from_code(
            ErrorCode::ProxyInvalidHost,
            "Missing proxy host",
        ));
    }

    let (creds_part, host_port_part) = match authority_part.rsplit_once('@') {
        Some((creds, hp)) => (Some(creds), hp),
        None => (None, authority_part),
    };

    let (username, password) = if let Some(creds) = creds_part {
        let (raw_user, raw_pass) = match creds.split_once(':') {
            Some((u, p)) => (u, Some(p)),
            None => (creds, None),
        };
        let decoded_user = percent_decode(raw_user)?;
        let user = if decoded_user.is_empty() {
            None
        } else {
            Some(ProxyUsername::try_new(&decoded_user)?)
        };
        let pass = match raw_pass {
            Some(p) if !p.is_empty() => Some(ProxySecret::try_new(percent_decode(p)?)?),
            _ => None,
        };
        (user, pass)
    } else {
        (None, None)
    };

    let (host_str, port_opt) = split_host_port(host_port_part)?;
    let host = ProxyHost::try_new(host_str)?;
    let raw_port = match port_opt {
        Some(p_str) => {
            let p = p_str.parse::<u16>().map_err(|_| {
                ErrorInfo::from_code(ErrorCode::ProxyInvalidPort, "Invalid proxy port number")
            })?;
            NonZeroU16::new(p).ok_or_else(|| {
                ErrorInfo::from_code(ErrorCode::ProxyInvalidPort, "Proxy port cannot be 0")
            })?
        }
        None => NonZeroU16::new(scheme.default_port()).ok_or_else(|| {
            ErrorInfo::from_code(ErrorCode::ProxyInvalidPort, "Invalid default port")
        })?,
    };

    Ok(ParsedProxyUri {
        endpoint: ProxyEndpoint {
            scheme,
            host,
            port: raw_port,
        },
        username,
        password,
    })
}

fn split_host_port(input: &str) -> Result<(&str, Option<&str>), ErrorInfo> {
    if let Some(after_bracket) = input.strip_prefix('[') {
        let (ipv6, rest) = after_bracket.split_once(']').ok_or_else(|| {
            ErrorInfo::from_code(ErrorCode::ProxyInvalidHost, "Unclosed IPv6 bracket in host")
        })?;
        if rest.is_empty() {
            Ok((ipv6, None))
        } else if let Some(port) = rest.strip_prefix(':') {
            Ok((ipv6, Some(port)))
        } else {
            Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidHost,
                "Unexpected characters after IPv6 host",
            ))
        }
    } else if let Some((h, p)) = input.rsplit_once(':') {
        if h.contains(':') {
            Ok((input, None))
        } else {
            Ok((h, Some(p)))
        }
    } else {
        Ok((input, None))
    }
}

fn percent_decode(input: &str) -> Result<String, ErrorInfo> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(ErrorInfo::from_code(
                    ErrorCode::ProxyInvalidCredentials,
                    "Incomplete percent-encoding in proxy credentials",
                ));
            }
            let hi = hex_nibble(bytes[i + 1]).ok_or_else(|| {
                ErrorInfo::from_code(
                    ErrorCode::ProxyInvalidCredentials,
                    "Invalid hex digit in proxy credentials",
                )
            })?;
            let lo = hex_nibble(bytes[i + 2]).ok_or_else(|| {
                ErrorInfo::from_code(
                    ErrorCode::ProxyInvalidCredentials,
                    "Invalid hex digit in proxy credentials",
                )
            })?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| {
        ErrorInfo::from_code(
            ErrorCode::ProxyInvalidCredentials,
            "Proxy credentials contain invalid UTF-8",
        )
    })
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
