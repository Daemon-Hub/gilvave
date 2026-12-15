//! Runtime platform capability detection and Tauri IPC bridge for `NativeMediaBackend`.

use std::cell::RefCell;

use gilvave_core::{
    dto::{
        command::{CommandArgs, CommandResponse, CommandResult},
        voice::{
            CameraDeviceInfo, CaptureTargetInfo, IceServerConfig, MediaBackendCapability,
            NativeScreenStreamInfo, VideoCodecPreference, VideoStreamQuality, VoiceSignalData,
        },
    },
    ids::{ChannelId, UserId},
};
use wasm_bindgen::JsValue;

use crate::utils::{invoke_command, is_tauri};
use crate::voice::native_stream_bridge;

thread_local! {
    static CACHED_CAPABILITY: RefCell<Option<MediaBackendCapability>> = const { RefCell::new(None) };
}

/// Returns the cached or probed native media capability for the current runtime.
pub async fn get_media_capability() -> MediaBackendCapability {
    if !is_tauri() {
        return MediaBackendCapability::FallbackWeb;
    }
    if let Some(cap) = CACHED_CAPABILITY.with(|c| *c.borrow()) {
        return cap;
    }
    let cap = match invoke_command(CommandArgs::VoiceGetCapabilities.to_json()).await {
        CommandResult::Ok(CommandResponse::VoiceCapabilities(c)) => c,
        _ => MediaBackendCapability::FallbackWeb,
    };
    CACHED_CAPABILITY.with(|c| *c.borrow_mut() = Some(cap));
    cap
}

/// Returns true if the current browser/WebView exposes `navigator.mediaDevices.getDisplayMedia`.
pub fn supports_web_display_media() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Ok(media_devices) = window.navigator().media_devices() else {
        return false;
    };
    js_sys::Reflect::get(&media_devices, &JsValue::from_str("getDisplayMedia"))
        .ok()
        .is_some_and(|val| val.is_function())
}

/// Returns true if WebCodecs GPU `VideoDecoder` is available in the current WebView/browser.
#[allow(dead_code)]
pub fn has_webcodecs_video_decoder() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    js_sys::Reflect::get(&window, &JsValue::from_str("VideoDecoder"))
        .ok()
        .is_some_and(|val| val.is_function())
}

/// Enumerates monitors and windows via `crates/media-native` on Desktop/Android.
pub async fn list_capture_targets() -> Result<Vec<CaptureTargetInfo>, String> {
    if !is_tauri() {
        return Ok(Vec::new());
    }
    match invoke_command(CommandArgs::VoiceListCaptureTargets.to_json()).await {
        CommandResult::Ok(CommandResponse::VoiceCaptureTargets(targets)) => Ok(targets),
        CommandResult::Error(err) => Err(err.to_string()),
        _ => Ok(Vec::new()),
    }
}

pub async fn native_connect(
    channel_id: ChannelId,
    ice_servers: Vec<IceServerConfig>,
    muted: bool,
    deafened: bool,
) -> Result<(), String> {
    match invoke_command(
        CommandArgs::VoiceConnect {
            channel_id,
            ice_servers,
            muted,
            deafened,
        }
        .to_json(),
    )
    .await
    {
        CommandResult::Ok(_) => Ok(()),
        CommandResult::Error(err) => Err(err.to_string()),
    }
}

pub async fn native_disconnect() {
    let _ = invoke_command(CommandArgs::VoiceDisconnect.to_json()).await;
}

#[allow(dead_code)]
pub async fn native_handle_signal(
    channel_id: ChannelId,
    signal: VoiceSignalData,
) -> Result<(), String> {
    match invoke_command(CommandArgs::VoiceHandleSignal { channel_id, signal }.to_json()).await {
        CommandResult::Ok(_) => Ok(()),
        CommandResult::Error(err) => Err(err.to_string()),
    }
}

pub async fn native_set_muted(muted: bool) {
    let _ = invoke_command(CommandArgs::VoiceSetMuted { muted }.to_json()).await;
}

pub async fn native_set_deafened(deafened: bool) {
    let _ = invoke_command(CommandArgs::VoiceSetDeafened { deafened }.to_json()).await;
}

pub async fn native_set_participant_volume(user_id: UserId, volume: f32) {
    let _ = invoke_command(CommandArgs::VoiceSetRemoteVolume { user_id, volume }.to_json()).await;
}

pub async fn native_start_screen_share(
    target_id: String,
    include_audio: bool,
    codec: VideoCodecPreference,
    quality: VideoStreamQuality,
) -> Result<NativeScreenStreamInfo, String> {
    match invoke_command(
        CommandArgs::VoiceStartScreenShare {
            target_id,
            include_audio,
            codec,
            quality,
        }
        .to_json(),
    )
    .await
    {
        CommandResult::Ok(CommandResponse::VoiceNativeScreenStarted(info)) => Ok(info),
        CommandResult::Ok(_) => Err("Unexpected native screen share response".to_string()),
        CommandResult::Error(err) => Err(err.to_string()),
    }
}

pub async fn native_stop_screen_share() -> Result<(), String> {
    match invoke_command(CommandArgs::VoiceStopScreenShare.to_json()).await {
        CommandResult::Ok(_) => Ok(()),
        CommandResult::Error(err) => Err(err.to_string()),
    }
}

pub async fn native_set_screen_audio(enabled: bool) {
    let _ = invoke_command(CommandArgs::VoiceSetScreenAudio { enabled }.to_json()).await;
}

pub async fn native_set_video_codec(codec: VideoCodecPreference) -> Result<(), String> {
    match invoke_command(CommandArgs::VoiceSetCodec { codec }.to_json()).await {
        CommandResult::Ok(_) => Ok(()),
        CommandResult::Error(err) => Err(err.to_string()),
    }
}

pub async fn native_set_stream_quality(
    track_kind: gilvave_core::dto::voice::VoiceVideoTrackKind,
    quality: VideoStreamQuality,
) -> Result<(), String> {
    match invoke_command(
        CommandArgs::VoiceSetStreamQuality {
            track_kind,
            quality,
        }
        .to_json(),
    )
    .await
    {
        CommandResult::Ok(_) => Ok(()),
        CommandResult::Error(err) => Err(err.to_string()),
    }
}

#[must_use]
pub fn has_android_native_media() -> bool {
    native_stream_bridge::has_android_native_media()
}

pub fn android_voice_service_start(with_camera: bool) {
    native_stream_bridge::android_voice_service_start(with_camera);
}

pub fn android_voice_service_stop() {
    native_stream_bridge::android_voice_service_stop();
}

pub fn android_set_screen_audio(enabled: bool) {
    native_stream_bridge::android_set_screen_audio(enabled);
}

pub async fn list_available_cameras() -> Vec<CameraDeviceInfo> {
    if has_android_native_media() {
        let json = native_stream_bridge::android_list_cameras_json();
        return serde_json::from_str(&json).unwrap_or_default();
    }
    let json = native_stream_bridge::enumerate_web_cameras_json().await;
    serde_json::from_str(&json).unwrap_or_default()
}

pub async fn android_start_camera(
    camera_id: Option<&str>,
    quality: VideoStreamQuality,
) -> Result<NativeScreenStreamInfo, String> {
    let (w, h) = quality.resolution.dimensions().unwrap_or((1280, 720));
    let args = serde_json::json!([
        camera_id.unwrap_or(""),
        w,
        h,
        quality.fps.as_u16(),
        quality.max_bitrate_bps
    ])
    .to_string();
    let res = native_stream_bridge::android_invoke_async("startCamera", &args).await?;
    serde_json::from_str(&res).map_err(|err| format!("Invalid Android camera stream JSON: {err}"))
}

pub async fn android_switch_camera(
    camera_id: &str,
    quality: VideoStreamQuality,
) -> Result<NativeScreenStreamInfo, String> {
    let (w, h) = quality.resolution.dimensions().unwrap_or((1280, 720));
    let args = serde_json::json!([
        camera_id,
        w,
        h,
        quality.fps.as_u16(),
        quality.max_bitrate_bps
    ])
    .to_string();
    let res = native_stream_bridge::android_invoke_async("switchCamera", &args).await?;
    serde_json::from_str(&res).map_err(|err| format!("Invalid Android camera stream JSON: {err}"))
}

pub async fn android_update_camera_quality(quality: VideoStreamQuality) -> Result<(), String> {
    let (w, h) = quality.resolution.dimensions().unwrap_or((1280, 720));
    let args = serde_json::json!([w, h, quality.fps.as_u16(), quality.max_bitrate_bps]).to_string();
    native_stream_bridge::android_invoke_async("updateCameraQuality", &args).await?;
    Ok(())
}

pub async fn android_stop_camera() -> Result<(), String> {
    native_stream_bridge::android_invoke_async("stopCamera", "[]").await?;
    Ok(())
}

pub async fn android_start_screen_share(
    include_audio: bool,
    quality: VideoStreamQuality,
) -> Result<NativeScreenStreamInfo, String> {
    let (w, h) = quality.resolution.dimensions().unwrap_or((2560, 1440));
    let args = serde_json::json!([
        w,
        h,
        quality.fps.as_u16(),
        quality.max_bitrate_bps,
        include_audio
    ])
    .to_string();
    let res = native_stream_bridge::android_invoke_async("startScreenShare", &args).await?;
    serde_json::from_str(&res).map_err(|err| format!("Invalid Android screen stream JSON: {err}"))
}

pub async fn android_update_screen_quality(quality: VideoStreamQuality) -> Result<(), String> {
    let (w, h) = quality.resolution.dimensions().unwrap_or((2560, 1440));
    let args = serde_json::json!([w, h, quality.fps.as_u16(), quality.max_bitrate_bps]).to_string();
    native_stream_bridge::android_invoke_async("updateScreenQuality", &args).await?;
    Ok(())
}

pub async fn android_stop_screen_share() -> Result<(), String> {
    native_stream_bridge::android_invoke_async("stopScreenShare", "[]").await?;
    Ok(())
}
