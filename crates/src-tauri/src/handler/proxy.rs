use gilvave_core::{
    dto::command::{CommandArgs, CommandResponse, CommandResult},
    error::{ErrorCode, ErrorInfo},
};
use tauri::{State, WebviewWindow};

use crate::{DbState, MediaEngineState, ProxyRuntimeState, SharedHttpClient};

pub(super) async fn handle_proxy_command(
    command: CommandArgs,
    window: &WebviewWindow,
    db_arc: DbState,
    http: &State<'_, SharedHttpClient>,
    media: &State<'_, MediaEngineState>,
    proxy_state: &State<'_, ProxyRuntimeState>,
) -> CommandResult {
    match command {
        CommandArgs::GetProxySettings => CommandResult::Ok(CommandResponse::ProxySettings(
            proxy_state.0.settings_view(),
        )),
        CommandArgs::SetProxySettings { mode, password } => {
            let proxy_mgr = std::sync::Arc::clone(&proxy_state.0);
            let db_for_save = db_arc.clone();
            match tokio::task::spawn_blocking(move || {
                proxy_mgr.save_settings(&db_for_save, mode, password)
            })
            .await
            {
                Ok(Ok(save_res)) => {
                    let (current_mode, bridge_port) = proxy_state.0.startup_config();
                    match crate::build_http_client(&current_mode, bridge_port) {
                        Ok(new_client) => http.replace(new_client),
                        Err(err) => {
                            tracing::error!(
                                ?err,
                                "Failed rebuilding SharedHttpClient after proxy update"
                            );
                        }
                    }
                    CommandResult::Ok(CommandResponse::SetProxySettings(save_res))
                }
                Ok(Err(err)) => CommandResult::Error(err),
                Err(join_err) => CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    format!("save_settings task failed: {join_err}"),
                )),
            }
        }
        CommandArgs::TestProxy { manual, password } => {
            match proxy_state.0.test_connection(manual, password).await {
                Ok(res) => CommandResult::Ok(CommandResponse::ProxyTest(res)),
                Err(err) => CommandResult::Error(err),
            }
        }
        CommandArgs::GetProxyStatus => {
            CommandResult::Ok(CommandResponse::ProxyStatus(proxy_state.0.current_status()))
        }
        CommandArgs::RestartApp => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                use tauri::Manager;
                media.0.disconnect();
                let app_handle = window.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                    app_handle.restart();
                });
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            let _ = (window, media);
            CommandResult::Ok(CommandResponse::RestartApp)
        }
        _ => unreachable!("non-proxy command routed to handle_proxy_command"),
    }
}
