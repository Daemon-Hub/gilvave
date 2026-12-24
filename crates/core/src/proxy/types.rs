use std::{fmt, net::IpAddr, num::NonZeroU16, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use crate::error::{ErrorCode, ErrorInfo};

const MAX_HOST_LEN: usize = 253;
const MAX_CREDENTIAL_LEN: usize = 255;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyScheme {
    Http,
    Https,
    Socks5,
}

impl ProxyScheme {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 => "socks5",
        }
    }

    #[inline]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Http => 8080,
            Self::Https => 443,
            Self::Socks5 => 1080,
        }
    }
}

impl fmt::Display for ProxyScheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validated, IDNA-normalized host.
///
/// Explicitly allows loopback (`127.0.0.1`, `::1`, `localhost`) and LAN addresses
/// so users can connect through a local proxy running on the same device or hotspot.
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ProxyHost(Box<str>);

impl ProxyHost {
    pub fn try_new(raw: &str) -> Result<Self, ErrorInfo> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidHost,
                "Proxy host cannot be empty",
            ));
        }
        if trimmed.len() > MAX_HOST_LEN {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidHost,
                "Proxy host exceeds maximum length of 253 bytes",
            ));
        }
        if trimmed.bytes().any(|b| {
            b < 0x20
                || b == 0x7f
                || b.is_ascii_whitespace()
                || matches!(b, b'/' | b'\\' | b'@' | b'?' | b'#')
        }) {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidHost,
                "Proxy host contains forbidden characters",
            ));
        }

        let bare_ip_candidate = trimmed
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(trimmed);

        if let Ok(ip) = IpAddr::from_str(bare_ip_candidate) {
            return Ok(Self(ip.to_string().into_boxed_str()));
        }

        if trimmed.bytes().any(|b| matches!(b, b':' | b'[' | b']')) {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidHost,
                "Proxy host contains invalid IPv6 or port syntax",
            ));
        }

        let normalized = idna::domain_to_ascii_cow(trimmed.as_bytes(), idna::AsciiDenyList::URL)
            .map_err(|_| {
                ErrorInfo::from_code(
                    ErrorCode::ProxyInvalidHost,
                    "Proxy host is not a valid domain name",
                )
            })?;

        let ascii_host = normalized.trim_end_matches('.');
        if ascii_host.is_empty() || ascii_host.len() > MAX_HOST_LEN {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidHost,
                "Proxy host has invalid domain length",
            ));
        }

        for label in ascii_host.split('.') {
            if label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
            {
                return Err(ErrorInfo::from_code(
                    ErrorCode::ProxyInvalidHost,
                    "Proxy host contains an invalid DNS label",
                ));
            }
        }

        Ok(Self(ascii_host.to_ascii_lowercase().into_boxed_str()))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns true if the input contained non-ASCII characters or differed from its punycode form.
    pub fn is_idn_converted(raw: &str, normalized: &Self) -> bool {
        let trimmed = raw.trim().trim_end_matches('.');
        !trimmed.is_ascii() || !trimmed.eq_ignore_ascii_case(normalized.as_str())
    }
}

impl<'de> Deserialize<'de> for ProxyHost {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(&raw).map_err(|e| serde::de::Error::custom(e.message()))
    }
}

impl fmt::Debug for ProxyHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ProxyHost").field(&self.0).finish()
    }
}

impl fmt::Display for ProxyHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProxyEndpoint {
    pub scheme: ProxyScheme,
    pub host: ProxyHost,
    pub port: NonZeroU16,
}

impl ProxyEndpoint {
    pub fn authority(&self) -> String {
        let host = self.host.as_str();
        if host.contains(':') {
            format!("[{host}]:{}", self.port)
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

impl fmt::Display for ProxyEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}", self.scheme, self.authority())
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ProxyUsername(Box<str>);

impl ProxyUsername {
    pub fn try_new(raw: &str) -> Result<Self, ErrorInfo> {
        if raw.is_empty() {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidCredentials,
                "Proxy username cannot be empty",
            ));
        }
        if raw.len() > MAX_CREDENTIAL_LEN {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidCredentials,
                "Proxy username exceeds maximum length of 255 bytes",
            ));
        }
        if raw.bytes().any(|b| b < 0x20 || b == 0x7f || b == b':') {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidCredentials,
                "Proxy username contains forbidden characters",
            ));
        }
        Ok(Self(raw.to_string().into_boxed_str()))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for ProxyUsername {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(&raw).map_err(|e| serde::de::Error::custom(e.message()))
    }
}

impl fmt::Debug for ProxyUsername {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ProxyUsername").field(&self.0).finish()
    }
}

impl fmt::Display for ProxyUsername {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ProxySecret(Zeroizing<String>);

impl ProxySecret {
    pub fn try_new(raw: impl Into<String>) -> Result<Self, ErrorInfo> {
        let s = raw.into();
        if s.is_empty() {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidCredentials,
                "Proxy password cannot be empty",
            ));
        }
        if s.len() > MAX_CREDENTIAL_LEN {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidCredentials,
                "Proxy password exceeds maximum length of 255 bytes",
            ));
        }
        if s.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err(ErrorInfo::from_code(
                ErrorCode::ProxyInvalidCredentials,
                "Proxy password contains control characters",
            ));
        }
        Ok(Self(Zeroizing::new(s)))
    }

    #[inline]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ProxySecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProxySecret([REDACTED])")
    }
}

impl Serialize for ProxySecret {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ProxySecret {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(|e| serde::de::Error::custom(e.message()))
    }
}

const fn default_strict() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualProxy {
    pub endpoint: ProxyEndpoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<ProxyUsername>,
    #[serde(default = "default_strict")]
    pub strict: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_host_override: Option<ProxyHost>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    System,
    Direct,
    Manual(ManualProxy),
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
pub enum ProxyPasswordChange {
    #[default]
    Keep,
    Clear,
    Set(ProxySecret),
}

impl fmt::Debug for ProxyPasswordChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Keep => f.write_str("ProxyPasswordChange::Keep"),
            Self::Clear => f.write_str("ProxyPasswordChange::Clear"),
            Self::Set(_) => f.write_str("ProxyPasswordChange::Set([REDACTED])"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySettingsView {
    pub mode: ProxyMode,
    pub has_password: bool,
    #[serde(default)]
    pub platform_supported: bool,
    #[serde(default)]
    pub is_active_bridge: bool,
    #[serde(default)]
    pub bridge_port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProxyFailure {
    AuthFailed,
    Unreachable { detail: String },
    Timeout,
    TlsError { detail: String },
    PolicyDenied { detail: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProxyStatus {
    #[default]
    Inactive,
    Connecting,
    Active {
        scheme: ProxyScheme,
    },
    Unreachable {
        failure: ProxyFailure,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySaveResult {
    pub restart_required: bool,
    #[serde(default)]
    pub bridge_port: Option<u16>,
    pub status: ProxyStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyTestResult {
    pub latency_ms: u32,
}
