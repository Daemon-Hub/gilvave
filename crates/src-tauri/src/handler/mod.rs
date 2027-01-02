mod cache;
mod files;
mod proxy;
mod voice;

pub(crate) use files::is_redirect_target_allowed;

use gilvave_core::{
    dto::command::{CommandArgs, CommandResponse, CommandResult},
    error::{ErrorCode, ErrorInfo},
    security::{get_access_token, get_refresh_token, set_access_token, set_refresh_token},
    settings::collect_device_info,
};
use tauri::{
    State, WebviewWindow,
    ipc::{InvokeResponseBody, IpcResponse},
};

use crate::{DbState, MediaEngineState, ProxyRuntimeState, SharedHttpClient};

pub(super) async fn run_db<F>(db: DbState, op_name: &'static str, f: F) -> CommandResult
where
    F: FnOnce(&mut rusqlite::Connection) -> Result<CommandResponse, String> + Send + 'static,
{
    match tokio::task::spawn_blocking(move || {
        let mut guard = db
            .lock()
            .map_err(|_| format!("{op_name}: database mutex poisoned"))?;
        match *guard {
            Some(ref mut conn) => f(conn),
            None => Err(format!("{op_name}: offline cache unavailable")),
        }
    })
    .await
    {
        Ok(Ok(resp)) => CommandResult::Ok(resp),
        Ok(Err(msg)) => {
            CommandResult::Error(ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, msg))
        }
        Err(join_err) => CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::CommandExecutionFailed,
            format!("{op_name} task failed: {join_err}"),
        )),
    }
}

pub(super) async fn run_db_optional_read<F>(
    db: DbState,
    op_name: &'static str,
    empty_fallback: fn() -> CommandResponse,
    f: F,
) -> CommandResult
where
    F: FnOnce(&rusqlite::Connection) -> Result<CommandResponse, String> + Send + 'static,
{
    match tokio::task::spawn_blocking(move || {
        let guard = db
            .lock()
            .map_err(|_| format!("{op_name}: database mutex poisoned"))?;
        match *guard {
            Some(ref conn) => f(conn),
            None => Ok(empty_fallback()),
        }
    })
    .await
    {
        Ok(Ok(resp)) => CommandResult::Ok(resp),
        Ok(Err(msg)) => {
            CommandResult::Error(ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, msg))
        }
        Err(join_err) => CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::CommandExecutionFailed,
            format!("{op_name} task failed: {join_err}"),
        )),
    }
}

pub(super) fn read_token_sync(
    db: &DbState,
    db_key: &str,
    keyring_fn: fn() -> Result<String, String>,
) -> String {
    if let Ok(guard) = db.lock()
        && let Some(ref conn) = *guard
    {
        match crate::database::get_token(conn, db_key) {
            Ok(Some(t)) if !t.is_empty() => return t,
            Ok(_) => {}
            Err(err) => tracing::warn!(?err, db_key, "Failed reading token from SQLite"),
        }
    }

    match keyring_fn() {
        Ok(t) => t,
        Err(err) => {
            tracing::warn!(?err, db_key, "Failed reading token from OS keyring");
            String::new()
        }
    }
}

fn store_token_sync(
    db: &DbState,
    db_key: &str,
    token: &str,
    keyring_fn: fn(&str) -> Result<(), String>,
) {
    if let Err(err) = keyring_fn(token) {
        tracing::warn!(?err, db_key, "Failed updating token in OS keyring");
    }
    if let Ok(guard) = db.lock()
        && let Some(ref conn) = *guard
        && let Err(err) = crate::database::set_token(conn, db_key, token)
    {
        tracing::warn!(?err, db_key, "Failed updating token in SQLite");
    }
}

#[tauri::command]
pub async fn handle_command(
    window: WebviewWindow,
    command: CommandArgs,
    db: State<'_, DbState>,
    http: State<'_, SharedHttpClient>,
    media: State<'_, MediaEngineState>,
    proxy_state: State<'_, ProxyRuntimeState>,
) -> Result<InvokeResponseBody, ()> {
    let db_arc = db.inner().clone();
    let http_client = http.client();

    let response = match command {
        CommandArgs::GetAccessToken => {
            let token = tokio::task::spawn_blocking(move || {
                read_token_sync(&db_arc, "access_token", get_access_token)
            })
            .await
            .unwrap_or_default();
            CommandResult::Ok(CommandResponse::GetAccessToken(token))
        }
        CommandArgs::GetRefreshToken => {
            let token = tokio::task::spawn_blocking(move || {
                read_token_sync(&db_arc, "refresh_token", get_refresh_token)
            })
            .await
            .unwrap_or_default();
            CommandResult::Ok(CommandResponse::GetRefreshToken(token))
        }
        CommandArgs::SetAccessToken { token } => {
            let _ = tokio::task::spawn_blocking(move || {
                store_token_sync(&db_arc, "access_token", &token, set_access_token);
            })
            .await;
            CommandResult::Ok(CommandResponse::SetAccessToken)
        }
        CommandArgs::SetRefreshToken { token } => {
            let _ = tokio::task::spawn_blocking(move || {
                store_token_sync(&db_arc, "refresh_token", &token, set_refresh_token);
            })
            .await;
            CommandResult::Ok(CommandResponse::SetRefreshToken)
        }
        CommandArgs::GetDeviceInfo => {
            CommandResult::Ok(CommandResponse::GetDeviceInfo(collect_device_info()))
        }
        CommandArgs::WindowMinimize => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let _ = window.minimize();
            CommandResult::Ok(CommandResponse::WindowMinimize)
        }
        CommandArgs::WindowToggleMaximize => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if window.is_maximized().unwrap_or(false) {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
            CommandResult::Ok(CommandResponse::WindowToggleMaximize)
        }
        CommandArgs::WindowClose => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                use tauri::Manager;
                let state = window.state::<crate::CloseToTrayState>();
                if state.0.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = window.hide();
                } else {
                    let _ = window.close();
                }
            }
            CommandResult::Ok(CommandResponse::WindowClose)
        }
        CommandArgs::GetCloseToTray => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                use tauri::Manager;
                let state = window.state::<crate::CloseToTrayState>();
                CommandResult::Ok(CommandResponse::GetCloseToTray(
                    state.0.load(std::sync::atomic::Ordering::Relaxed),
                ))
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                CommandResult::Ok(CommandResponse::GetCloseToTray(false))
            }
        }
        CommandArgs::SetCloseToTray { enabled } => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                use tauri::Manager;
                let state = window.state::<crate::CloseToTrayState>();
                state.0.store(enabled, std::sync::atomic::Ordering::Relaxed);
            }
            let _ = enabled;
            CommandResult::Ok(CommandResponse::SetCloseToTray)
        }
        CommandArgs::SetWebviewMemoryTarget(target) => {
            #[cfg(target_os = "windows")]
            crate::configure_webview_memory(&window, target);
            #[cfg(not(target_os = "windows"))]
            let _ = target;
            CommandResult::Ok(CommandResponse::SetWebviewMemoryTarget)
        }
        CommandArgs::WindowStartDragging => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let _ = window.start_dragging();
            CommandResult::Ok(CommandResponse::WindowStartDragging)
        }
        CommandArgs::OpenDevTools => {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if window.is_devtools_open() {
                window.close_devtools();
            } else {
                window.open_devtools();
            }
            CommandResult::Ok(CommandResponse::OpenDevTools)
        }
        cmd @ (CommandArgs::GetCachedMessages { .. }
        | CommandArgs::SyncCachedMessages { .. }
        | CommandArgs::SaveCachedMessage { .. }
        | CommandArgs::UpdateCachedMessage { .. }
        | CommandArgs::DeleteCachedMessage { .. }
        | CommandArgs::ClearCachedMessages { .. }
        | CommandArgs::GetCachedServers
        | CommandArgs::SyncCachedServers { .. }
        | CommandArgs::GetCachedChannels { .. }
        | CommandArgs::SyncCachedChannels { .. }
        | CommandArgs::GetCachedFriends
        | CommandArgs::SyncCachedFriends { .. }) => cache::handle_cache_command(cmd, db_arc).await,
        CommandArgs::GetCachedMedia {
            file_id,
            filename,
            download_url,
        } => {
            return files::get_cached_media(
                &window,
                db_arc,
                &http_client,
                &file_id,
                &filename,
                download_url,
            )
            .await
            .map_err(|_| ());
        }
        CommandArgs::PickFiles {
            kind,
            multiple,
            max_bytes,
        } => files::pick_files(&window, kind, multiple, max_bytes).await,
        CommandArgs::ReadPickedFile { token, max_bytes } => {
            return files::read_picked_file(&token, max_bytes)
                .await
                .map_err(|_| ());
        }
        cmd @ (CommandArgs::SaveCachedFile { .. }
        | CommandArgs::OpenFile { .. }
        | CommandArgs::SaveFileToDownloads { .. }
        | CommandArgs::CancelFileDownload { .. }) => {
            files::handle_file_command(cmd, &window, db_arc, &http_client).await
        }
        cmd @ (CommandArgs::VoiceGetCapabilities
        | CommandArgs::VoiceListCaptureTargets
        | CommandArgs::VoiceConnect { .. }
        | CommandArgs::VoiceDisconnect
        | CommandArgs::VoiceHandleSignal { .. }
        | CommandArgs::VoiceSetMuted { .. }
        | CommandArgs::VoiceSetDeafened { .. }
        | CommandArgs::VoiceSetRemoteVolume { .. }
        | CommandArgs::VoiceSetCamera { .. }
        | CommandArgs::VoiceStartScreenShare { .. }
        | CommandArgs::VoiceStopScreenShare
        | CommandArgs::VoiceSetScreenAudio { .. }
        | CommandArgs::VoiceSetCodec { .. }
        | CommandArgs::VoiceSetStreamQuality { .. }
        | CommandArgs::VoiceIceRestart) => voice::handle_voice_command(cmd, &media).await,
        cmd @ (CommandArgs::GetProxySettings
        | CommandArgs::SetProxySettings { .. }
        | CommandArgs::TestProxy { .. }
        | CommandArgs::GetProxyStatus
        | CommandArgs::RestartApp) => {
            proxy::handle_proxy_command(cmd, &window, db_arc, &http, &media, &proxy_state).await
        }
    };
    response.body().map_err(|_| ())
}
