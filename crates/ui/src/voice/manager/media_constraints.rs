use std::cell::Cell;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{MediaStreamTrack, RtcConfiguration, RtcIceServer};

use gilvave_core::{
    dto::voice::{
        CameraDeviceInfo, IceServerConfig, SimulcastLayerTier, VideoLayerMeta,
        VideoResolutionPreset, VideoStreamQuality, VoiceVideoTrackKind,
    },
    ids::UserId,
};

use crate::components::common::VoiceContext;

use super::{ALLOW_DIRECT_MEDIA_FOR_CALL, ICE_SERVERS, VOICE_PROXY_POLICY, VoiceManager};

pub(super) fn get_sdp_from_js(val: &JsValue) -> String {
    js_sys::Reflect::get(val, &JsValue::from_str("sdp"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

pub(super) fn parse_prefixed_user_id(value: &str, prefixes: &[&str]) -> Option<UserId> {
    for prefix in prefixes {
        let Some(rest) = value.strip_prefix(prefix) else {
            continue;
        };
        if let Ok(uid) = gilvave_core::uuid::Uuid::parse_str(rest) {
            return Some(UserId::from(uid));
        }
        if rest.len() > 36
            && rest.as_bytes().get(36) == Some(&b'-')
            && let Ok(uid) = gilvave_core::uuid::Uuid::parse_str(&rest[..36])
        {
            return Some(UserId::from(uid));
        }
    }
    None
}

pub(super) fn build_audio_track_constraints(is_voice_mic: bool) -> JsValue {
    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &obj,
        &JsValue::from_str("echoCancellation"),
        &JsValue::from_bool(is_voice_mic),
    );
    let _ = js_sys::Reflect::set(
        &obj,
        &JsValue::from_str("noiseSuppression"),
        &JsValue::from_bool(is_voice_mic),
    );
    let _ = js_sys::Reflect::set(
        &obj,
        &JsValue::from_str("autoGainControl"),
        &JsValue::from_bool(is_voice_mic),
    );
    let _ = js_sys::Reflect::set(
        &obj,
        &JsValue::from_str("channelCount"),
        &JsValue::from_f64(if is_voice_mic { 1.0 } else { 2.0 }),
    );
    obj.into()
}

pub(super) async fn apply_sender_max_bitrate(sender: &web_sys::RtcRtpSender, max_bitrate_bps: u32) {
    let params = sender.get_parameters();
    let encodings = params.get_encodings().unwrap_or_default();
    if encodings.length() == 0 {
        let enc = web_sys::RtcRtpEncodingParameters::new();
        enc.set_max_bitrate(max_bitrate_bps);
        let arr = js_sys::Array::new();
        arr.push(&enc);
        params.set_encodings(&arr);
    } else {
        for i in 0..encodings.length() {
            let item = encodings.get(i);
            let _ = js_sys::Reflect::set(
                &item,
                &JsValue::from_str("maxBitrate"),
                &JsValue::from_f64(f64::from(max_bitrate_bps)),
            );
        }
        params.set_encodings(&encodings);
    }
    let _ =
        wasm_bindgen_futures::JsFuture::from(sender.set_parameters_with_parameters(&params)).await;
}

pub(super) fn save_quality_preference(kind: VoiceVideoTrackKind, quality: VideoStreamQuality) {
    let key = match kind {
        VoiceVideoTrackKind::Screen => "gilvave_screen_quality",
        VoiceVideoTrackKind::Camera => "gilvave_camera_quality",
    };
    if let Ok(json) = serde_json::to_string(&quality)
        && let Some(storage) = web_sys::window()
            .and_then(|w| w.local_storage().ok())
            .flatten()
    {
        let _ = storage.set_item(key, &json);
    }
}

pub(super) fn build_video_track_constraints(
    quality: VideoStreamQuality,
    device_id: Option<&str>,
) -> JsValue {
    build_video_track_constraints_ex(quality, device_id, false)
}

pub(super) fn build_video_track_constraints_ex(
    quality: VideoStreamQuality,
    device_id: Option<&str>,
    exact_device: bool,
) -> JsValue {
    let obj = js_sys::Object::new();

    let fps_obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &fps_obj,
        &JsValue::from_str("ideal"),
        &JsValue::from_f64(f64::from(quality.fps.as_u16())),
    );
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("frameRate"), &fps_obj);

    if let Some((w, h)) = quality.resolution.dimensions() {
        let w_obj = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &w_obj,
            &JsValue::from_str("ideal"),
            &JsValue::from_f64(f64::from(w)),
        );
        let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("width"), &w_obj);

        let h_obj = js_sys::Object::new();
        let _ = js_sys::Reflect::set(
            &h_obj,
            &JsValue::from_str("ideal"),
            &JsValue::from_f64(f64::from(h)),
        );
        let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("height"), &h_obj);
    }

    if let Some(id) = device_id
        && !id.is_empty()
    {
        let dev_obj = js_sys::Object::new();
        let key = if exact_device { "exact" } else { "ideal" };
        let _ = js_sys::Reflect::set(&dev_obj, &JsValue::from_str(key), &JsValue::from_str(id));
        let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("deviceId"), &dev_obj);
    }

    obj.into()
}

pub(super) fn save_selected_camera_id(camera_id: &str) {
    if let Some(storage) = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
    {
        let _ = storage.set_item("gilvave_selected_camera_id", camera_id);
    }
}

pub(super) fn selected_camera_info(voice_ctx: VoiceContext) -> Option<CameraDeviceInfo> {
    let selected_id = voice_ctx.selected_camera_id.get_clone_untracked();
    let cams = voice_ctx.available_cameras.get_clone_untracked();
    let mut matched = selected_id
        .as_ref()
        .and_then(|id| cams.iter().find(|c| &c.id == id).cloned())
        .or_else(|| cams.first().cloned())?;

    if let Some((w, h, fps)) = voice_ctx.active_camera_capabilities.get_untracked() {
        if w > 0 && h > 0 {
            matched.max_width = Some(w);
            matched.max_height = Some(h);
        }
        if fps > 0 {
            matched.max_fps = Some(fps);
        }
    }
    Some(matched)
}

pub(super) fn clamp_camera_quality_for_context(
    voice_ctx: VoiceContext,
    quality: VideoStreamQuality,
) -> VideoStreamQuality {
    let Some(cam) = selected_camera_info(voice_ctx) else {
        return quality;
    };
    let clamped = cam.clamp_quality(quality);
    if clamped != voice_ctx.camera_quality.get_untracked() {
        voice_ctx.camera_quality.set(clamped);
        save_quality_preference(VoiceVideoTrackKind::Camera, clamped);
    }
    clamped
}

pub(super) fn build_display_constraints(
    include_audio: bool,
    quality: VideoStreamQuality,
) -> JsValue {
    let root = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &root,
        &JsValue::from_str("video"),
        &build_video_track_constraints(quality, None),
    );
    if include_audio {
        let _ = js_sys::Reflect::set(
            &root,
            &JsValue::from_str("audio"),
            &build_audio_track_constraints(false),
        );
    } else {
        let _ = js_sys::Reflect::set(
            &root,
            &JsValue::from_str("audio"),
            &JsValue::from_bool(false),
        );
    }
    root.into()
}

pub(super) fn apply_content_hint(track: &MediaStreamTrack, quality: VideoStreamQuality) {
    let hint = if quality.fps.as_u16() >= 60 {
        "motion"
    } else {
        "detail"
    };
    let _ = js_sys::Reflect::set(
        track,
        &JsValue::from_str("contentHint"),
        &JsValue::from_str(hint),
    );
}

pub(super) async fn apply_video_track_constraints(
    track: &MediaStreamTrack,
    quality: VideoStreamQuality,
) -> Result<(), String> {
    apply_content_hint(track, quality);
    let constraints = build_video_track_constraints(quality, None);
    let func_val = js_sys::Reflect::get(track, &JsValue::from_str("applyConstraints"))
        .map_err(|e| format!("applyConstraints lookup failed: {e:?}"))?;
    let Ok(func) = func_val.dyn_into::<js_sys::Function>() else {
        return Ok(());
    };
    let promise_val = func
        .call1(track, &constraints)
        .map_err(|e| format!("applyConstraints failed: {e:?}"))?;
    let Ok(promise) = promise_val.dyn_into::<js_sys::Promise>() else {
        return Ok(());
    };
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(|e| format!("applyConstraints rejected: {e:?}"))
}

pub(super) fn read_video_track_settings(track: &MediaStreamTrack) -> Option<(u32, u32, u16)> {
    let func_val = js_sys::Reflect::get(track, &JsValue::from_str("getSettings")).ok()?;
    let func = func_val.dyn_into::<js_sys::Function>().ok()?;
    let settings = func.call0(track).ok()?;
    let width = js_sys::Reflect::get(&settings, &JsValue::from_str("width"))
        .ok()
        .and_then(|v| v.as_f64())
        .map(|v| v.round().max(0.0) as u32)?;
    let height = js_sys::Reflect::get(&settings, &JsValue::from_str("height"))
        .ok()
        .and_then(|v| v.as_f64())
        .map(|v| v.round().max(0.0) as u32)?;
    if width == 0 || height == 0 {
        return None;
    }
    let fps = js_sys::Reflect::get(&settings, &JsValue::from_str("frameRate"))
        .ok()
        .and_then(|v| v.as_f64())
        .map_or(30, |v| (v.round().max(1.0) as u16).min(240));
    Some((width, height, fps))
}

pub(super) fn read_track_device_id(track: &MediaStreamTrack) -> Option<String> {
    let func_val = js_sys::Reflect::get(track, &JsValue::from_str("getSettings")).ok()?;
    let func = func_val.dyn_into::<js_sys::Function>().ok()?;
    let settings = func.call0(track).ok()?;
    js_sys::Reflect::get(&settings, &JsValue::from_str("deviceId"))
        .ok()
        .and_then(|v| v.as_string())
        .filter(|s| !s.is_empty())
}

pub(super) async fn apply_video_sender_parameters(
    sender: &web_sys::RtcRtpSender,
    kind: VoiceVideoTrackKind,
    quality: VideoStreamQuality,
) {
    let params = sender.get_parameters();
    let degradation = match (kind, quality.resolution, quality.fps.as_u16()) {
        (VoiceVideoTrackKind::Screen, VideoResolutionPreset::P720, 60) => "maintain-framerate",
        (_, VideoResolutionPreset::P480, _) | (_, VideoResolutionPreset::P1080, 60) => "balanced",
        _ => "maintain-resolution",
    };
    let _ = js_sys::Reflect::set(
        &params,
        &JsValue::from_str("degradationPreference"),
        &JsValue::from_str(degradation),
    );

    let max_fps = f64::from(quality.fps.as_u16());
    let max_bps = f64::from(quality.max_bitrate_bps);
    let encodings = params.get_encodings().unwrap_or_default();
    if encodings.length() == 0 {
        let enc = web_sys::RtcRtpEncodingParameters::new();
        enc.set_max_bitrate(quality.max_bitrate_bps);
        let _ = js_sys::Reflect::set(
            &enc,
            &JsValue::from_str("maxFramerate"),
            &JsValue::from_f64(max_fps),
        );
        let arr = js_sys::Array::new();
        arr.push(&enc);
        params.set_encodings(&arr);
    } else {
        for i in 0..encodings.length() {
            let item = encodings.get(i);
            let _ = js_sys::Reflect::set(
                &item,
                &JsValue::from_str("maxBitrate"),
                &JsValue::from_f64(max_bps),
            );
            let _ = js_sys::Reflect::set(
                &item,
                &JsValue::from_str("maxFramerate"),
                &JsValue::from_f64(max_fps),
            );
        }
        params.set_encodings(&encodings);
    }
    let _ =
        wasm_bindgen_futures::JsFuture::from(sender.set_parameters_with_parameters(&params)).await;
}

fn pixel_rate(q: VideoStreamQuality) -> u64 {
    let (w, h) = q.resolution.dimensions().unwrap_or((2560, 1440));
    u64::from(w) * u64::from(h) * u64::from(q.fps.as_u16())
}

pub(super) fn crosses_h264_level_boundary(
    prev: VideoStreamQuality,
    next: VideoStreamQuality,
) -> bool {
    const LOW_THRESHOLD: u64 = 1280 * 720 * 30;
    const HIGH_THRESHOLD: u64 = 1920 * 1080 * 60;
    let p = pixel_rate(prev);
    let n = pixel_rate(next);
    (p <= LOW_THRESHOLD && n >= HIGH_THRESHOLD) || (n <= LOW_THRESHOLD && p >= HIGH_THRESHOLD)
}

pub(super) fn build_single_high_layer(
    quality: VideoStreamQuality,
    fallback_dims: (u32, u32),
) -> Vec<VideoLayerMeta> {
    let (width, height) = quality.resolution.dimensions().unwrap_or(fallback_dims);
    vec![VideoLayerMeta {
        tier: SimulcastLayerTier::High,
        rid: None,
        width,
        height,
        fps: quality.fps.as_u16(),
        max_bitrate_bps: quality.max_bitrate_bps,
    }]
}

pub(super) fn tune_screen_audio_opus_sdp(sdp: &str, screen_audio_mid: Option<&str>) -> String {
    let Some(target_mid) = screen_audio_mid else {
        return sdp.to_string();
    };
    let mut out = String::with_capacity(sdp.len() + 64);
    let mut in_target_section = false;
    let mut opus_pt: Option<String> = None;

    for line in sdp.split("\r\n") {
        if line.starts_with("m=") {
            in_target_section = false;
            opus_pt = None;
        } else if let Some(mid) = line.strip_prefix("a=mid:") {
            in_target_section = mid.trim() == target_mid;
        }

        if in_target_section
            && line.starts_with("a=rtpmap:")
            && line.to_ascii_lowercase().contains("opus/48000")
            && let Some(pt) = line
                .strip_prefix("a=rtpmap:")
                .and_then(|rest| rest.split_whitespace().next())
        {
            opus_pt = Some(pt.to_string());
        }

        if in_target_section
            && let Some(ref pt) = opus_pt
            && let Some(rest) = line.strip_prefix(&format!("a=fmtp:{pt} "))
        {
            let mut updated = rest.to_string();
            if !updated.contains("stereo=1") {
                updated.push_str(";stereo=1;sprop-stereo=1");
            }
            if !updated.contains("maxaveragebitrate=") {
                updated.push_str(";maxaveragebitrate=160000");
            }
            out.push_str(&format!("a=fmtp:{pt} {updated}\r\n"));
            continue;
        }

        if !line.is_empty() {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out
}

pub(super) fn create_rtc_configuration() -> Result<RtcConfiguration, JsValue> {
    let config = RtcConfiguration::new();
    let policy = VOICE_PROXY_POLICY.with(|c| c.borrow().clone());
    let allow_direct = ALLOW_DIRECT_MEDIA_FOR_CALL.with(Cell::get);
    let has_proxy_turn = VoiceManager::has_routable_proxy_turn_server();

    let relay_only = if !policy.manual_proxy {
        false
    } else if has_proxy_turn && !allow_direct {
        true
    } else if policy.strict && !allow_direct {
        return Err(JsValue::from_str(
            "Strict proxy mode blocks direct WebRTC media without a reachable TURN-TCP/TLS server",
        ));
    } else {
        false
    };

    if relay_only {
        config.set_ice_transport_policy(web_sys::RtcIceTransportPolicy::Relay);
    }

    let ice_servers = js_sys::Array::new();
    let configured = ICE_SERVERS.with(|cell| cell.borrow().clone());
    let entries = if configured.is_empty() && !relay_only {
        vec![IceServerConfig {
            urls: vec!["stun:127.0.0.1:3478".to_string()],
            username: None,
            credential: None,
        }]
    } else {
        configured
    };

    for entry in entries {
        let filtered_urls: Vec<String> = entry
            .urls
            .iter()
            .filter_map(|url| {
                if relay_only {
                    gilvave_core::dto::voice::is_routable_proxy_turn_url(url)
                        .then(|| url.to_string())
                } else if let Some(ref ov) = policy.server_host_override {
                    Some(gilvave_core::dto::voice::rewrite_loopback_ice_url(url, ov))
                } else {
                    Some(url.to_string())
                }
            })
            .collect();
        if filtered_urls.is_empty() {
            continue;
        }
        let ice_server = RtcIceServer::new();
        let urls = js_sys::Array::new();
        for url in &filtered_urls {
            urls.push(&js_sys::JsString::from(url.as_str()));
        }
        ice_server.set_urls(&urls.into());
        if let Some(ref username) = entry.username
            && !username.is_empty()
        {
            ice_server.set_username(username);
        }
        if let Some(ref credential) = entry.credential
            && !credential.is_empty()
        {
            ice_server.set_credential(credential);
        }
        ice_servers.push(&ice_server.into());
    }

    config.set_ice_servers(&ice_servers.into());
    Ok(config)
}
