use gilvave_core::{
    dto::{
        command::CommandArgs,
        users::{AuthTokensResponse, LoginRequest, RegisterRequest},
    },
    error::{ErrorCode, ErrorInfo},
    settings::BASE_HTTP_URL,
};

use crate::{http::api::Api, utils::invoke_command};

impl Api {
    pub async fn register_validate(register_request: RegisterRequest) -> Result<(), ErrorInfo> {
        let url = format!("{BASE_HTTP_URL}/users/auth/register/validate");
        let res = Api::request_raw("POST", &url, &register_request, None).await?;
        Api::response_to_empty(res).await
    }

    pub async fn register(register_request: RegisterRequest) -> Result<(), ErrorInfo> {
        Self::register_validate(register_request).await
    }

    pub async fn login(request: LoginRequest) -> Result<(), ErrorInfo> {
        let res = Api::request_raw(
            "POST",
            &format!("{BASE_HTTP_URL}/users/auth/login"),
            &request,
            None,
        )
        .await?;
        let status = res.status();
        if !(200..=299).contains(&status) {
            return Err(Api::response_to_error(res).await);
        }
        let text = Api::response_to_text(res).await?;
        if !text.trim().is_empty() {
            let r = serde_json::from_str::<AuthTokensResponse>(&text).map_err(|e| {
                ErrorInfo::from_code(
                    ErrorCode::HttpJsonDecodeFailed,
                    format!("Failed to parse login tokens: {e}"),
                )
            })?;
            invoke_command(
                CommandArgs::SetAccessToken {
                    token: r.access_token,
                }
                .to_json(),
            )
            .await;
            invoke_command(
                CommandArgs::SetRefreshToken {
                    token: r.refresh_token,
                }
                .to_json(),
            )
            .await;
        }
        Ok(())
    }

    pub async fn clear_local_auth() {
        let _ = invoke_command(
            CommandArgs::SetAccessToken {
                token: String::new(),
            }
            .to_json(),
        )
        .await;
        let _ = invoke_command(
            CommandArgs::SetRefreshToken {
                token: String::new(),
            }
            .to_json(),
        )
        .await;

        #[cfg(target_arch = "wasm32")]
        notify_service_worker_clear_files();
    }

    pub async fn logout() -> Result<(), ErrorInfo> {
        let token = Self::fetch_access_token().await;
        let res = Api::request_raw(
            "POST",
            &format!("{BASE_HTTP_URL}/users/auth/logout"),
            (),
            Some(&token),
        )
        .await;
        Self::clear_local_auth().await;
        match res {
            Ok(resp) => Api::response_to_empty(resp).await,
            Err(err) => Err(err),
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn notify_service_worker_clear_files() {
    if let Some(window) = web_sys::window() {
        let nav = window.navigator();
        if let Ok(sw_container) = js_sys::Reflect::get(&nav, &"serviceWorker".into())
            && !sw_container.is_undefined()
            && !sw_container.is_null()
            && let Ok(controller) = js_sys::Reflect::get(&sw_container, &"controller".into())
            && !controller.is_undefined()
            && !controller.is_null()
            && let Ok(post_msg) = js_sys::Reflect::get(&controller, &"postMessage".into())
            && let Some(func) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&post_msg)
        {
            let msg = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&msg, &"type".into(), &"CLEAR_USER_CACHE".into());
            let _ = func.call1(&controller, &msg);
        }
    }
}
