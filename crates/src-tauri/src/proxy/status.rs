use std::time::Instant;

use gilvave_core::{
    error::{ErrorCode, ErrorInfo},
    proxy::ProxyFailure,
    settings::BASE_HTTP_URL,
};

use super::upstream::{ResolvedUpstream, connect_via_upstream};

pub async fn test_proxy_connection(upstream: &ResolvedUpstream) -> Result<u32, ErrorInfo> {
    let parsed = url::Url::parse(BASE_HTTP_URL).map_err(|e| {
        ErrorInfo::from_code(
            ErrorCode::ProxyUnreachable,
            format!("Invalid compiled server URL: {e}"),
        )
    })?;
    let target_host = parsed
        .host_str()
        .ok_or_else(|| ErrorInfo::from_code(ErrorCode::ProxyUnreachable, "Missing server host"))?;
    let target_port = parsed
        .port_or_known_default()
        .ok_or_else(|| ErrorInfo::from_code(ErrorCode::ProxyUnreachable, "Missing server port"))?;

    let effective_host = upstream
        .server_host_override
        .as_ref()
        .map_or(target_host, |ov| ov.as_str());

    let started = Instant::now();
    let stream = connect_via_upstream(upstream, effective_host, target_port)
        .await
        .map_err(|failure| map_test_failure_to_error(failure, effective_host))?;

    if parsed.scheme() == "https" {
        crate::proxy::upstream::https::verify_tls_handshake(stream, target_host)
            .await
            .map_err(|failure| map_test_failure_to_error(failure, effective_host))?;
    }

    Ok(started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32)
}

fn map_test_failure_to_error(failure: ProxyFailure, effective_host: &str) -> ErrorInfo {
    let is_loopback = matches!(effective_host, "127.0.0.1" | "localhost" | "::1");
    if is_loopback
        && matches!(
            failure,
            ProxyFailure::Unreachable { .. } | ProxyFailure::Timeout
        )
    {
        return ErrorInfo::from_code(
            ErrorCode::ProxyUnreachable,
            "Клиент собран с адресом сервера 127.0.0.1, поэтому прокси стучится в localhost самого устройства. Укажите IP ПК в поле «Перенаправление адреса сервера» (например, 10.34.91.61) или соберите клиент с GILVAVE_HTTP_URL=https://dev.gilvave.internal:3131.",
        );
    }
    map_failure_to_error(failure)
}

pub fn map_failure_to_error(failure: ProxyFailure) -> ErrorInfo {
    match failure {
        ProxyFailure::AuthFailed => ErrorInfo::from_code(
            ErrorCode::ProxyAuthFailed,
            "Proxy authentication failed (check username or password)",
        ),
        ProxyFailure::Timeout => {
            ErrorInfo::from_code(ErrorCode::ProxyUnreachable, "Proxy connection timed out")
        }
        ProxyFailure::TlsError { detail } => ErrorInfo::from_code(
            ErrorCode::ProxyUnreachable,
            format!("Proxy TLS error: {detail}"),
        ),
        ProxyFailure::PolicyDenied { detail } => {
            ErrorInfo::from_code(ErrorCode::ProxyPolicyDenied, detail)
        }
        ProxyFailure::Unreachable { detail } => {
            ErrorInfo::from_code(ErrorCode::ProxyUnreachable, detail)
        }
    }
}
