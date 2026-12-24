#[cfg(test)]
mod tests;
mod types;
mod uri;

pub use types::{
    ManualProxy, ProxyEndpoint, ProxyFailure, ProxyHost, ProxyMode, ProxyPasswordChange,
    ProxySaveResult, ProxyScheme, ProxySecret, ProxySettingsView, ProxyStatus, ProxyTestResult,
    ProxyUsername,
};
pub use uri::{ParsedProxyUri, parse_proxy_uri};
