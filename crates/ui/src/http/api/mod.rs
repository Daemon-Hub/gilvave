use serde::de::DeserializeOwned;
use wasm_bindgen::JsCast;

use gilvave_core::{
    dto::{
        command::{CommandArgs, CommandResponse, CommandResult},
        traits::RequestBody,
    },
    error::{ErrorCode, ErrorInfo, ErrorMessage},
};

use crate::utils::invoke_command;

pub mod files;
pub mod servers;
pub mod users;

use std::sync::atomic::{AtomicU64, Ordering};

static REFRESH_MUTEX: futures_util::lock::Mutex<()> = futures_util::lock::Mutex::new(());
static REFRESH_EPOCH: AtomicU64 = AtomicU64::new(0);

pub(super) fn bump_refresh_epoch() {
    REFRESH_EPOCH.fetch_add(1, Ordering::Release);
}

pub(super) fn current_refresh_epoch() -> u64 {
    REFRESH_EPOCH.load(Ordering::Acquire)
}

pub struct Api;

impl Api {
    pub async fn fetch_access_token() -> String {
        match invoke_command(CommandArgs::GetAccessToken.to_json()).await {
            CommandResult::Ok(CommandResponse::GetAccessToken(t)) => t,
            _ => String::new(),
        }
    }

    async fn send_once(
        method: &str,
        url: &str,
        body: &Option<String>,
        auth_token: Option<&str>,
    ) -> Result<web_sys::Response, ErrorInfo> {
        let window = web_sys::window().ok_or_else(|| {
            ErrorInfo::from_code(
                ErrorCode::WindowUnavailable,
                "No window available".to_string(),
            )
        })?;

        let opts = web_sys::RequestInit::new();
        opts.set_method(method);
        opts.set_credentials(web_sys::RequestCredentials::Include);

        let headers = web_sys::Headers::new()
            .map_err(|e| ErrorInfo::from_code(ErrorCode::HttpInvalidHeaders, format!("{e:?}")))?;
        headers
            .set("Accept", "application/json")
            .map_err(|e| ErrorInfo::from_code(ErrorCode::HttpInvalidHeaders, format!("{e:?}")))?;

        if body.is_some() {
            headers
                .set("Content-Type", "application/json")
                .map_err(|e| {
                    ErrorInfo::from_code(ErrorCode::HttpInvalidHeaders, format!("{e:?}"))
                })?;
        }
        if let Some(token) = auth_token
            && !token.is_empty()
        {
            headers
                .set("Authorization", &format!("Bearer {token}"))
                .map_err(|e| {
                    ErrorInfo::from_code(ErrorCode::HttpInvalidHeaders, format!("{e:?}"))
                })?;
        }
        opts.set_headers(&headers);

        if let Some(b) = body {
            opts.set_body(&wasm_bindgen::JsValue::from_str(b));
        }

        let request = web_sys::Request::new_with_str_and_init(url, &opts)
            .map_err(|e| ErrorInfo::from_code(ErrorCode::HttpRequestFailed, format!("{e:?}")))?;

        let promise = window.fetch_with_request(&request);
        let resp_value = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|e| {
                ErrorInfo::from_code(ErrorCode::HttpRequestFailed, format!("Fetch error: {e:?}"))
            })?;

        let response: web_sys::Response = resp_value.dyn_into().map_err(|e| {
            ErrorInfo::from_code(
                ErrorCode::HttpInvalidResponse,
                format!("Invalid response: {e:?}"),
            )
        })?;

        Ok(response)
    }

    async fn send_multipart_once(
        method: &str,
        url: &str,
        form_data: &web_sys::FormData,
        auth_token: Option<&str>,
    ) -> Result<web_sys::Response, ErrorInfo> {
        let window = web_sys::window().ok_or_else(|| {
            ErrorInfo::from_code(
                ErrorCode::WindowUnavailable,
                "No window available".to_string(),
            )
        })?;

        let opts = web_sys::RequestInit::new();
        opts.set_method(method);
        opts.set_credentials(web_sys::RequestCredentials::Include);

        let headers = web_sys::Headers::new()
            .map_err(|e| ErrorInfo::from_code(ErrorCode::HttpInvalidHeaders, format!("{e:?}")))?;
        headers
            .set("Accept", "application/json")
            .map_err(|e| ErrorInfo::from_code(ErrorCode::HttpInvalidHeaders, format!("{e:?}")))?;

        if let Some(token) = auth_token
            && !token.is_empty()
        {
            headers
                .set("Authorization", &format!("Bearer {token}"))
                .map_err(|e| {
                    ErrorInfo::from_code(ErrorCode::HttpInvalidHeaders, format!("{e:?}"))
                })?;
        }
        opts.set_headers(&headers);
        opts.set_body(form_data);

        let request = web_sys::Request::new_with_str_and_init(url, &opts)
            .map_err(|e| ErrorInfo::from_code(ErrorCode::HttpRequestFailed, format!("{e:?}")))?;

        let promise = window.fetch_with_request(&request);
        let resp_value = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|e| {
                ErrorInfo::from_code(ErrorCode::HttpRequestFailed, format!("Fetch error: {e:?}"))
            })?;

        let response: web_sys::Response = resp_value.dyn_into().map_err(|e| {
            ErrorInfo::from_code(
                ErrorCode::HttpInvalidResponse,
                format!("Invalid response: {e:?}"),
            )
        })?;

        Ok(response)
    }

    async fn refresh_token_after_401(
        auth_token: Option<&str>,
        epoch_before: u64,
    ) -> Option<String> {
        let _guard = REFRESH_MUTEX.lock().await;
        let current_token = Self::fetch_access_token().await;
        let epoch_now = current_refresh_epoch();

        // Another request refreshed tokens (desktop keyring OR web HttpOnly cookie) while waiting
        if epoch_now != epoch_before
            || (!current_token.is_empty() && current_token != auth_token.unwrap_or_default())
        {
            return Some(current_token);
        }

        if Box::pin(Self::update_tokens()).await.is_ok() {
            return Some(Self::fetch_access_token().await);
        }

        None
    }

    pub async fn request_multipart(
        method: &str,
        url: &str,
        form_data: &web_sys::FormData,
        auth_token: Option<&str>,
    ) -> Result<web_sys::Response, ErrorInfo> {
        let epoch_before = current_refresh_epoch();
        let response = Self::send_multipart_once(method, url, form_data, auth_token).await?;
        if response.status() == 401
            && auth_token.is_some()
            && let Some(new_token) = Self::refresh_token_after_401(auth_token, epoch_before).await
        {
            return Self::send_multipart_once(method, url, form_data, Some(&new_token)).await;
        }
        Ok(response)
    }

    pub async fn request_raw(
        method: &str,
        url: &str,
        body: impl RequestBody,
        auth_token: Option<&str>,
    ) -> Result<web_sys::Response, ErrorInfo> {
        let body_json = body.to_json()?;
        let epoch_before = current_refresh_epoch();
        let response = Self::send_once(method, url, &body_json, auth_token).await?;
        if response.status() == 401
            && auth_token.is_some()
            && let Some(new_token) = Self::refresh_token_after_401(auth_token, epoch_before).await
        {
            return Self::send_once(method, url, &body_json, Some(&new_token)).await;
        }
        Ok(response)
    }

    pub async fn response_to_bytes(response: web_sys::Response) -> Result<Vec<u8>, ErrorInfo> {
        let promise = response.array_buffer().map_err(|e| {
            ErrorInfo::from_code(
                ErrorCode::HttpBodyReadFailed,
                format!("Response.array_buffer error: {e:?}"),
            )
        })?;
        let js_value = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|e| {
                ErrorInfo::from_code(
                    ErrorCode::HttpBodyReadFailed,
                    format!("Response.array_buffer promise error: {e:?}"),
                )
            })?;
        let uint8_array = js_sys::Uint8Array::new(&js_value);
        Ok(uint8_array.to_vec())
    }

    pub async fn response_to_text(response: web_sys::Response) -> Result<String, ErrorInfo> {
        let promise = response.text().map_err(|e| {
            ErrorInfo::from_code(
                ErrorCode::HttpBodyReadFailed,
                format!("Response.text error: {e:?}"),
            )
        })?;
        let js_value = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|e| {
                ErrorInfo::from_code(
                    ErrorCode::HttpBodyReadFailed,
                    format!("Response.text promise error: {e:?}"),
                )
            })?;
        js_value.as_string().ok_or_else(|| {
            ErrorInfo::from_code(
                ErrorCode::HttpBodyReadFailed,
                "Response text is not a valid string".to_string(),
            )
        })
    }

    pub async fn response_to<T: DeserializeOwned>(
        response: web_sys::Response,
    ) -> Result<T, ErrorInfo> {
        let status = response.status();
        if (200..=299).contains(&status) {
            let text = Self::response_to_text(response).await?;
            serde_json::from_str::<T>(&text).map_err(|e| {
                ErrorInfo::from_code(
                    ErrorCode::HttpJsonDecodeFailed,
                    format!("JSON decode error: {e}"),
                )
            })
        } else {
            Err(Self::response_to_error(response).await)
        }
    }

    pub async fn response_to_empty(response: web_sys::Response) -> Result<(), ErrorInfo> {
        let status = response.status();
        if (200..=299).contains(&status) {
            Ok(())
        } else {
            Err(Self::response_to_error(response).await)
        }
    }

    pub(crate) async fn response_to_error(response: web_sys::Response) -> ErrorInfo {
        let status = response.status();
        let text = Self::response_to_text(response).await.unwrap_or_default();
        if let Ok(err_msg) = serde_json::from_str::<ErrorMessage>(&text) {
            ErrorInfo(status, err_msg.error)
        } else {
            ErrorInfo(status, text)
        }
    }
}
