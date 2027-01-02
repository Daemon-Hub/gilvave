use gilvave_core::dto::command::CommandResult;
use serde_json::Value;
use tauri_sys::core::invoke;

pub fn is_tauri() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Ok(internals) = js_sys::Reflect::get(&window, &"__TAURI_INTERNALS__".into()) else {
        return false;
    };
    if internals.is_undefined() || internals.is_null() {
        return false;
    }
    let is_polyfill = js_sys::Reflect::get(&internals, &"__IS_POLYFILL__".into())
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    !is_polyfill
}

pub fn is_webview2() -> bool {
    is_tauri()
        && web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.document_element())
            .is_some_and(|el| el.has_attribute("data-webview2"))
}

pub enum NativePickedItem {
    File(web_sys::File),
    TooLarge { name: String, size: u64 },
}

#[cfg(target_arch = "wasm32")]
async fn invoke_tauri_raw(args: &Value) -> Result<wasm_bindgen::JsValue, String> {
    use wasm_bindgen::{JsValue, prelude::wasm_bindgen};

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(catch, js_namespace = ["window", "__TAURI_INTERNALS__"], js_name = invoke)]
        async fn invoke_raw(command: &str, args: JsValue) -> Result<JsValue, JsValue>;
    }

    let request = serde_wasm_bindgen::to_value(args).map_err(|e| e.to_string())?;
    invoke_raw("handle_command", request).await.map_err(|err| {
        err.as_string()
            .unwrap_or_else(|| "IPC invoke failed".to_string())
    })
}

#[cfg(target_arch = "wasm32")]
pub async fn pick_native_files(
    kind: gilvave_core::dto::command::FilePickerKind,
    multiple: bool,
    max_bytes: u64,
) -> Result<Vec<NativePickedItem>, String> {
    use gilvave_core::dto::command::{CommandArgs, CommandResponse};
    use wasm_bindgen::JsCast;

    let result = invoke_command(
        CommandArgs::PickFiles {
            kind,
            multiple,
            max_bytes,
        }
        .to_json(),
    )
    .await;

    let picked = match result {
        CommandResult::Ok(CommandResponse::PickFiles(items)) => items,
        CommandResult::Error(err) => return Err(err.message().to_string()),
        _ => return Err("Unexpected response from file picker".to_string()),
    };

    let mut out = Vec::with_capacity(picked.len());
    for meta in picked {
        let Some(token) = meta.token else {
            if meta.size > max_bytes {
                out.push(NativePickedItem::TooLarge {
                    name: meta.name,
                    size: meta.size,
                });
            }
            continue;
        };
        let req = CommandArgs::ReadPickedFile { token, max_bytes }.to_json();
        let reply = invoke_tauri_raw(&req).await?;
        let bytes = reply
            .dyn_into::<js_sys::ArrayBuffer>()
            .map_err(|_| "Failed to read selected file bytes".to_string())?;
        let len = bytes.byte_length().min(12);
        let mut header = [0u8; 12];
        let prefix = header.get_mut(..len as usize).unwrap_or(&mut []);
        if len > 0 {
            js_sys::Uint8Array::new_with_byte_offset_and_length(&bytes, 0, len).copy_to(prefix);
        }
        let (_, mime) = gilvave_core::files::detect_file_type(&meta.name, prefix);
        let options = web_sys::FilePropertyBag::new();
        if !mime.is_empty() {
            options.set_type(mime);
        }
        let parts = js_sys::Array::of1(&bytes);
        let file = web_sys::File::new_with_buffer_source_sequence_and_options(
            &parts, &meta.name, &options,
        )
        .map_err(|_| "Failed to construct browser File".to_string())?;
        out.push(NativePickedItem::File(file));
    }
    Ok(out)
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub async fn pick_native_files(
    _kind: gilvave_core::dto::command::FilePickerKind,
    _multiple: bool,
    _max_bytes: u64,
) -> Result<Vec<NativePickedItem>, String> {
    Ok(Vec::new())
}

pub async fn invoke_command(args: Value) -> CommandResult {
    if is_tauri() {
        #[cfg(target_arch = "wasm32")]
        if let Some(media) = args
            .get("command")
            .and_then(|cmd| cmd.get("GetCachedMedia"))
        {
            return invoke_cached_media(&args, media).await;
        }
        invoke::<CommandResult>("handle_command", &args).await
    } else {
        handle_command_web(args).await
    }
}

// tauri-sys stringifies replies before deserialization. Keep binary media in the
// browser instead, passing only a short-lived object URL back to the image view.
#[cfg(target_arch = "wasm32")]
async fn invoke_cached_media(args: &Value, media: &Value) -> CommandResult {
    use gilvave_core::dto::command::CommandResponse;
    use wasm_bindgen::JsCast;

    let missing = CommandResult::Ok(CommandResponse::GetCachedMedia(None));
    let Ok(reply) = invoke_tauri_raw(args).await else {
        return missing;
    };
    let bytes = match reply.dyn_into::<js_sys::ArrayBuffer>() {
        Ok(bytes) => bytes,
        // Other Tauri platforms send the existing JSON data URL response.
        Err(json) => return serde_wasm_bindgen::from_value(json).unwrap_or(missing),
    };
    let name = media
        .get("filename")
        .and_then(Value::as_str)
        .unwrap_or_default();
    CommandResult::Ok(CommandResponse::GetCachedMedia(image_object_url(
        &bytes, name,
    )))
}

#[cfg(target_arch = "wasm32")]
fn image_object_url(bytes: &js_sys::ArrayBuffer, name: &str) -> Option<String> {
    let len = bytes.byte_length().min(12);
    if len == 0 {
        return None;
    }
    let mut header = [0; 12];
    let prefix = header.get_mut(..len as usize)?;
    js_sys::Uint8Array::new_with_byte_offset_and_length(bytes, 0, len).copy_to(prefix);
    let (_, mime) = gilvave_core::files::detect_file_type(name, prefix);
    let options = web_sys::BlobPropertyBag::new();
    if mime.starts_with("image/") {
        options.set_type(mime);
    }
    let parts = js_sys::Array::of1(bytes);
    let blob = web_sys::Blob::new_with_buffer_source_sequence_and_options(&parts, &options).ok()?;
    web_sys::Url::create_object_url_with_blob(&blob).ok()
}

#[rustfmt::skip]
#[allow(clippy::unused_async)]
async fn handle_command_web(args: Value) -> CommandResult {
    use crate::security::{
        get_access_token, get_refresh_token, set_access_token, set_refresh_token,
    };
    use gilvave_core::{
        dto::command::{CommandArgs, CommandResponse},
        error::{ErrorCode, ErrorInfo},
        settings::collect_device_info,
    };

    let command: CommandArgs = match args.get("command") {
        Some(cmd_val) => match serde_json::from_value(cmd_val.clone()) {
            Ok(c) => c,
            Err(e) => {
                return CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandDeserializationFailed,
                    format!("Failed to deserialize command: {e}"),
                ));
            }
        },
        None => match serde_json::from_value(args) {
            Ok(c) => c,
            Err(e) => {
                return CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandDeserializationFailed,
                    format!("Failed to deserialize command: {e}"),
                ));
            }
        },
    };

    match command {
        CommandArgs::GetAccessToken => {
            CommandResult::Ok(CommandResponse::GetAccessToken(get_access_token()))
        }
        CommandArgs::GetRefreshToken => {
            CommandResult::Ok(CommandResponse::GetRefreshToken(get_refresh_token()))
        }
        CommandArgs::SetAccessToken { token } => {
            set_access_token(&token);
            CommandResult::Ok(CommandResponse::SetAccessToken)
        }
        CommandArgs::SetRefreshToken { token } => {
            set_refresh_token(&token);
            CommandResult::Ok(CommandResponse::SetRefreshToken)
        }
        CommandArgs::GetDeviceInfo => {
            CommandResult::Ok(CommandResponse::GetDeviceInfo(collect_device_info()))
        }
        CommandArgs::WindowMinimize => CommandResult::Ok(CommandResponse::WindowMinimize),
        CommandArgs::WindowToggleMaximize => {
            CommandResult::Ok(CommandResponse::WindowToggleMaximize)
        }
        CommandArgs::WindowClose => CommandResult::Ok(CommandResponse::WindowClose),
        CommandArgs::WindowStartDragging => CommandResult::Ok(CommandResponse::WindowStartDragging),
        CommandArgs::GetCloseToTray => CommandResult::Ok(CommandResponse::GetCloseToTray(false)),
        CommandArgs::SetCloseToTray { .. } => CommandResult::Ok(CommandResponse::SetCloseToTray),
        CommandArgs::SetWebviewMemoryTarget(_) => CommandResult::Ok(CommandResponse::SetWebviewMemoryTarget),
        CommandArgs::OpenDevTools => {
            // Remote third-party script injection without integrity pinning is disabled for security.
            CommandResult::Ok(CommandResponse::OpenDevTools)
        }
        // Offline Cache variants: on Web, cache operations are no-op / pass-through
        // because the Web client operates strictly online without local database storage.
        CommandArgs::GetCachedMessages { .. } => {
            CommandResult::Ok(CommandResponse::GetCachedMessages(Vec::new()))
        }
        CommandArgs::SyncCachedMessages { .. } => {
            CommandResult::Ok(CommandResponse::SyncCachedMessages)
        }
        CommandArgs::SaveCachedMessage { .. } => {
            CommandResult::Ok(CommandResponse::SaveCachedMessage)
        }
        CommandArgs::UpdateCachedMessage { .. } => {
            CommandResult::Ok(CommandResponse::UpdateCachedMessage)
        }
        CommandArgs::DeleteCachedMessage { .. } => {
            CommandResult::Ok(CommandResponse::DeleteCachedMessage)
        }
        CommandArgs::ClearCachedMessages { .. } => {
            CommandResult::Ok(CommandResponse::ClearCachedMessages)
        }
        CommandArgs::GetCachedServers => {
            CommandResult::Ok(CommandResponse::GetCachedServers(Vec::new()))
        }
        CommandArgs::SyncCachedServers { .. } => {
            CommandResult::Ok(CommandResponse::SyncCachedServers)
        }
        CommandArgs::GetCachedChannels { .. } => {
            CommandResult::Ok(CommandResponse::GetCachedChannels(Vec::new()))
        }
        CommandArgs::SyncCachedChannels { .. } => {
            CommandResult::Ok(CommandResponse::SyncCachedChannels)
        }
        CommandArgs::GetCachedFriends => {
            CommandResult::Ok(CommandResponse::GetCachedFriends(Vec::new()))
        }
        CommandArgs::SyncCachedFriends { .. } => {
            CommandResult::Ok(CommandResponse::SyncCachedFriends)
        }
        CommandArgs::SaveCachedFile { .. } => {
            CommandResult::Ok(CommandResponse::SaveCachedFile)
        }
        CommandArgs::GetCachedMedia { .. } => {
            CommandResult::Ok(CommandResponse::GetCachedMedia(None))
        }
        CommandArgs::OpenFile { .. } => {
            CommandResult::Ok(CommandResponse::OpenFile)
        }
        CommandArgs::SaveFileToDownloads { filename, .. } => {
            CommandResult::Ok(CommandResponse::SaveFileToDownloads(filename))
        }
        CommandArgs::CancelFileDownload { .. } => {
            CommandResult::Ok(CommandResponse::CancelFileDownload)
        }
        CommandArgs::PickFiles { .. } => {
            CommandResult::Ok(CommandResponse::PickFiles(Vec::new()))
        }
        CommandArgs::ReadPickedFile { .. } => CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::CommandExecutionFailed,
            "Native file picker is unavailable in browser",
        )),
        CommandArgs::VoiceGetCapabilities => CommandResult::Ok(
            CommandResponse::VoiceCapabilities(
                gilvave_core::dto::voice::MediaBackendCapability::FallbackWeb,
            ),
        ),
        CommandArgs::VoiceListCaptureTargets => {
            CommandResult::Ok(CommandResponse::VoiceCaptureTargets(Vec::new()))
        }
        CommandArgs::VoiceConnect { .. }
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
        | CommandArgs::VoiceIceRestart => CommandResult::Ok(CommandResponse::VoiceAck),
        CommandArgs::GetProxySettings => CommandResult::Ok(CommandResponse::ProxySettings(
            gilvave_core::proxy::ProxySettingsView {
                mode: gilvave_core::proxy::ProxyMode::System,
                has_password: false,
                platform_supported: false,
                is_active_bridge: false,
                bridge_port: None,
            },
        )),
        CommandArgs::GetProxyStatus => CommandResult::Ok(CommandResponse::ProxyStatus(
            gilvave_core::proxy::ProxyStatus::Inactive,
        )),
        CommandArgs::SetProxySettings { .. }
        | CommandArgs::TestProxy { .. }
        | CommandArgs::RestartApp => CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::ProxyUnsupportedPlatform,
            "Настройка прокси недоступна в браузере",
        )),
    }
}

pub fn android_proxy_bridge_present() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Ok(bridge) = js_sys::Reflect::get(&window, &"__GILVAVE_ANDROID_PROXY__".into()) else {
        return false;
    };
    !bridge.is_undefined() && !bridge.is_null()
}

pub fn android_proxy_is_supported() -> Option<bool> {
    call_android_proxy_bool("isSupported", None)
}

pub fn android_proxy_apply(port: u16) -> bool {
    call_android_proxy_bool("applyProxy", Some(f64::from(port))).unwrap_or(false)
}

pub fn android_proxy_direct() -> bool {
    call_android_proxy_bool("applyDirect", None).unwrap_or(false)
}

pub fn is_android_webview() -> bool {
    if !is_tauri() {
        return false;
    }
    web_sys::window()
        .and_then(|w| w.navigator().user_agent().ok())
        .is_some_and(|ua| ua.to_ascii_lowercase().contains("android"))
}

pub fn android_proxy_last_error() -> Option<String> {
    use wasm_bindgen::JsCast;
    let window = web_sys::window()?;
    let bridge = js_sys::Reflect::get(&window, &"__GILVAVE_ANDROID_PROXY__".into()).ok()?;
    if bridge.is_undefined() || bridge.is_null() {
        return None;
    }
    let func_val = js_sys::Reflect::get(&bridge, &"getLastError".into()).ok()?;
    let func = func_val.dyn_ref::<js_sys::Function>()?;
    let res = func.call0(&bridge).ok()?;
    let s = res.as_string()?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn android_proxy_clear() -> bool {
    call_android_proxy_bool("clearProxy", None).unwrap_or(false)
}

fn call_android_proxy_bool(method: &str, arg: Option<f64>) -> Option<bool> {
    use wasm_bindgen::JsCast;
    let window = web_sys::window()?;
    let bridge = js_sys::Reflect::get(&window, &"__GILVAVE_ANDROID_PROXY__".into()).ok()?;
    if bridge.is_undefined() || bridge.is_null() {
        return None;
    }
    let func_val = js_sys::Reflect::get(&bridge, &method.into()).ok()?;
    let func = func_val.dyn_ref::<js_sys::Function>()?;
    let res = match arg {
        Some(v) => func.call1(&bridge, &wasm_bindgen::JsValue::from_f64(v)),
        None => func.call0(&bridge),
    }
    .ok()?;
    res.as_bool()
}

pub fn get_local_offset() -> time::UtcOffset {
    #[cfg(target_arch = "wasm32")]
    {
        let offset_minutes = js_sys::Date::new_0().get_timezone_offset() as i32;
        time::UtcOffset::from_whole_seconds(-offset_minutes * 60).unwrap_or(time::UtcOffset::UTC)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        time::UtcOffset::UTC
    }
}

pub fn to_local_datetime(dt: time::OffsetDateTime) -> time::OffsetDateTime {
    dt.to_offset(get_local_offset())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use gilvave_core::dto::command::CommandArgs;
    use time::OffsetDateTime;

    #[test]
    fn test_to_local_datetime() {
        let dt = OffsetDateTime::now_utc();
        let local = to_local_datetime(dt);
        assert_eq!(dt.unix_timestamp(), local.unix_timestamp());
    }

    #[test]
    fn test_command_args_json_roundtrip() {
        let cmd = CommandArgs::GetAccessToken;
        let json = cmd.to_json();
        assert!(json.get("command").is_some());
        let parsed: CommandArgs = serde_json::from_value(json["command"].clone()).unwrap();
        assert!(matches!(parsed, CommandArgs::GetAccessToken));
    }

    #[test]
    fn test_event_message_view_deserialization() {
        use gilvave_core::dto::messages::MessageView;
        use gilvave_core::ids::{ChannelId, MessageId, UserId};

        let view = MessageView {
            id: MessageId::new(),
            channel_id: ChannelId::new(),
            author_id: Some(UserId::new()),
            author_name: "test_user".to_string(),
            content: "hello world".to_string(),
            edited: false,
            reply_to_id: None,
            forwarded_from: None,
            created_at: OffsetDateTime::now_utc(),
            delivery: Default::default(),
        };
        let payload_json = serde_json::to_value(&view).unwrap();
        let event_json = serde_json::json!({
            "event": "message_new",
            "id": 1,
            "payload": payload_json
        });
        let raw_str = serde_json::to_string(&event_json).unwrap();
        let deserialized: tauri_sys::event::Event<MessageView> =
            serde_json::from_str(&raw_str).unwrap();
        assert_eq!(deserialized.event, "message_new");
        assert_eq!(deserialized.id, 1);
        assert_eq!(deserialized.payload, view);
    }
}
