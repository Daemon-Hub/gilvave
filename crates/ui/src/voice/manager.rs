//! Serialized client voice controller (`WebMediaBackend` + `NativeMediaBackend` bridge).

use futures_channel::{
    mpsc::{UnboundedSender, unbounded},
    oneshot,
};
use futures_util::{
    StreamExt,
    future::{Either, select},
    lock::Mutex,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{
    AudioContext, GainNode, HtmlAudioElement, MediaStream, MediaStreamAudioSourceNode,
    MediaStreamTrack, RtcConfiguration, RtcIceCandidateInit, RtcIceServer, RtcPeerConnection,
    RtcPeerConnectionIceEvent, RtcPeerConnectionState, RtcSdpType, RtcSessionDescriptionInit,
    RtcSignalingState, RtcTrackEvent,
};

use gilvave_core::{
    dto::voice::{
        CameraDeviceInfo, CameraFacing, IceServerConfig, MediaBackendCapability,
        PublishedTrackMeta, SimulcastLayerTier, SubscribedTrackMeta, VideoCodecPreference,
        VideoFpsPreset, VideoLayerMeta, VideoResolutionPreset, VideoStreamQuality,
        VoiceSessionType, VoiceSignalData, VoiceTrackSource, VoiceVideoTrackKind,
    },
    ids::{ChannelId, UserId},
};

use crate::{
    components::common::{UserProfileContext, VoiceConnectionStatus, VoiceContext},
    gateway::service::WsService,
    voice::{
        native_bridge,
        native_stream_bridge::{self, NativeScreenStreamHandle},
        vad::VadController,
    },
};

type ScreenEndedClosure = Rc<RefCell<Option<Closure<dyn Fn()>>>>;
type PublisherAnswer = Rc<RefCell<Option<oneshot::Sender<Result<(), String>>>>>;
type StreamQualityReply = oneshot::Sender<Result<Option<(u32, u32, u16)>, String>>;

const PUBLISHER_ANSWER_TIMEOUT_MS: u32 = 10_000;
const WS_RECONNECT_GRACE_MS: u32 = 20_000;
const MIC_OPUS_MAX_BITRATE_BPS: u32 = 64_000;
const SCREEN_AUDIO_OPUS_MAX_BITRATE_BPS: u32 = 160_000;

struct RemoteAudioBinding {
    element: HtmlAudioElement,
    track: MediaStreamTrack,
    source_node: Option<MediaStreamAudioSourceNode>,
    gain_node: Option<GainNode>,
    track_id: String,
    _on_ended: Option<Closure<dyn Fn()>>,
}

impl RemoteAudioBinding {
    fn dispose(&mut self) {
        self.track.set_onended(None);
        self._on_ended = None;
        if let Some(source) = self.source_node.take() {
            let _ = source.disconnect();
        }
        if let Some(gain) = self.gain_node.take() {
            let _ = gain.disconnect();
        }
        let _ = self.element.pause();
        self.element.set_src_object(None);
        self.element.remove();
    }
}

impl Drop for RemoteAudioBinding {
    fn drop(&mut self) {
        self.dispose();
    }
}

enum VoiceControlCommand {
    Connect {
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Disconnect {
        voice_ctx: VoiceContext,
        user_id: Option<UserId>,
        reply: oneshot::Sender<()>,
    },
    ToggleCamera {
        voice_ctx: VoiceContext,
        reply: oneshot::Sender<Result<(), String>>,
    },
    SwitchCamera {
        voice_ctx: VoiceContext,
        camera_id: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    StartScreenShare {
        voice_ctx: VoiceContext,
        native_target_id: Option<String>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    StopScreenShare {
        voice_ctx: VoiceContext,
        reply: oneshot::Sender<Result<(), String>>,
    },
    SetScreenAudio {
        voice_ctx: VoiceContext,
        enabled: bool,
        reply: oneshot::Sender<Result<(), String>>,
    },
    UpdateCodec {
        codec: VideoCodecPreference,
        reply: oneshot::Sender<Result<(), String>>,
    },
    SetStreamQuality {
        voice_ctx: VoiceContext,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
        reply: StreamQualityReply,
    },
    IceRestart {
        channel_id: ChannelId,
    },
    RejoinAfterReassign {
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
    },
}

enum VoiceSignalCommand {
    Handle {
        channel_id: ChannelId,
        signal: VoiceSignalData,
        reply: oneshot::Sender<Result<(), String>>,
    },
}

struct ActiveCall {
    channel_id: ChannelId,
    session_epoch: u64,
    using_native_transport: bool,
    publisher_pc: RtcPeerConnection,
    publisher_negotiation: Rc<Mutex<()>>,
    publisher_answer: PublisherAnswer,
    subscriber_pc: RtcPeerConnection,
    pending_pub_candidates: Rc<RefCell<Vec<RtcIceCandidateInit>>>,
    pending_sub_candidates: Rc<RefCell<Vec<RtcIceCandidateInit>>>,
    subscribed_tracks: Rc<RefCell<Vec<SubscribedTrackMeta>>>,
    _mic_stream: MediaStream,
    mic_track: MediaStreamTrack,
    mic_sender: web_sys::RtcRtpSender,
    vad: Option<VadController>,
    remote_audio: Rc<RefCell<HashMap<UserId, RemoteAudioBinding>>>,
    unidentified_audio: Rc<RefCell<HashMap<String, RemoteAudioBinding>>>,
    audio_ctx: Option<AudioContext>,
    _on_publisher_ice: Closure<dyn Fn(RtcPeerConnectionIceEvent)>,
    _on_subscriber_ice: Closure<dyn Fn(RtcPeerConnectionIceEvent)>,
    _on_subscriber_track: Closure<dyn Fn(RtcTrackEvent)>,
    _on_publisher_state: Closure<dyn Fn()>,
    _on_subscriber_state: Closure<dyn Fn()>,
    camera_stream: Rc<RefCell<Option<MediaStream>>>,
    native_camera_handle: Rc<RefCell<Option<NativeScreenStreamHandle>>>,
    camera_sender: Rc<RefCell<Option<web_sys::RtcRtpSender>>>,
    screen_stream: Rc<RefCell<Option<MediaStream>>>,
    native_screen_handle: Rc<RefCell<Option<NativeScreenStreamHandle>>>,
    screen_sender: Rc<RefCell<Option<web_sys::RtcRtpSender>>>,
    screen_audio_sender: Rc<RefCell<Option<web_sys::RtcRtpSender>>>,
    active_camera_quality: Rc<RefCell<VideoStreamQuality>>,
    active_screen_quality: Rc<RefCell<VideoStreamQuality>>,
    active_video_codec: Rc<RefCell<VideoCodecPreference>>,
    remote_video_tracks: Rc<RefCell<HashMap<(UserId, VoiceVideoTrackKind), MediaStreamTrack>>>,
    remote_track_codecs: Rc<RefCell<HashMap<(UserId, VoiceVideoTrackKind), VideoCodecPreference>>>,
    _on_screen_ended: ScreenEndedClosure,
}

thread_local! {
    static ACTIVE_CALL: Rc<RefCell<Option<ActiveCall>>> = Rc::new(RefCell::new(None));
    static CONTROL_TX: RefCell<Option<UnboundedSender<VoiceControlCommand>>> = const { RefCell::new(None) };
    static SIGNAL_TX: RefCell<Option<UnboundedSender<VoiceSignalCommand>>> = const { RefCell::new(None) };
    static PENDING_REMOTE_VIDEO_TRACKS: RefCell<Vec<(MediaStream, MediaStreamTrack, String, String)>> = const { RefCell::new(Vec::new()) };
    static CONNECT_GENERATION: Cell<u64> = const { Cell::new(0) };
    static SESSION_EPOCH: Cell<u64> = const { Cell::new(0) };
    static WS_GRACE_GENERATION: Cell<u64> = const { Cell::new(0) };
    static LAST_ICE_RESTART_MS: Cell<f64> = const { Cell::new(0.0) };
    static MUTED_BY_DEAFEN: Cell<bool> = const { Cell::new(false) };
    static ICE_SERVERS: RefCell<Vec<IceServerConfig>> = const { RefCell::new(Vec::new()) };
    static USER_VOLUMES: RefCell<HashMap<UserId, f64>> = RefCell::new(HashMap::new());
}

fn get_active_call_cell() -> Rc<RefCell<Option<ActiveCall>>> {
    ACTIVE_CALL.with(Rc::clone)
}

fn ensure_control_actor() -> UnboundedSender<VoiceControlCommand> {
    CONTROL_TX.with(|cell| {
        if let Some(ref tx) = *cell.borrow()
            && !tx.is_closed()
        {
            return tx.clone();
        }
        let (tx, mut rx) = unbounded::<VoiceControlCommand>();
        *cell.borrow_mut() = Some(tx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            while let Some(cmd) = rx.next().await {
                match cmd {
                    VoiceControlCommand::Connect {
                        channel_id,
                        voice_ctx,
                        user_profile,
                        reply,
                    } => {
                        let res =
                            VoiceManager::connect_inner(channel_id, voice_ctx, user_profile).await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::Disconnect {
                        voice_ctx,
                        user_id,
                        reply,
                    } => {
                        VoiceManager::disconnect_inner(voice_ctx, user_id).await;
                        let _ = reply.send(());
                    }
                    VoiceControlCommand::ToggleCamera { voice_ctx, reply } => {
                        let res = VoiceManager::toggle_camera_inner(voice_ctx).await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::SwitchCamera {
                        voice_ctx,
                        camera_id,
                        reply,
                    } => {
                        let res = VoiceManager::switch_camera_inner(voice_ctx, camera_id).await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::StartScreenShare {
                        voice_ctx,
                        native_target_id,
                        reply,
                    } => {
                        let res =
                            VoiceManager::start_screen_share_inner(voice_ctx, native_target_id)
                                .await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::StopScreenShare { voice_ctx, reply } => {
                        let res = VoiceManager::stop_screen_share_inner(voice_ctx).await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::SetScreenAudio {
                        voice_ctx,
                        enabled,
                        reply,
                    } => {
                        let res = VoiceManager::set_screen_audio_inner(voice_ctx, enabled).await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::UpdateCodec { codec, reply } => {
                        let res = VoiceManager::update_active_video_codec_inner(codec).await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::SetStreamQuality {
                        voice_ctx,
                        track_kind,
                        quality,
                        reply,
                    } => {
                        let res =
                            VoiceManager::set_stream_quality_inner(voice_ctx, track_kind, quality)
                                .await;
                        let _ = reply.send(res);
                    }
                    VoiceControlCommand::IceRestart { channel_id } => {
                        VoiceManager::perform_ice_restart(channel_id).await;
                    }
                    VoiceControlCommand::RejoinAfterReassign {
                        channel_id,
                        voice_ctx,
                        user_profile,
                    } => {
                        if VoiceManager::active_channel_id() == Some(channel_id) {
                            voice_ctx
                                .connection_status
                                .set(VoiceConnectionStatus::Reconnecting);
                            let uid = user_profile.user_id.get_untracked();
                            VoiceManager::disconnect_call_preserve_ui(voice_ctx, uid, false).await;
                            let _ =
                                VoiceManager::connect_inner(channel_id, voice_ctx, user_profile)
                                    .await;
                        }
                    }
                }
            }
        });
        tx
    })
}

fn ensure_signal_actor() -> UnboundedSender<VoiceSignalCommand> {
    SIGNAL_TX.with(|cell| {
        if let Some(ref tx) = *cell.borrow()
            && !tx.is_closed()
        {
            return tx.clone();
        }
        let (tx, mut rx) = unbounded::<VoiceSignalCommand>();
        *cell.borrow_mut() = Some(tx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            while let Some(cmd) = rx.next().await {
                match cmd {
                    VoiceSignalCommand::Handle {
                        channel_id,
                        signal,
                        reply,
                    } => {
                        let res = VoiceManager::handle_signal_inner(channel_id, signal).await;
                        let _ = reply.send(res);
                    }
                }
            }
        });
        tx
    })
}

fn get_sdp_from_js(val: &JsValue) -> String {
    js_sys::Reflect::get(val, &JsValue::from_str("sdp"))
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

fn parse_prefixed_user_id(value: &str, prefixes: &[&str]) -> Option<UserId> {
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

fn build_audio_track_constraints(is_voice_mic: bool) -> JsValue {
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

async fn apply_sender_max_bitrate(sender: &web_sys::RtcRtpSender, max_bitrate_bps: u32) {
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

fn save_quality_preference(kind: VoiceVideoTrackKind, quality: VideoStreamQuality) {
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

fn build_video_track_constraints(quality: VideoStreamQuality, device_id: Option<&str>) -> JsValue {
    build_video_track_constraints_ex(quality, device_id, false)
}

fn build_video_track_constraints_ex(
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

fn save_selected_camera_id(camera_id: &str) {
    if let Some(storage) = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
    {
        let _ = storage.set_item("gilvave_selected_camera_id", camera_id);
    }
}

fn selected_camera_info(voice_ctx: VoiceContext) -> Option<CameraDeviceInfo> {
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

fn clamp_camera_quality_for_context(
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

fn build_display_constraints(include_audio: bool, quality: VideoStreamQuality) -> JsValue {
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

fn apply_content_hint(track: &MediaStreamTrack, quality: VideoStreamQuality) {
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

async fn apply_video_track_constraints(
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

fn read_video_track_settings(track: &MediaStreamTrack) -> Option<(u32, u32, u16)> {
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

fn read_track_device_id(track: &MediaStreamTrack) -> Option<String> {
    let func_val = js_sys::Reflect::get(track, &JsValue::from_str("getSettings")).ok()?;
    let func = func_val.dyn_into::<js_sys::Function>().ok()?;
    let settings = func.call0(track).ok()?;
    js_sys::Reflect::get(&settings, &JsValue::from_str("deviceId"))
        .ok()
        .and_then(|v| v.as_string())
        .filter(|s| !s.is_empty())
}

async fn apply_video_sender_parameters(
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

fn crosses_h264_level_boundary(prev: VideoStreamQuality, next: VideoStreamQuality) -> bool {
    const LOW_THRESHOLD: u64 = 1280 * 720 * 30;
    const HIGH_THRESHOLD: u64 = 1920 * 1080 * 60;
    let p = pixel_rate(prev);
    let n = pixel_rate(next);
    (p <= LOW_THRESHOLD && n >= HIGH_THRESHOLD) || (n <= LOW_THRESHOLD && p >= HIGH_THRESHOLD)
}

fn build_single_high_layer(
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

fn tune_screen_audio_opus_sdp(sdp: &str, screen_audio_mid: Option<&str>) -> String {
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

pub struct VoiceManager;

impl VoiceManager {
    pub fn set_ice_servers(servers: Vec<IceServerConfig>) {
        ICE_SERVERS.with(|cell| {
            *cell.borrow_mut() = servers;
        });
    }

    pub fn is_connected() -> bool {
        let cell = get_active_call_cell();
        cell.borrow().is_some()
    }

    pub fn active_channel_id() -> Option<ChannelId> {
        let cell = get_active_call_cell();
        cell.borrow().as_ref().map(|c| c.channel_id)
    }

    pub fn enqueue_signal(channel_id: ChannelId, signal: VoiceSignalData) {
        let tx = ensure_signal_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        if tx
            .unbounded_send(VoiceSignalCommand::Handle {
                channel_id,
                signal,
                reply: reply_tx,
            })
            .is_ok()
        {
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(Err(err)) = reply_rx.await {
                    web_sys::console::error_1(
                        &format!("[VoiceManager] Signal error: {err}").into(),
                    );
                }
            });
        }
    }

    pub async fn connect(
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
    ) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::Connect {
            channel_id,
            voice_ctx,
            user_profile,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Voice connect cancelled".to_string())?
    }

    pub async fn disconnect(voice_ctx: VoiceContext, user_id: Option<UserId>) {
        CONNECT_GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
        WS_GRACE_GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
        // Stop every Web MediaStreamTrack and native handle synchronously on click so the browser
        // immediately drops tab/screen capture indicators even if the actor queue is busy.
        ACTIVE_CALL.with(|cell| {
            if let Some(call) = cell.borrow().as_ref() {
                Self::stop_all_call_media_immediately(call, voice_ctx);
            }
        });
        voice_ctx.is_camera_on.set(false);
        voice_ctx.is_screen_sharing.set(false);
        voice_ctx.local_camera_stream.set(None);
        voice_ctx.local_screen_stream.set(None);
        voice_ctx.actual_camera_stats.set(None);
        voice_ctx.actual_screen_stats.set(None);

        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        if tx
            .unbounded_send(VoiceControlCommand::Disconnect {
                voice_ctx,
                user_id,
                reply: reply_tx,
            })
            .is_ok()
        {
            let _ = reply_rx.await;
        }
    }

    pub fn on_ws_disconnected(voice_ctx: VoiceContext, user_id: Option<UserId>) {
        let Some(active_cid) = Self::active_channel_id() else {
            return;
        };
        let grace_gen = WS_GRACE_GENERATION.with(|g| {
            let next = g.get().wrapping_add(1);
            g.set(next);
            next
        });
        voice_ctx
            .connection_status
            .set(VoiceConnectionStatus::Reconnecting);

        wasm_bindgen_futures::spawn_local(async move {
            gloo_timers::future::TimeoutFuture::new(WS_RECONNECT_GRACE_MS).await;
            let still_same_grace = WS_GRACE_GENERATION.with(Cell::get) == grace_gen;
            if still_same_grace
                && Self::active_channel_id() == Some(active_cid)
                && voice_ctx.connection_status.get_untracked()
                    == VoiceConnectionStatus::Reconnecting
            {
                web_sys::console::warn_1(
                    &"[VoiceManager] WS reconnect grace period expired; disconnecting voice call"
                        .into(),
                );
                Self::disconnect(voice_ctx, user_id).await;
            }
        });
    }

    pub fn on_ws_reconnected(voice_ctx: VoiceContext) {
        WS_GRACE_GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
        let active_info = ACTIVE_CALL.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|c| (c.channel_id, c.session_epoch))
        });
        let Some((channel_id, session_epoch)) = active_info else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(err) = WsService::resume_voice_channel(channel_id, session_epoch).await {
                web_sys::console::warn_1(
                    &format!("[VoiceManager] ResumeVoiceChannel failed: {err}").into(),
                );
            } else if Self::active_channel_id() == Some(channel_id) {
                voice_ctx
                    .connection_status
                    .set(VoiceConnectionStatus::Connected);
            }
        });
    }

    pub fn on_room_reassigned(
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
    ) {
        let tx = ensure_control_actor();
        let _ = tx.unbounded_send(VoiceControlCommand::RejoinAfterReassign {
            channel_id,
            voice_ctx,
            user_profile,
        });
    }

    pub fn remove_participant_audio(user_id: UserId) {
        ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let Some(call) = guard.as_ref() else {
                return;
            };
            call.remote_audio.borrow_mut().remove(&user_id);
            call.remote_video_tracks
                .borrow_mut()
                .retain(|&(uid, _), _| uid != user_id);
            call.remote_track_codecs
                .borrow_mut()
                .retain(|&(uid, _), _| uid != user_id);
        });
    }

    pub fn set_participant_volume(
        user_id: UserId,
        volume: f64,
        voice_ctx: VoiceContext,
        is_deafened: bool,
    ) {
        let clamped = volume.clamp(0.0, 2.0);
        USER_VOLUMES.with(|m| {
            m.borrow_mut().insert(user_id, clamped);
        });
        voice_ctx.user_volumes.update(|map| {
            map.insert(user_id, clamped);
        });

        ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let Some(call) = guard.as_ref() else {
                return;
            };
            if call.using_native_transport {
                let vol_f32 = clamped as f32;
                wasm_bindgen_futures::spawn_local(async move {
                    native_bridge::native_set_participant_volume(user_id, vol_f32).await;
                });
            }
            if let Some(binding) = call.remote_audio.borrow().get(&user_id) {
                let eff = if is_deafened { 0.0 } else { clamped.min(1.0) };
                binding.element.set_volume(eff);
            }
        });
    }

    pub async fn toggle_camera(voice_ctx: VoiceContext) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::ToggleCamera {
            voice_ctx,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Camera toggle cancelled".to_string())?
    }

    pub async fn toggle_screen_share(voice_ctx: VoiceContext) -> Result<(), String> {
        if voice_ctx.is_screen_sharing.get_untracked() {
            Self::stop_screen_share(voice_ctx).await
        } else {
            Self::start_screen_share_with_target(voice_ctx, None).await
        }
    }

    pub async fn start_screen_share_with_target(
        voice_ctx: VoiceContext,
        native_target_id: Option<String>,
    ) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::StartScreenShare {
            voice_ctx,
            native_target_id,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Screen share start cancelled".to_string())?
    }

    pub async fn stop_screen_share(voice_ctx: VoiceContext) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::StopScreenShare {
            voice_ctx,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Screen share stop cancelled".to_string())?
    }

    pub async fn set_screen_audio_enabled(
        voice_ctx: VoiceContext,
        enabled: bool,
    ) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::SetScreenAudio {
            voice_ctx,
            enabled,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Screen audio update cancelled".to_string())?
    }

    #[allow(dead_code)]
    pub async fn update_active_video_codec(codec: VideoCodecPreference) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::UpdateCodec {
            codec,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Codec update cancelled".to_string())?
    }

    pub async fn refresh_cameras(voice_ctx: VoiceContext) {
        let mut fetched = native_bridge::list_available_cameras().await;
        if fetched.is_empty() {
            return;
        }
        let existing = voice_ctx.available_cameras.get_clone_untracked();
        for cam in &mut fetched {
            if let Some(prev) = existing.iter().find(|p| p.id == cam.id) {
                if cam.max_width.is_none() {
                    cam.max_width = prev.max_width;
                }
                if cam.max_height.is_none() {
                    cam.max_height = prev.max_height;
                }
                if cam.max_fps.is_none() {
                    cam.max_fps = prev.max_fps;
                }
                if cam.facing == CameraFacing::Unknown && prev.facing != CameraFacing::Unknown {
                    cam.facing = prev.facing;
                }
            }
        }
        if let Some((w, h, fps)) = voice_ctx.active_camera_capabilities.get_untracked()
            && let Some(sel_id) = voice_ctx.selected_camera_id.get_clone_untracked()
            && let Some(cam) = fetched.iter_mut().find(|c| c.id == sel_id)
        {
            if w > 0 && h > 0 {
                cam.max_width = Some(w);
                cam.max_height = Some(h);
            }
            if fps > 0 {
                cam.max_fps = Some(fps);
            }
        }

        let current_sel = voice_ctx.selected_camera_id.get_clone_untracked();
        let next_sel = current_sel
            .filter(|id| fetched.iter().any(|c| &c.id == id))
            .or_else(|| fetched.first().map(|c| c.id.clone()));

        if let Some(ref sel_id) = next_sel {
            if voice_ctx.selected_camera_id.get_clone_untracked().as_ref() != Some(sel_id) {
                voice_ctx.selected_camera_id.set(Some(sel_id.clone()));
                save_selected_camera_id(sel_id);
            }
            if let Some(cam) = fetched.iter().find(|c| &c.id == sel_id)
                && cam.max_width.is_some()
                && cam.max_height.is_some()
            {
                let cur_q = voice_ctx.camera_quality.get_untracked();
                let clamped = cam.clamp_quality(cur_q);
                if clamped != cur_q {
                    voice_ctx.camera_quality.set(clamped);
                    save_quality_preference(VoiceVideoTrackKind::Camera, clamped);
                }
            }
        }
        voice_ctx.available_cameras.set(fetched);
    }

    pub async fn switch_camera(voice_ctx: VoiceContext, camera_id: String) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::SwitchCamera {
            voice_ctx,
            camera_id,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Camera switch cancelled".to_string())?
    }

    pub async fn cycle_camera(voice_ctx: VoiceContext) -> Result<(), String> {
        if voice_ctx.available_cameras.with_untracked(Vec::is_empty) {
            Self::refresh_cameras(voice_ctx).await;
        }
        let cams = voice_ctx.available_cameras.get_clone_untracked();
        if cams.len() < 2 {
            return Ok(());
        }
        let cur_id = voice_ctx.selected_camera_id.get_clone_untracked();
        let next_idx = cur_id
            .and_then(|id| cams.iter().position(|c| c.id == id))
            .map_or(0, |idx| (idx + 1) % cams.len());
        let next_id = cams[next_idx].id.clone();
        Self::switch_camera(voice_ctx, next_id).await
    }

    pub async fn set_stream_quality(
        voice_ctx: VoiceContext,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    ) -> Result<Option<(u32, u32, u16)>, String> {
        let effective_quality = match track_kind {
            VoiceVideoTrackKind::Screen => {
                voice_ctx.screen_quality.set(quality);
                save_quality_preference(track_kind, quality);
                quality
            }
            VoiceVideoTrackKind::Camera => {
                let clamped = clamp_camera_quality_for_context(voice_ctx, quality);
                voice_ctx.camera_quality.set(clamped);
                save_quality_preference(track_kind, clamped);
                clamped
            }
        };

        if !Self::is_connected() {
            return Ok(None);
        }

        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::SetStreamQuality {
            voice_ctx,
            track_kind,
            quality: effective_quality,
            reply: reply_tx,
        })
        .map_err(|_| "Voice actor unavailable".to_string())?;
        reply_rx
            .await
            .map_err(|_| "Stream quality update cancelled".to_string())?
    }

    async fn connect_inner(
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
    ) -> Result<(), String> {
        let connect_gen = CONNECT_GENERATION.with(|c| {
            let next = c.get().wrapping_add(1);
            c.set(next);
            next
        });
        let session_epoch = SESSION_EPOCH.with(|e| {
            let next = e.get().wrapping_add(1);
            e.set(next);
            next
        });

        if let Some(current_cid) = Self::active_channel_id() {
            if current_cid == channel_id {
                return Ok(());
            }
            Self::disconnect_call_preserve_ui(
                voice_ctx,
                user_profile.user_id.get_untracked(),
                true,
            )
            .await;
            if CONNECT_GENERATION.with(Cell::get) != connect_gen {
                return Ok(());
            }
        }

        voice_ctx
            .connection_status
            .set(VoiceConnectionStatus::Connecting);
        voice_ctx.current_channel_id.set(Some(channel_id));

        let capability = native_bridge::get_media_capability().await;
        let using_native_transport = capability == MediaBackendCapability::NativeFull;

        let window = match web_sys::window() {
            Some(w) => w,
            None => {
                voice_ctx
                    .connection_status
                    .set(VoiceConnectionStatus::Disconnected);
                voice_ctx.current_channel_id.set(None);
                return Err("Window not found".to_string());
            }
        };
        let nav = window.navigator();
        let media_devices = match nav.media_devices() {
            Ok(md) => md,
            Err(e) => {
                voice_ctx
                    .connection_status
                    .set(VoiceConnectionStatus::Disconnected);
                voice_ctx.current_channel_id.set(None);
                return Err(format!("{e:?}"));
            }
        };

        let constraints = web_sys::MediaStreamConstraints::new();
        constraints.set_audio(&build_audio_track_constraints(true));
        constraints.set_video(&false.into());

        let stream_promise = match media_devices.get_user_media_with_constraints(&constraints) {
            Ok(p) => p,
            Err(e) => {
                voice_ctx
                    .connection_status
                    .set(VoiceConnectionStatus::Disconnected);
                voice_ctx.current_channel_id.set(None);
                return Err(format!("Microphone access error: {e:?}"));
            }
        };

        let stream_js = match wasm_bindgen_futures::JsFuture::from(stream_promise).await {
            Ok(s) => s,
            Err(e) => {
                if CONNECT_GENERATION.with(Cell::get) == connect_gen {
                    voice_ctx
                        .connection_status
                        .set(VoiceConnectionStatus::Disconnected);
                    voice_ctx.current_channel_id.set(None);
                }
                return Err(format!("Failed to acquire microphone: {e:?}"));
            }
        };

        let mic_stream: MediaStream = stream_js.unchecked_into();
        if CONNECT_GENERATION.with(Cell::get) != connect_gen {
            Self::stop_media_stream_tracks(&mic_stream);
            return Ok(());
        }

        let audio_tracks = mic_stream.get_audio_tracks();
        if audio_tracks.length() == 0 {
            Self::stop_media_stream_tracks(&mic_stream);
            voice_ctx
                .connection_status
                .set(VoiceConnectionStatus::Disconnected);
            voice_ctx.current_channel_id.set(None);
            return Err("No audio tracks in media stream".to_string());
        }
        let mic_track: MediaStreamTrack = audio_tracks.get(0).unchecked_into();

        if user_profile.is_muted.get_untracked() || user_profile.is_deafened.get_untracked() {
            mic_track.set_enabled(false);
        }

        let pub_config = match create_rtc_configuration() {
            Ok(cfg) => cfg,
            Err(e) => {
                Self::stop_media_stream_tracks(&mic_stream);
                voice_ctx
                    .connection_status
                    .set(VoiceConnectionStatus::Disconnected);
                voice_ctx.current_channel_id.set(None);
                return Err(format!("{e:?}"));
            }
        };
        let publisher_pc = match RtcPeerConnection::new_with_configuration(&pub_config) {
            Ok(pc) => pc,
            Err(e) => {
                Self::stop_media_stream_tracks(&mic_stream);
                voice_ctx
                    .connection_status
                    .set(VoiceConnectionStatus::Disconnected);
                voice_ctx.current_channel_id.set(None);
                return Err(format!("{e:?}"));
            }
        };

        if let Err(e) = WsService::join_voice_channel(channel_id).await {
            Self::stop_media_stream_tracks(&mic_stream);
            publisher_pc.close();
            if CONNECT_GENERATION.with(Cell::get) == connect_gen {
                voice_ctx
                    .connection_status
                    .set(VoiceConnectionStatus::Disconnected);
                voice_ctx.current_channel_id.set(None);
            }
            return Err(format!("Failed to join voice channel via WS: {e}"));
        }

        if CONNECT_GENERATION.with(Cell::get) != connect_gen {
            Self::stop_media_stream_tracks(&mic_stream);
            publisher_pc.close();
            let _ = WsService::left_voice_channel(channel_id).await;
            return Ok(());
        }

        let mic_sender = publisher_pc.add_track_0(&mic_track, &mic_stream);
        apply_sender_max_bitrate(&mic_sender, MIC_OPUS_MAX_BITRATE_BPS).await;

        let cid = channel_id;
        let on_publisher_ice = Closure::<dyn Fn(RtcPeerConnectionIceEvent)>::new(
            move |evt: RtcPeerConnectionIceEvent| {
                if let Some(candidate) = evt.candidate() {
                    let cand_str = candidate.candidate();
                    if cand_str.is_empty() {
                        return;
                    }
                    let sdp_mid = candidate.sdp_mid();
                    let sdp_m_line_index = candidate.sdp_m_line_index();
                    wasm_bindgen_futures::spawn_local(async move {
                        let _ = WsService::send_voice_signal(
                            cid,
                            VoiceSignalData::IceCandidate {
                                session: VoiceSessionType::Publisher,
                                candidate: cand_str,
                                sdp_mid,
                                sdp_mline_index: sdp_m_line_index,
                            },
                        )
                        .await;
                    });
                }
            },
        );
        publisher_pc.set_onicecandidate(Some(on_publisher_ice.as_ref().unchecked_ref()));

        let pub_pc_state = publisher_pc.clone();
        let on_publisher_state = Closure::<dyn Fn()>::new(move || {
            if pub_pc_state.connection_state() == RtcPeerConnectionState::Failed {
                web_sys::console::warn_1(
                    &"[VoiceManager] Publisher PeerConnection failed; scheduling ICE restart"
                        .into(),
                );
                let tx = ensure_control_actor();
                let _ = tx.unbounded_send(VoiceControlCommand::IceRestart { channel_id: cid });
            }
        });
        publisher_pc.set_onconnectionstatechange(Some(on_publisher_state.as_ref().unchecked_ref()));

        let sub_config = create_rtc_configuration().map_err(|e| format!("{e:?}"))?;
        let subscriber_pc =
            RtcPeerConnection::new_with_configuration(&sub_config).map_err(|e| format!("{e:?}"))?;

        let sub_pc_state = subscriber_pc.clone();
        let on_subscriber_state = Closure::<dyn Fn()>::new(move || {
            if sub_pc_state.connection_state() == RtcPeerConnectionState::Failed {
                web_sys::console::warn_1(
                    &"[VoiceManager] Subscriber PeerConnection failed; scheduling ICE restart"
                        .into(),
                );
                let tx = ensure_control_actor();
                let _ = tx.unbounded_send(VoiceControlCommand::IceRestart { channel_id: cid });
            }
        });
        subscriber_pc
            .set_onconnectionstatechange(Some(on_subscriber_state.as_ref().unchecked_ref()));

        let audio_ctx = AudioContext::new().ok();
        if let Some(ref ctx) = audio_ctx {
            let _ = ctx.resume();
        }
        let audio_ctx_for_track = audio_ctx.clone();

        let remote_audio: Rc<RefCell<HashMap<UserId, RemoteAudioBinding>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let unidentified_audio: Rc<RefCell<HashMap<String, RemoteAudioBinding>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let subscribed_tracks: Rc<RefCell<Vec<SubscribedTrackMeta>>> =
            Rc::new(RefCell::new(Vec::new()));

        let remote_audio_for_track = Rc::clone(&remote_audio);
        let unidentified_audio_for_track = Rc::clone(&unidentified_audio);
        let subscribed_tracks_for_track = Rc::clone(&subscribed_tracks);
        let is_deafened_signal = user_profile.is_deafened;
        let my_user_id_signal = user_profile.user_id;
        let remote_video_streams_signal = voice_ctx.remote_video_streams;
        let remote_screen_streams_signal = voice_ctx.remote_screen_streams;
        let remote_screen_audio_streams_signal = voice_ctx.remote_screen_audio_streams;
        let participants_signal = voice_ctx.participants;
        let subscriber_pc_for_track = subscriber_pc.clone();
        let remote_video_tracks: Rc<
            RefCell<HashMap<(UserId, VoiceVideoTrackKind), MediaStreamTrack>>,
        > = Rc::new(RefCell::new(HashMap::new()));
        let remote_track_codecs: Rc<
            RefCell<HashMap<(UserId, VoiceVideoTrackKind), VideoCodecPreference>>,
        > = Rc::new(RefCell::new(HashMap::new()));
        let remote_video_tracks_for_cb = Rc::clone(&remote_video_tracks);
        let remote_track_codecs_for_cb = Rc::clone(&remote_track_codecs);

        let on_subscriber_track =
            Closure::<dyn Fn(RtcTrackEvent)>::new(move |evt: RtcTrackEvent| {
                let track = evt.track();
                let track_kind = track.kind();
                let track_id = track.id();
                let incoming_streams = evt.streams();
                let stream_id = if incoming_streams.length() > 0 {
                    incoming_streams.get(0).unchecked_into::<MediaStream>().id()
                } else {
                    String::new()
                };
                let transceiver_mid = evt.transceiver().mid();

                let matched_meta = subscribed_tracks_for_track
                    .borrow()
                    .iter()
                    .find(|m| {
                        (transceiver_mid.is_some() && m.mid == transceiver_mid)
                            || (!m.track_id.is_empty() && m.track_id == track_id)
                            || (!m.stream_id.is_empty() && m.stream_id == stream_id)
                    })
                    .cloned();

                if track_kind == "audio" {
                    let is_screen_audio = match matched_meta.as_ref().map(|m| m.source) {
                        Some(VoiceTrackSource::ScreenAudio) => true,
                        Some(VoiceTrackSource::Microphone) => false,
                        _ => {
                            stream_id.starts_with("screen-audio-stream-")
                                || track_id.starts_with("screen-audio-")
                        }
                    };
                    let producer_uid = matched_meta
                        .as_ref()
                        .map(|m| UserId::from(m.producer_id))
                        .or_else(|| {
                            parse_prefixed_user_id(
                                &stream_id,
                                &["screen-audio-stream-", "voice-stream-", "audio-stream-"],
                            )
                        })
                        .or_else(|| {
                            parse_prefixed_user_id(&track_id, &["screen-audio-", "audio-", "mic-"])
                        });

                    let stream = match MediaStream::new() {
                        Ok(s) => {
                            s.add_track(&track);
                            s
                        }
                        Err(_) => {
                            if incoming_streams.length() > 0 {
                                incoming_streams.get(0).unchecked_into::<MediaStream>()
                            } else {
                                return;
                            }
                        }
                    };

                    if is_screen_audio {
                        if let Some(user_id) = producer_uid {
                            remote_screen_audio_streams_signal.update(|map| {
                                map.insert(user_id, stream);
                            });
                        }
                        return;
                    }

                    let mut source_node_opt = None;
                    let mut gain_node_opt = None;
                    if let Some(ctx) = audio_ctx_for_track.as_ref() {
                        let _ = ctx.resume();
                        if let (Ok(source_node), Ok(gain_node)) =
                            (ctx.create_media_stream_source(&stream), ctx.create_gain())
                        {
                            gain_node.gain().set_value(0.0);
                            let _ = source_node.connect_with_audio_node(&gain_node);
                            let _ = gain_node.connect_with_audio_node(&ctx.destination());
                            source_node_opt = Some(source_node);
                            gain_node_opt = Some(gain_node);
                        }
                    }

                    if let Ok(audio_el) = HtmlAudioElement::new() {
                        audio_el.set_autoplay(true);
                        let _ = audio_el.set_attribute("playsinline", "true");
                        audio_el.set_src_object(Some(&stream));
                        let user_vol = producer_uid
                            .and_then(|uid| USER_VOLUMES.with(|m| m.borrow().get(&uid).copied()))
                            .unwrap_or(1.0)
                            .clamp(0.0, 1.0);
                        audio_el.set_volume(if is_deafened_signal.get_untracked() {
                            0.0
                        } else {
                            user_vol
                        });

                        let _ = audio_el.set_attribute(
                            "style",
                            "display:none;position:fixed;pointer-events:none;",
                        );
                        if let Some(window) = web_sys::window()
                            && let Some(doc) = window.document()
                            && let Some(body) = doc.body()
                        {
                            let _ = body.append_child(&audio_el);
                        }
                        if let Ok(play_promise) = audio_el.play() {
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = wasm_bindgen_futures::JsFuture::from(play_promise).await;
                            });
                        }

                        let track_id_for_end = track_id.clone();
                        let remote_audio_for_end = Rc::clone(&remote_audio_for_track);
                        let unidentified_for_end = Rc::clone(&unidentified_audio_for_track);
                        let on_ended = Closure::<dyn Fn()>::new(move || {
                            let track_id_owned = track_id_for_end.clone();
                            let remote_audio = Rc::clone(&remote_audio_for_end);
                            let unidentified = Rc::clone(&unidentified_for_end);
                            // Defer removal past the current JS callback so dropping `_on_ended`
                            // inside `RemoteAudioBinding::drop` never panics wasm_bindgen.
                            wasm_bindgen_futures::spawn_local(async move {
                                if let Some(uid) = producer_uid {
                                    let mut map = remote_audio.borrow_mut();
                                    if map.get(&uid).is_some_and(|b| b.track_id == track_id_owned) {
                                        map.remove(&uid);
                                    }
                                } else {
                                    unidentified.borrow_mut().remove(&track_id_owned);
                                }
                            });
                        });
                        track.set_onended(Some(on_ended.as_ref().unchecked_ref()));

                        let binding = RemoteAudioBinding {
                            element: audio_el,
                            track: track.clone(),
                            source_node: source_node_opt,
                            gain_node: gain_node_opt,
                            track_id: track_id.clone(),
                            _on_ended: Some(on_ended),
                        };

                        if let Some(uid) = producer_uid {
                            remote_audio_for_track.borrow_mut().insert(uid, binding);
                        } else {
                            unidentified_audio_for_track
                                .borrow_mut()
                                .insert(track_id, binding);
                        }
                    }
                } else if track_kind == "video" {
                    let stream = match MediaStream::new() {
                        Ok(s) => {
                            s.add_track(&track);
                            s
                        }
                        Err(_) => {
                            if incoming_streams.length() > 0 {
                                incoming_streams.get(0).unchecked_into::<MediaStream>()
                            } else {
                                return;
                            }
                        }
                    };

                    let mut matched_cam_user = None;
                    let mut matched_screen_user = None;

                    if let Some(ref meta) = matched_meta {
                        let uid = UserId::from(meta.producer_id);
                        match meta.source {
                            VoiceTrackSource::Camera => matched_cam_user = Some(uid),
                            VoiceTrackSource::ScreenVideo => matched_screen_user = Some(uid),
                            _ => {}
                        }
                    }

                    let participants_list = participants_signal.with_untracked(|list| list.clone());
                    let my_uid = my_user_id_signal.get_untracked();

                    if matched_cam_user.is_none() && matched_screen_user.is_none() {
                        if let Some(uid) =
                            parse_prefixed_user_id(&stream_id, &["screen-stream-", "screen-"])
                        {
                            matched_screen_user = Some(uid);
                        } else if let Some(uid) =
                            parse_prefixed_user_id(&stream_id, &["camera-stream-", "camera-"])
                        {
                            matched_cam_user = Some(uid);
                        }
                    }

                    if matched_cam_user.is_none() && matched_screen_user.is_none() {
                        if let Some(uid) =
                            parse_prefixed_user_id(&track_id, &["screen-stream-", "screen-"])
                        {
                            let only_cam_active = participants_list.iter().any(|p| {
                                p.user_id == uid && p.is_camera_on && !p.is_screen_sharing
                            });
                            if only_cam_active {
                                matched_cam_user = Some(uid);
                            } else {
                                matched_screen_user = Some(uid);
                            }
                        } else if let Some(uid) =
                            parse_prefixed_user_id(&track_id, &["camera-stream-", "camera-"])
                        {
                            let only_screen_active = participants_list.iter().any(|p| {
                                p.user_id == uid && !p.is_camera_on && p.is_screen_sharing
                            });
                            if only_screen_active {
                                matched_screen_user = Some(uid);
                            } else {
                                matched_cam_user = Some(uid);
                            }
                        }
                    }

                    if matched_cam_user.is_none() && matched_screen_user.is_none() {
                        for p in &participants_list {
                            if Some(p.user_id) == my_uid {
                                continue;
                            }
                            let uid_str = p.user_id.to_string();
                            if stream_id.contains(&uid_str) || track_id.contains(&uid_str) {
                                if !p.is_camera_on && p.is_screen_sharing {
                                    matched_screen_user = Some(p.user_id);
                                } else if p.is_camera_on && !p.is_screen_sharing {
                                    matched_cam_user = Some(p.user_id);
                                } else if stream_id.contains("screen")
                                    || track_id.contains("screen")
                                {
                                    matched_screen_user = Some(p.user_id);
                                } else {
                                    matched_cam_user = Some(p.user_id);
                                }
                                break;
                            }
                        }
                    }

                    if let Some(user_id) = matched_cam_user {
                        remote_video_tracks_for_cb
                            .borrow_mut()
                            .insert((user_id, VoiceVideoTrackKind::Camera), track.clone());
                        if let Some(&pref) = remote_track_codecs_for_cb
                            .borrow()
                            .get(&(user_id, VoiceVideoTrackKind::Camera))
                        {
                            Self::apply_codec_to_subscriber_track(
                                &subscriber_pc_for_track,
                                Some(&track),
                                user_id,
                                VoiceVideoTrackKind::Camera,
                                pref,
                            );
                        }
                        remote_video_streams_signal.update(|map| {
                            map.insert(user_id, stream);
                        });
                    } else if let Some(user_id) = matched_screen_user {
                        remote_video_tracks_for_cb
                            .borrow_mut()
                            .insert((user_id, VoiceVideoTrackKind::Screen), track.clone());
                        if let Some(&pref) = remote_track_codecs_for_cb
                            .borrow()
                            .get(&(user_id, VoiceVideoTrackKind::Screen))
                        {
                            Self::apply_codec_to_subscriber_track(
                                &subscriber_pc_for_track,
                                Some(&track),
                                user_id,
                                VoiceVideoTrackKind::Screen,
                                pref,
                            );
                        }
                        remote_screen_streams_signal.update(|map| {
                            map.insert(user_id, stream);
                        });
                    } else {
                        PENDING_REMOTE_VIDEO_TRACKS.with(|cell| {
                            cell.borrow_mut().push((stream, track, stream_id, track_id));
                        });
                    }
                }
            });
        subscriber_pc.set_ontrack(Some(on_subscriber_track.as_ref().unchecked_ref()));

        let on_subscriber_ice = Closure::<dyn Fn(RtcPeerConnectionIceEvent)>::new(
            move |evt: RtcPeerConnectionIceEvent| {
                if let Some(candidate) = evt.candidate() {
                    let cand_str = candidate.candidate();
                    if cand_str.is_empty() {
                        return;
                    }
                    let sdp_mid = candidate.sdp_mid();
                    let sdp_m_line_index = candidate.sdp_m_line_index();
                    wasm_bindgen_futures::spawn_local(async move {
                        let _ = WsService::send_voice_signal(
                            cid,
                            VoiceSignalData::IceCandidate {
                                session: VoiceSessionType::Subscriber,
                                candidate: cand_str,
                                sdp_mid,
                                sdp_mline_index: sdp_m_line_index,
                            },
                        )
                        .await;
                    });
                }
            },
        );
        subscriber_pc.set_onicecandidate(Some(on_subscriber_ice.as_ref().unchecked_ref()));

        let vad = VadController::start(
            &mic_stream,
            channel_id,
            voice_ctx.is_speaking,
            user_profile.is_muted,
            audio_ctx.as_ref(),
        )
        .ok();

        let call = ActiveCall {
            channel_id,
            session_epoch,
            using_native_transport,
            publisher_pc: publisher_pc.clone(),
            publisher_negotiation: Rc::default(),
            publisher_answer: Rc::default(),
            subscriber_pc: subscriber_pc.clone(),
            pending_pub_candidates: Rc::new(RefCell::new(Vec::new())),
            pending_sub_candidates: Rc::new(RefCell::new(Vec::new())),
            subscribed_tracks,
            _mic_stream: mic_stream,
            mic_track,
            mic_sender,
            vad,
            remote_audio,
            unidentified_audio,
            audio_ctx,
            _on_publisher_ice: on_publisher_ice,
            _on_subscriber_ice: on_subscriber_ice,
            _on_subscriber_track: on_subscriber_track,
            _on_publisher_state: on_publisher_state,
            _on_subscriber_state: on_subscriber_state,
            camera_stream: Rc::new(RefCell::new(None)),
            native_camera_handle: Rc::new(RefCell::new(None)),
            camera_sender: Rc::new(RefCell::new(None)),
            screen_stream: Rc::new(RefCell::new(None)),
            native_screen_handle: Rc::new(RefCell::new(None)),
            screen_sender: Rc::new(RefCell::new(None)),
            screen_audio_sender: Rc::new(RefCell::new(None)),
            active_camera_quality: Rc::new(RefCell::new(voice_ctx.camera_quality.get_untracked())),
            active_screen_quality: Rc::new(RefCell::new(voice_ctx.screen_quality.get_untracked())),
            active_video_codec: Rc::new(RefCell::new(
                voice_ctx.video_codec_preference.get_untracked(),
            )),
            remote_video_tracks,
            remote_track_codecs,
            _on_screen_ended: Rc::new(RefCell::new(None)),
        };

        let cell = get_active_call_cell();
        *cell.borrow_mut() = Some(call);

        if using_native_transport {
            let ice = ICE_SERVERS.with(|c| c.borrow().clone());
            let _ = native_bridge::native_connect(
                channel_id,
                ice,
                user_profile.is_muted.get_untracked(),
                user_profile.is_deafened.get_untracked(),
            )
            .await;
        }

        if let Err(err) = Self::renegotiate_publisher(channel_id, &publisher_pc).await {
            if Self::is_current_publisher(&publisher_pc) {
                Self::disconnect_inner(voice_ctx, user_profile.user_id.get_untracked()).await;
            }
            return Err(err);
        }

        if Self::is_current_publisher(&publisher_pc) {
            if native_bridge::has_android_native_media() {
                native_bridge::android_voice_service_start(false);
            }
            wasm_bindgen_futures::spawn_local(async move {
                Self::refresh_cameras(voice_ctx).await;
            });
            voice_ctx
                .connection_status
                .set(VoiceConnectionStatus::Connected);
        }

        Ok(())
    }

    async fn disconnect_inner(voice_ctx: VoiceContext, user_id: Option<UserId>) {
        Self::disconnect_call_preserve_ui(voice_ctx, user_id, true).await;
    }

    async fn disconnect_call_preserve_ui(
        voice_ctx: VoiceContext,
        user_id: Option<UserId>,
        reset_channel_selection: bool,
    ) {
        if reset_channel_selection && let Some(uid) = user_id {
            voice_ctx.channel_participants.update(|map| {
                for list in map.values_mut() {
                    list.retain(|p| p.user_id != uid);
                }
            });
        }

        let call_opt = {
            let cell = get_active_call_cell();
            cell.borrow_mut().take()
        };

        if let Some(call) = call_opt {
            call.publisher_answer.borrow_mut().take();
            if let Some(vad) = call.vad.as_ref() {
                // Keep borrowing immutably for immediate track cleanup first.
                let _ = vad;
            }
            Self::stop_all_call_media_immediately(&call, voice_ctx);

            if let Some(vad) = call.vad {
                vad.stop();
            }

            let native_cam = call.native_camera_handle.borrow_mut().take();
            if let Some(handle) = native_cam {
                handle.stop();
                if native_bridge::has_android_native_media() {
                    let _ = native_bridge::android_stop_camera().await;
                }
            }

            let native_handle = call.native_screen_handle.borrow_mut().take();
            if let Some(handle) = native_handle {
                handle.stop();
                if native_bridge::has_android_native_media() {
                    let _ = native_bridge::android_stop_screen_share().await;
                } else {
                    let _ = native_bridge::native_stop_screen_share().await;
                }
            }

            if native_bridge::has_android_native_media() {
                native_bridge::android_voice_service_stop();
            }

            if call.using_native_transport {
                native_bridge::native_disconnect().await;
            }

            let _ = WsService::left_voice_channel(call.channel_id).await;

            call.remote_audio.borrow_mut().clear();
            call.unidentified_audio.borrow_mut().clear();

            if let Some(ctx) = call.audio_ctx {
                let _ = ctx.close();
            }

            call.publisher_pc.set_onicecandidate(None);
            call.publisher_pc.set_onconnectionstatechange(None);
            call.subscriber_pc.set_onicecandidate(None);
            call.subscriber_pc.set_onconnectionstatechange(None);
            call.subscriber_pc.set_ontrack(None);

            call.publisher_pc.close();
            call.subscriber_pc.close();
        }

        PENDING_REMOTE_VIDEO_TRACKS.with(|q| q.borrow_mut().clear());

        if let Some(cam) = voice_ctx.local_camera_stream.get_clone_untracked() {
            Self::stop_media_stream_tracks(&cam);
        }
        if let Some(scr) = voice_ctx.local_screen_stream.get_clone_untracked() {
            Self::stop_media_stream_tracks(&scr);
        }
        if reset_channel_selection {
            voice_ctx
                .connection_status
                .set(VoiceConnectionStatus::Disconnected);
            voice_ctx.current_channel_id.set(None);
            voice_ctx.participants.set(Vec::new());
        }
        voice_ctx.is_speaking.set(false);
        voice_ctx.is_camera_on.set(false);
        voice_ctx.is_screen_sharing.set(false);
        voice_ctx.is_focus_mode.set(false);
        voice_ctx.pinned_user_id.set(None);
        voice_ctx.selected_screen_user_id.set(None);
        voice_ctx.local_camera_stream.set(None);
        voice_ctx.local_screen_stream.set(None);
        voice_ctx.remote_video_streams.set(HashMap::new());
        voice_ctx.remote_screen_streams.set(HashMap::new());
        voice_ctx.remote_screen_audio_streams.set(HashMap::new());
        voice_ctx.remote_track_codecs.set(HashMap::new());
        voice_ctx.is_capture_picker_open.set(false);
        voice_ctx.actual_screen_stats.set(None);
        voice_ctx.actual_camera_stats.set(None);
        voice_ctx.active_camera_capabilities.set(None);
        voice_ctx.is_switching_quality.set(false);
    }

    pub fn set_muted(is_muted: bool, voice_ctx: VoiceContext, user_profile: UserProfileContext) {
        MUTED_BY_DEAFEN.with(|flag| flag.set(false));
        user_profile.is_muted.set(is_muted);

        let cell = get_active_call_cell();
        let guard = cell.borrow();
        if let Some(call) = guard.as_ref() {
            call.mic_track.set_enabled(!is_muted);
            if call.using_native_transport {
                wasm_bindgen_futures::spawn_local(async move {
                    native_bridge::native_set_muted(is_muted).await;
                });
            }
            let cid = call.channel_id;
            let deafened = user_profile.is_deafened.get_untracked();
            wasm_bindgen_futures::spawn_local(async move {
                let _ = WsService::update_voice_state(cid, is_muted, deafened).await;
            });
        }

        if is_muted {
            voice_ctx.is_speaking.set(false);
        }
    }

    pub fn set_deafened(
        is_deafened: bool,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
    ) {
        user_profile.is_deafened.set(is_deafened);

        if is_deafened {
            let already_muted = user_profile.is_muted.get_untracked();
            if !already_muted {
                MUTED_BY_DEAFEN.with(|flag| flag.set(true));
                user_profile.is_muted.set(true);
            }
        } else {
            let should_unmute = MUTED_BY_DEAFEN.with(|flag| {
                let was_auto_muted = flag.get();
                flag.set(false);
                was_auto_muted
            });
            if should_unmute {
                user_profile.is_muted.set(false);
            }
        }

        let cell = get_active_call_cell();
        let guard = cell.borrow();
        if let Some(call) = guard.as_ref() {
            let muted = user_profile.is_muted.get_untracked();
            call.mic_track.set_enabled(!muted);
            if call.using_native_transport {
                wasm_bindgen_futures::spawn_local(async move {
                    native_bridge::native_set_deafened(is_deafened).await;
                });
            }

            for (&uid, binding) in call.remote_audio.borrow().iter() {
                let user_vol = USER_VOLUMES
                    .with(|m| m.borrow().get(&uid).copied())
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0);
                binding
                    .element
                    .set_volume(if is_deafened { 0.0 } else { user_vol });
            }
            for binding in call.unidentified_audio.borrow().values() {
                binding
                    .element
                    .set_volume(if is_deafened { 0.0 } else { 1.0 });
            }

            if let Some(ref ctx) = call.audio_ctx {
                if is_deafened {
                    let _ = ctx.suspend();
                } else {
                    let _ = ctx.resume();
                }
            }

            let cid = call.channel_id;
            wasm_bindgen_futures::spawn_local(async move {
                let _ = WsService::update_voice_state(cid, muted, is_deafened).await;
            });
        }

        if is_deafened {
            voice_ctx.is_speaking.set(false);
        }
    }

    async fn handle_signal_inner(
        channel_id: ChannelId,
        signal: VoiceSignalData,
    ) -> Result<(), String> {
        let (
            publisher_pc,
            subscriber_pc,
            pending_pub_ice,
            pending_sub_ice,
            publisher_answer,
            subscribed_tracks_cell,
        ) = {
            let cell = get_active_call_cell();
            let guard = cell.borrow();
            let Some(call) = guard.as_ref().filter(|call| call.channel_id == channel_id) else {
                return Ok(());
            };
            (
                call.publisher_pc.clone(),
                call.subscriber_pc.clone(),
                Rc::clone(&call.pending_pub_candidates),
                Rc::clone(&call.pending_sub_candidates),
                Rc::clone(&call.publisher_answer),
                Rc::clone(&call.subscribed_tracks),
            )
        };

        match signal {
            VoiceSignalData::Answer { session, sdp } => {
                let desc = RtcSessionDescriptionInit::new(RtcSdpType::Answer);
                desc.set_sdp(&sdp);
                let (target_pc, pending_ice) = match session {
                    VoiceSessionType::Publisher => (publisher_pc, pending_pub_ice),
                    VoiceSessionType::Subscriber => (subscriber_pc, pending_sub_ice),
                };
                let promise = target_pc.set_remote_description(&desc);
                let result = wasm_bindgen_futures::JsFuture::from(promise)
                    .await
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"));
                if session == VoiceSessionType::Publisher
                    && let Some(reply) = publisher_answer.borrow_mut().take()
                {
                    let _ = reply.send(result.clone());
                }
                result?;

                let pending = pending_ice.borrow_mut().drain(..).collect::<Vec<_>>();
                for cand_init in pending {
                    let _ = wasm_bindgen_futures::JsFuture::from(
                        target_pc
                            .add_ice_candidate_with_opt_rtc_ice_candidate_init(Some(&cand_init)),
                    )
                    .await;
                }
            }
            VoiceSignalData::Offer {
                session,
                sdp,
                subscribed_tracks,
                ..
            } => {
                if session == VoiceSessionType::Subscriber {
                    if !subscribed_tracks.is_empty() {
                        *subscribed_tracks_cell.borrow_mut() = subscribed_tracks;
                    }
                    let offer_desc = RtcSessionDescriptionInit::new(RtcSdpType::Offer);
                    offer_desc.set_sdp(&sdp);
                    let promise = subscriber_pc.set_remote_description(&offer_desc);
                    wasm_bindgen_futures::JsFuture::from(promise)
                        .await
                        .map_err(|e| format!("{e:?}"))?;

                    let pending = pending_sub_ice.borrow_mut().drain(..).collect::<Vec<_>>();
                    for cand_init in pending {
                        let _ = wasm_bindgen_futures::JsFuture::from(
                            subscriber_pc.add_ice_candidate_with_opt_rtc_ice_candidate_init(Some(
                                &cand_init,
                            )),
                        )
                        .await;
                    }

                    Self::reapply_subscriber_track_codecs(&subscriber_pc);

                    let answer_promise = subscriber_pc.create_answer();
                    let answer_val = wasm_bindgen_futures::JsFuture::from(answer_promise)
                        .await
                        .map_err(|e| format!("{e:?}"))?;
                    let answer_desc: RtcSessionDescriptionInit =
                        answer_val.clone().unchecked_into();
                    let answer_sdp = get_sdp_from_js(&answer_val);

                    let set_local = subscriber_pc.set_local_description(&answer_desc);
                    wasm_bindgen_futures::JsFuture::from(set_local)
                        .await
                        .map_err(|e| format!("{e:?}"))?;

                    WsService::send_voice_signal(
                        channel_id,
                        VoiceSignalData::Answer {
                            session: VoiceSessionType::Subscriber,
                            sdp: answer_sdp,
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                }
            }
            VoiceSignalData::IceCandidate {
                session,
                candidate,
                sdp_mid,
                sdp_mline_index,
            } => {
                let cand_init = RtcIceCandidateInit::new(&candidate);
                if let Some(ref mid) = sdp_mid {
                    cand_init.set_sdp_mid(Some(mid));
                }
                if let Some(idx) = sdp_mline_index {
                    cand_init.set_sdp_m_line_index(Some(idx));
                }

                let (target_pc, pending_ice) = match session {
                    VoiceSessionType::Publisher => (publisher_pc, pending_pub_ice),
                    VoiceSessionType::Subscriber => (subscriber_pc, pending_sub_ice),
                };

                if target_pc.remote_description().is_some() {
                    let promise = target_pc
                        .add_ice_candidate_with_opt_rtc_ice_candidate_init(Some(&cand_init));
                    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                } else {
                    pending_ice.borrow_mut().push(cand_init);
                }
            }
        }

        Ok(())
    }

    async fn perform_ice_restart(channel_id: ChannelId) {
        let now_ms = js_sys::Date::now();
        let last_ms = LAST_ICE_RESTART_MS.with(Cell::get);
        if now_ms - last_ms < 5_000.0 {
            return;
        }
        LAST_ICE_RESTART_MS.with(|c| c.set(now_ms));

        let publisher_pc = ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let call = guard.as_ref().filter(|c| c.channel_id == channel_id)?;
            Some(call.publisher_pc.clone())
        });
        let Some(publisher_pc) = publisher_pc else {
            return;
        };

        if let Ok(func_val) = js_sys::Reflect::get(&publisher_pc, &JsValue::from_str("restartIce"))
            && let Ok(func) = func_val.dyn_into::<js_sys::Function>()
        {
            let _ = func.call0(&publisher_pc);
        }
        if let Err(err) = Self::renegotiate_publisher(channel_id, &publisher_pc).await {
            web_sys::console::warn_1(&format!("[VoiceManager] ICE restart failed: {err}").into());
        }
    }

    pub fn supported_video_send_codecs() -> Vec<VideoCodecPreference> {
        let Some(capabilities) = web_sys::RtcRtpSender::get_capabilities("video") else {
            return vec![VideoCodecPreference::Vp8];
        };
        let codecs_arr = capabilities.get_codecs();
        let mut supported = Vec::new();
        for pref in [
            VideoCodecPreference::Vp8,
            VideoCodecPreference::H264,
            VideoCodecPreference::Vp9,
            VideoCodecPreference::Av1,
        ] {
            let target_mime = pref.mime_type();
            let has_codec = (0..codecs_arr.length()).any(|i| {
                let codec: web_sys::RtcRtpCodecCapability = codecs_arr.get(i).unchecked_into();
                codec.get_mime_type().eq_ignore_ascii_case(target_mime)
            });
            if has_codec {
                supported.push(pref);
            }
        }
        if supported.is_empty() {
            supported.push(VideoCodecPreference::Vp8);
        }
        supported
    }

    /// Picks the best available codec for the chosen resolution and frame rate automatically.
    #[must_use]
    pub fn choose_optimal_video_codec(
        quality: VideoStreamQuality,
        supported: &[VideoCodecPreference],
    ) -> VideoCodecPreference {
        let priority: [VideoCodecPreference; 4] = match (quality.resolution, quality.fps) {
            (VideoResolutionPreset::P1440 | VideoResolutionPreset::Source, _)
            | (VideoResolutionPreset::P1080, VideoFpsPreset::Fps60) => [
                VideoCodecPreference::H264,
                VideoCodecPreference::Vp9,
                VideoCodecPreference::Av1,
                VideoCodecPreference::Vp8,
            ],
            (VideoResolutionPreset::P1080, _)
            | (VideoResolutionPreset::P720, VideoFpsPreset::Fps60) => [
                VideoCodecPreference::Vp9,
                VideoCodecPreference::H264,
                VideoCodecPreference::Vp8,
                VideoCodecPreference::Av1,
            ],
            (VideoResolutionPreset::P720 | VideoResolutionPreset::P480, _) => [
                VideoCodecPreference::Vp8,
                VideoCodecPreference::H264,
                VideoCodecPreference::Vp9,
                VideoCodecPreference::Av1,
            ],
        };
        priority
            .into_iter()
            .find(|c| supported.contains(c))
            .or_else(|| supported.first().copied())
            .unwrap_or(VideoCodecPreference::Vp8)
    }

    pub fn apply_codec_preference(
        transceiver: &web_sys::RtcRtpTransceiver,
        pref: VideoCodecPreference,
    ) {
        if let Err(err) = Self::apply_codec_preference_for_kind(transceiver, pref, true) {
            web_sys::console::warn_1(&format!("[VoiceManager] {err}").into());
        }
    }

    fn apply_codec_preference_for_kind(
        transceiver: &web_sys::RtcRtpTransceiver,
        pref: VideoCodecPreference,
        is_sender: bool,
    ) -> Result<(), String> {
        let target_mime = pref.mime_type();

        let capabilities = if is_sender {
            web_sys::RtcRtpSender::get_capabilities("video")
        } else {
            web_sys::RtcRtpReceiver::get_capabilities("video")
        }
        .ok_or_else(|| "Video RTP capabilities are unavailable".to_string())?;

        let codecs_arr = capabilities.get_codecs();
        let preferred = js_sys::Array::new();
        let others = js_sys::Array::new();

        for i in 0..codecs_arr.length() {
            let codec_val = codecs_arr.get(i);
            let codec: web_sys::RtcRtpCodecCapability = codec_val.clone().unchecked_into();
            let mime = codec.get_mime_type();
            if mime.eq_ignore_ascii_case(target_mime) {
                preferred.push(&codec_val);
            } else {
                others.push(&codec_val);
            }
        }

        if preferred.length() == 0 {
            return Err(format!(
                "Codec {target_mime} is not supported on this device ({})",
                if is_sender { "encode" } else { "decode" }
            ));
        }

        let final_codecs = preferred.concat(&others);
        transceiver.set_codec_preferences(&final_codecs);
        Ok(())
    }

    async fn update_active_video_codec_inner(codec: VideoCodecPreference) -> Result<(), String> {
        let Some((channel_id, publisher_pc, cam_sender, scr_sender, native_transport)) =
            ACTIVE_CALL.with(|cell| {
                let guard = cell.borrow();
                let call = guard.as_ref()?;
                *call.active_video_codec.borrow_mut() = codec;
                Some((
                    call.channel_id,
                    call.publisher_pc.clone(),
                    call.camera_sender.borrow().clone(),
                    call.screen_sender.borrow().clone(),
                    call.using_native_transport,
                ))
            })
        else {
            return Ok(());
        };

        if native_transport {
            let _ = native_bridge::native_set_video_codec(codec).await;
        }

        let mut updated = false;
        for sender in [cam_sender, scr_sender].into_iter().flatten() {
            for trans in publisher_pc.get_transceivers().iter() {
                let t: web_sys::RtcRtpTransceiver = trans.unchecked_into();
                if t.sender() == sender {
                    Self::apply_codec_preference_for_kind(&t, codec, true)?;
                    updated = true;
                }
            }
        }

        if updated {
            Self::renegotiate_publisher(channel_id, &publisher_pc).await?;
        }
        Ok(())
    }

    pub fn apply_remote_track_codec(
        channel_id: ChannelId,
        user_id: UserId,
        track_kind: VoiceVideoTrackKind,
        codec: VideoCodecPreference,
    ) {
        let Some((subscriber_pc, track_opt)) = ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let call = guard.as_ref().filter(|c| c.channel_id == channel_id)?;
            call.remote_track_codecs
                .borrow_mut()
                .insert((user_id, track_kind), codec);
            let track_opt = call
                .remote_video_tracks
                .borrow()
                .get(&(user_id, track_kind))
                .cloned();
            Some((call.subscriber_pc.clone(), track_opt))
        }) else {
            return;
        };

        Self::apply_codec_to_subscriber_track(
            &subscriber_pc,
            track_opt.as_ref(),
            user_id,
            track_kind,
            codec,
        );
    }

    fn apply_codec_to_subscriber_track(
        subscriber_pc: &RtcPeerConnection,
        track_opt: Option<&MediaStreamTrack>,
        user_id: UserId,
        track_kind: VoiceVideoTrackKind,
        codec: VideoCodecPreference,
    ) {
        let prefix = match track_kind {
            VoiceVideoTrackKind::Camera => format!("camera-{user_id}-"),
            VoiceVideoTrackKind::Screen => format!("screen-{user_id}-"),
        };

        let mut prefix_fallback: Option<web_sys::RtcRtpTransceiver> = None;
        for trans in subscriber_pc.get_transceivers().iter() {
            let t: web_sys::RtcRtpTransceiver = trans.unchecked_into();
            if t.stopped() || t.direction() == web_sys::RtcRtpTransceiverDirection::Inactive {
                continue;
            }
            let recv_track = t.receiver().track();
            if recv_track.kind() != "video" {
                continue;
            }
            if track_opt.is_some_and(|expected| recv_track == *expected) {
                if let Err(err) = Self::apply_codec_preference_for_kind(&t, codec, false) {
                    web_sys::console::warn_1(&format!("[VoiceManager] {err}").into());
                }
                return;
            }
            if prefix_fallback.is_none() && recv_track.id().starts_with(&prefix) {
                prefix_fallback = Some(t);
            }
        }

        if let Some(t) = prefix_fallback
            && let Err(err) = Self::apply_codec_preference_for_kind(&t, codec, false)
        {
            web_sys::console::warn_1(&format!("[VoiceManager] {err}").into());
        }
    }

    fn reapply_subscriber_track_codecs(subscriber_pc: &RtcPeerConnection) {
        let entries = ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let Some(call) = guard.as_ref() else {
                return Vec::new();
            };
            let tracks = call.remote_video_tracks.borrow();
            call.remote_track_codecs
                .borrow()
                .iter()
                .map(|(&(uid, kind), &codec)| (uid, kind, codec, tracks.get(&(uid, kind)).cloned()))
                .collect::<Vec<_>>()
        });

        for (uid, kind, codec, track_opt) in entries {
            Self::apply_codec_to_subscriber_track(
                subscriber_pc,
                track_opt.as_ref(),
                uid,
                kind,
                codec,
            );
        }
    }

    fn register_matched_remote_video_track(
        user_id: UserId,
        track_kind: VoiceVideoTrackKind,
        track: &MediaStreamTrack,
    ) {
        let Some((subscriber_pc, pref_opt)) = ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let call = guard.as_ref()?;
            call.remote_video_tracks
                .borrow_mut()
                .insert((user_id, track_kind), track.clone());
            let pref = call
                .remote_track_codecs
                .borrow()
                .get(&(user_id, track_kind))
                .copied();
            Some((call.subscriber_pc.clone(), pref))
        }) else {
            return;
        };

        if let Some(pref) = pref_opt {
            Self::apply_codec_to_subscriber_track(
                &subscriber_pc,
                Some(track),
                user_id,
                track_kind,
                pref,
            );
        }
    }

    pub fn try_match_pending_video_tracks(
        user_id: UserId,
        is_camera_on: bool,
        is_screen_sharing: bool,
        voice_ctx: VoiceContext,
    ) {
        PENDING_REMOTE_VIDEO_TRACKS.with(|cell| {
            let mut list = cell.borrow_mut();
            if list.is_empty() {
                return;
            }

            if is_screen_sharing
                && !voice_ctx
                    .remote_screen_streams
                    .with_untracked(|m| m.contains_key(&user_id))
            {
                let idx = list
                    .iter()
                    .position(|(_, _, s_id, t_id)| {
                        s_id.contains("screen") || t_id.contains("screen")
                    })
                    .or(if is_camera_on { None } else { Some(0) });

                if let Some(i) = idx
                    && i < list.len()
                {
                    let (stream, track, _, _) = list.remove(i);
                    Self::register_matched_remote_video_track(
                        user_id,
                        VoiceVideoTrackKind::Screen,
                        &track,
                    );
                    voice_ctx.remote_screen_streams.update(|map| {
                        map.insert(user_id, stream);
                    });
                }
            }

            if is_camera_on
                && !voice_ctx
                    .remote_video_streams
                    .with_untracked(|m| m.contains_key(&user_id))
            {
                let still_needs_screen = is_screen_sharing
                    && !voice_ctx
                        .remote_screen_streams
                        .with_untracked(|m| m.contains_key(&user_id));
                let idx = list
                    .iter()
                    .position(|(_, _, s_id, t_id)| {
                        s_id.contains("camera") || t_id.contains("camera")
                    })
                    .or(if still_needs_screen { None } else { Some(0) });

                if let Some(i) = idx
                    && i < list.len()
                {
                    let (stream, track, _, _) = list.remove(i);
                    Self::register_matched_remote_video_track(
                        user_id,
                        VoiceVideoTrackKind::Camera,
                        &track,
                    );
                    voice_ctx.remote_video_streams.update(|map| {
                        map.insert(user_id, stream);
                    });
                }
            }
        });
    }

    fn sync_web_track_capabilities(
        voice_ctx: VoiceContext,
        track: &MediaStreamTrack,
        preferred_id: Option<&str>,
    ) {
        let track_dev_id = read_track_device_id(track);
        let active_id = track_dev_id.as_deref().or(preferred_id);
        if let Some(id) = active_id
            && voice_ctx
                .selected_camera_id
                .get_clone_untracked()
                .as_deref()
                != Some(id)
        {
            voice_ctx.selected_camera_id.set(Some(id.to_string()));
            save_selected_camera_id(id);
        }

        let Some(caps) = native_stream_bridge::read_web_track_capabilities(track) else {
            return;
        };

        let settings = read_video_track_settings(track);
        let max_w = caps
            .max_dimensions
            .map(|d| d.0)
            .or_else(|| settings.map(|s| s.0));
        let max_h = caps
            .max_dimensions
            .map(|d| d.1)
            .or_else(|| settings.map(|s| s.1));
        let max_fps = caps.max_fps.or_else(|| settings.map(|s| s.2));
        let facing_opt = caps.facing;

        if let (Some(w), Some(h)) = (max_w, max_h) {
            voice_ctx
                .active_camera_capabilities
                .set(Some((w, h, max_fps.unwrap_or(30))));
        }

        if let Some(id) = active_id {
            voice_ctx.available_cameras.update(|cams| {
                if let Some(cam) = cams.iter_mut().find(|c| c.id == id) {
                    if let Some(w) = max_w {
                        cam.max_width = Some(w);
                    }
                    if let Some(h) = max_h {
                        cam.max_height = Some(h);
                    }
                    if let Some(f) = max_fps {
                        cam.max_fps = Some(f);
                    }
                    if let Some(f) = facing_opt
                        && cam.facing == CameraFacing::Unknown
                    {
                        cam.facing = f;
                    }
                }
            });
        }
    }

    async fn toggle_camera_inner(voice_ctx: VoiceContext) -> Result<(), String> {
        let (
            channel_id,
            publisher_pc,
            cam_stream_cell,
            native_cam_cell,
            cam_sender_cell,
            cam_quality_cell,
            active_codec_cell,
        ) = {
            let cell = get_active_call_cell();
            let guard = cell.borrow();
            let call = guard
                .as_ref()
                .ok_or_else(|| "No active call for camera toggle".to_string())?;
            (
                call.channel_id,
                call.publisher_pc.clone(),
                Rc::clone(&call.camera_stream),
                Rc::clone(&call.native_camera_handle),
                Rc::clone(&call.camera_sender),
                Rc::clone(&call.active_camera_quality),
                Rc::clone(&call.active_video_codec),
            )
        };

        if voice_ctx.is_camera_on.get_untracked() {
            let native_cam = native_cam_cell.borrow_mut().take();
            if let Some(handle) = native_cam {
                handle.stop();
                if native_bridge::has_android_native_media() {
                    let _ = native_bridge::android_stop_camera().await;
                }
            } else if native_bridge::has_android_native_media() {
                let _ = native_bridge::android_stop_camera().await;
            }
            if let Some(stream) = cam_stream_cell.borrow_mut().take() {
                Self::stop_media_stream_tracks(&stream);
            }
            if let Some(stream) = voice_ctx.local_camera_stream.get_clone_untracked() {
                Self::stop_media_stream_tracks(&stream);
            }
            let cam_sender = cam_sender_cell.borrow_mut().take();
            if let Some(sender) = cam_sender {
                if let Some(track) = sender.track() {
                    track.set_enabled(false);
                    track.stop();
                }
                let _ = wasm_bindgen_futures::JsFuture::from(sender.replace_track(None)).await;
                publisher_pc.remove_track(&sender);
            }

            voice_ctx.is_camera_on.set(false);
            voice_ctx.local_camera_stream.set(None);
            voice_ctx.actual_camera_stats.set(None);
            voice_ctx.active_camera_capabilities.set(None);

            let is_scr = voice_ctx.is_screen_sharing.get_untracked();
            let _ = WsService::update_voice_video_state(channel_id, false, is_scr).await;

            Self::renegotiate_publisher(channel_id, &publisher_pc).await?;
        } else {
            if voice_ctx.available_cameras.with_untracked(Vec::is_empty) {
                Self::refresh_cameras(voice_ctx).await;
            }
            let selected_cam_id = voice_ctx.selected_camera_id.get_clone_untracked();
            let mut cam_quality = clamp_camera_quality_for_context(
                voice_ctx,
                voice_ctx.camera_quality.get_untracked(),
            );

            let use_android_native = native_bridge::has_android_native_media()
                && native_stream_bridge::supports_native_stream_bridge();

            let (stream, is_native_cam, native_cam_stats) = if use_android_native {
                let info =
                    native_bridge::android_start_camera(selected_cam_id.as_deref(), cam_quality)
                        .await?;
                let handle = match NativeScreenStreamHandle::open(
                    info.ws_port,
                    &info.auth_token,
                    false,
                    move || {
                        wasm_bindgen_futures::spawn_local(async move {
                            if voice_ctx.is_camera_on.get_untracked() {
                                let _ = VoiceManager::toggle_camera(voice_ctx).await;
                            }
                        });
                    },
                )
                .await
                {
                    Ok(h) => h,
                    Err(err) => {
                        let _ = native_bridge::android_stop_camera().await;
                        return Err(err);
                    }
                };
                let Some(media_stream) = handle.stream() else {
                    handle.stop();
                    let _ = native_bridge::android_stop_camera().await;
                    return Err("Android native camera bridge produced no MediaStream".to_string());
                };
                if !Self::is_current_publisher(&publisher_pc)
                    || cam_stream_cell.borrow().is_some()
                    || voice_ctx.is_camera_on.get_untracked()
                {
                    handle.stop();
                    let _ = native_bridge::android_stop_camera().await;
                    Self::stop_media_stream_tracks(&media_stream);
                    return Ok(());
                }
                *native_cam_cell.borrow_mut() = Some(handle);
                (
                    media_stream,
                    true,
                    Some((info.width, info.height, info.fps)),
                )
            } else {
                let window = web_sys::window().ok_or_else(|| "Window not found".to_string())?;
                let nav = window.navigator();
                let media_devices = nav.media_devices().map_err(|e| format!("{e:?}"))?;

                let constraints = web_sys::MediaStreamConstraints::new();
                constraints.set_audio(&false.into());
                constraints.set_video(&build_video_track_constraints(
                    cam_quality,
                    selected_cam_id.as_deref(),
                ));

                let stream_promise = media_devices
                    .get_user_media_with_constraints(&constraints)
                    .map_err(|e| format!("Camera access error: {e:?}"))?;

                let stream_js = wasm_bindgen_futures::JsFuture::from(stream_promise)
                    .await
                    .map_err(|e| format!("Failed to acquire camera: {e:?}"))?;

                let s: MediaStream = stream_js.unchecked_into();
                if !Self::is_current_publisher(&publisher_pc)
                    || cam_stream_cell.borrow().is_some()
                    || voice_ctx.is_camera_on.get_untracked()
                {
                    Self::stop_media_stream_tracks(&s);
                    return Ok(());
                }
                (s, false, None)
            };

            let video_tracks = stream.get_video_tracks();
            if video_tracks.length() == 0 {
                if is_native_cam {
                    let native_cam = native_cam_cell.borrow_mut().take();
                    if let Some(handle) = native_cam {
                        handle.stop();
                    }
                    let _ = native_bridge::android_stop_camera().await;
                }
                Self::stop_media_stream_tracks(&stream);
                return Err("No video track found in camera stream".to_string());
            }
            let track: MediaStreamTrack = video_tracks.get(0).unchecked_into();

            if !is_native_cam {
                Self::refresh_cameras(voice_ctx).await;
                Self::sync_web_track_capabilities(voice_ctx, &track, selected_cam_id.as_deref());
                let clamped = clamp_camera_quality_for_context(voice_ctx, cam_quality);
                if clamped != cam_quality {
                    cam_quality = clamped;
                    let _ = apply_video_track_constraints(&track, cam_quality).await;
                }
            } else if let Some(cam) = selected_camera_info(voice_ctx)
                && let (Some(w), Some(h)) = (cam.max_width, cam.max_height)
            {
                voice_ctx
                    .active_camera_capabilities
                    .set(Some((w, h, cam.max_fps.unwrap_or(30))));
            }

            apply_content_hint(&track, cam_quality);

            let sender = publisher_pc.add_track_0(&track, &stream);
            apply_video_sender_parameters(&sender, VoiceVideoTrackKind::Camera, cam_quality).await;

            let optimal_codec =
                Self::choose_optimal_video_codec(cam_quality, &Self::supported_video_send_codecs());
            *active_codec_cell.borrow_mut() = optimal_codec;
            voice_ctx.video_codec_preference.set(optimal_codec);

            for trans in publisher_pc.get_transceivers().iter() {
                let t: web_sys::RtcRtpTransceiver = trans.unchecked_into();
                if t.sender() == sender {
                    Self::apply_codec_preference(&t, optimal_codec);
                }
            }

            *cam_quality_cell.borrow_mut() = cam_quality;
            *cam_stream_cell.borrow_mut() = Some(stream.clone());
            *cam_sender_cell.borrow_mut() = Some(sender);

            voice_ctx.is_camera_on.set(true);
            voice_ctx.local_camera_stream.set(Some(stream));
            voice_ctx
                .actual_camera_stats
                .set(native_cam_stats.or_else(|| read_video_track_settings(&track)));

            let is_scr = voice_ctx.is_screen_sharing.get_untracked();
            let _ = WsService::update_voice_video_state(channel_id, true, is_scr).await;
            let _ = WsService::update_voice_stream_quality(
                channel_id,
                VoiceVideoTrackKind::Camera,
                cam_quality,
            )
            .await;

            Self::renegotiate_publisher(channel_id, &publisher_pc).await?;
        }

        Ok(())
    }

    async fn switch_camera_inner(voice_ctx: VoiceContext, camera_id: String) -> Result<(), String> {
        voice_ctx.selected_camera_id.set(Some(camera_id.clone()));
        save_selected_camera_id(&camera_id);

        let mut target_quality =
            clamp_camera_quality_for_context(voice_ctx, voice_ctx.camera_quality.get_untracked());

        if !voice_ctx.is_camera_on.get_untracked() {
            return Ok(());
        }

        let Some((
            channel_id,
            publisher_pc,
            cam_stream_cell,
            native_cam_cell,
            cam_sender_cell,
            cam_quality_cell,
        )) = ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let call = guard.as_ref()?;
            Some((
                call.channel_id,
                call.publisher_pc.clone(),
                Rc::clone(&call.camera_stream),
                Rc::clone(&call.native_camera_handle),
                Rc::clone(&call.camera_sender),
                Rc::clone(&call.active_camera_quality),
            ))
        })
        else {
            return Ok(());
        };

        if native_cam_cell.borrow().is_some() {
            voice_ctx.is_switching_quality.set(true);
            let info = native_bridge::android_switch_camera(&camera_id, target_quality).await;
            voice_ctx.is_switching_quality.set(false);
            let info = info?;
            *cam_quality_cell.borrow_mut() = target_quality;
            voice_ctx
                .actual_camera_stats
                .set(Some((info.width, info.height, info.fps)));
            if let Some(cam) = selected_camera_info(voice_ctx)
                && let (Some(w), Some(h)) = (cam.max_width, cam.max_height)
            {
                voice_ctx
                    .active_camera_capabilities
                    .set(Some((w, h, cam.max_fps.unwrap_or(30))));
            }
            let _ = WsService::update_voice_stream_quality(
                channel_id,
                VoiceVideoTrackKind::Camera,
                target_quality,
            )
            .await;
            return Ok(());
        }

        let Some(sender) = cam_sender_cell.borrow().clone() else {
            return Ok(());
        };
        let window = web_sys::window().ok_or_else(|| "Window not found".to_string())?;
        let media_devices = window
            .navigator()
            .media_devices()
            .map_err(|e| format!("{e:?}"))?;

        let exact_constraints = web_sys::MediaStreamConstraints::new();
        exact_constraints.set_audio(&false.into());
        exact_constraints.set_video(&build_video_track_constraints_ex(
            target_quality,
            Some(&camera_id),
            true,
        ));

        let stream_js = match media_devices.get_user_media_with_constraints(&exact_constraints) {
            Ok(p) => match wasm_bindgen_futures::JsFuture::from(p).await {
                Ok(js) => js,
                Err(_) => {
                    let fallback_constraints = web_sys::MediaStreamConstraints::new();
                    fallback_constraints.set_audio(&false.into());
                    fallback_constraints.set_video(&build_video_track_constraints_ex(
                        target_quality,
                        Some(&camera_id),
                        false,
                    ));
                    let p2 = media_devices
                        .get_user_media_with_constraints(&fallback_constraints)
                        .map_err(|e| format!("Camera switch error: {e:?}"))?;
                    wasm_bindgen_futures::JsFuture::from(p2)
                        .await
                        .map_err(|e| format!("Failed to switch camera: {e:?}"))?
                }
            },
            Err(e) => return Err(format!("Camera switch error: {e:?}")),
        };

        let new_stream: MediaStream = stream_js.unchecked_into();
        let tracks = new_stream.get_video_tracks();
        if !Self::is_current_publisher(&publisher_pc) || tracks.length() == 0 {
            Self::stop_media_stream_tracks(&new_stream);
            return Ok(());
        }
        let new_track: MediaStreamTrack = tracks.get(0).unchecked_into();

        Self::sync_web_track_capabilities(voice_ctx, &new_track, Some(&camera_id));
        let clamped = clamp_camera_quality_for_context(voice_ctx, target_quality);
        if clamped != target_quality {
            target_quality = clamped;
            let _ = apply_video_track_constraints(&new_track, target_quality).await;
        }
        apply_content_hint(&new_track, target_quality);

        wasm_bindgen_futures::JsFuture::from(sender.replace_track(Some(&new_track)))
            .await
            .map_err(|e| format!("Failed to replace camera track: {e:?}"))?;
        apply_video_sender_parameters(&sender, VoiceVideoTrackKind::Camera, target_quality).await;

        if let Some(old_stream) = cam_stream_cell.borrow_mut().replace(new_stream.clone()) {
            Self::stop_media_stream_tracks(&old_stream);
        }
        *cam_quality_cell.borrow_mut() = target_quality;
        voice_ctx.local_camera_stream.set(Some(new_stream));
        voice_ctx
            .actual_camera_stats
            .set(read_video_track_settings(&new_track));

        let _ = WsService::update_voice_stream_quality(
            channel_id,
            VoiceVideoTrackKind::Camera,
            target_quality,
        )
        .await;

        Ok(())
    }

    fn stop_all_call_media_immediately(call: &ActiveCall, voice_ctx: VoiceContext) {
        if let Some(handle) = call.native_camera_handle.borrow().as_ref() {
            handle.stop();
        }
        if let Some(handle) = call.native_screen_handle.borrow().as_ref() {
            handle.stop();
        }
        if let Some(scr) = call.screen_stream.borrow_mut().take() {
            Self::stop_media_stream_tracks(&scr);
        }
        if let Some(cam) = call.camera_stream.borrow_mut().take() {
            Self::stop_media_stream_tracks(&cam);
        }
        if let Some(scr) = voice_ctx.local_screen_stream.get_clone_untracked() {
            Self::stop_media_stream_tracks(&scr);
        }
        if let Some(cam) = voice_ctx.local_camera_stream.get_clone_untracked() {
            Self::stop_media_stream_tracks(&cam);
        }
        Self::stop_media_stream_tracks(&call._mic_stream);
        call.mic_track.set_onended(None);
        call.mic_track.set_enabled(false);
        call.mic_track.stop();

        for sender_cell in [
            &call.screen_sender,
            &call.screen_audio_sender,
            &call.camera_sender,
        ] {
            if let Some(sender) = sender_cell.borrow().as_ref()
                && let Some(track) = sender.track()
            {
                track.set_onended(None);
                track.set_enabled(false);
                track.stop();
            }
        }
        for s in call.publisher_pc.get_senders().iter() {
            let sender: web_sys::RtcRtpSender = s.unchecked_into();
            if let Some(track) = sender.track() {
                track.set_onended(None);
                track.set_enabled(false);
                track.stop();
            }
        }
        // Clear closure only after all track `onended` handlers have been detached.
        *call._on_screen_ended.borrow_mut() = None;
    }

    fn stop_media_stream_tracks(stream: &MediaStream) {
        for track in stream.get_tracks().iter() {
            let track: MediaStreamTrack = track.unchecked_into();
            track.set_onended(None);
            track.set_enabled(false);
            track.stop();
        }
    }

    async fn acquire_display_media(
        include_audio: bool,
        quality: VideoStreamQuality,
    ) -> Result<MediaStream, String> {
        let window = web_sys::window().ok_or_else(|| "Window not found".to_string())?;
        let nav = window.navigator();
        let media_devices = nav.media_devices().map_err(|e| format!("{e:?}"))?;

        let constraints: web_sys::DisplayMediaStreamConstraints =
            build_display_constraints(include_audio, quality).unchecked_into();

        let stream_promise = media_devices
            .get_display_media_with_constraints(&constraints)
            .map_err(|e| format!("Display media error: {e:?}"))?;

        let stream_js = wasm_bindgen_futures::JsFuture::from(stream_promise)
            .await
            .map_err(|e| format!("Failed to acquire screen: {e:?}"))?;

        Ok(stream_js.unchecked_into())
    }

    fn bind_screen_ended_handler(
        track: &MediaStreamTrack,
        stream: MediaStream,
        on_ended_cell: &ScreenEndedClosure,
        voice_ctx: VoiceContext,
    ) {
        let on_ended = Closure::<dyn Fn()>::new(move || {
            let ended_stream = stream.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if voice_ctx.local_screen_stream.get_clone_untracked().as_ref()
                    == Some(&ended_stream)
                {
                    let _ = VoiceManager::stop_screen_share(voice_ctx).await;
                }
            });
        });
        track.set_onended(Some(on_ended.as_ref().unchecked_ref()));
        *on_ended_cell.borrow_mut() = Some(on_ended);
    }

    async fn start_screen_share_inner(
        voice_ctx: VoiceContext,
        native_target_id: Option<String>,
    ) -> Result<(), String> {
        let (
            channel_id,
            publisher_pc,
            scr_stream_cell,
            native_screen_cell,
            scr_sender_cell,
            scr_audio_sender_cell,
            scr_quality_cell,
            active_codec_cell,
            on_ended_cell,
            using_native_transport,
        ) = {
            let cell = get_active_call_cell();
            let guard = cell.borrow();
            let call = guard
                .as_ref()
                .ok_or_else(|| "No active call for screen share".to_string())?;
            (
                call.channel_id,
                call.publisher_pc.clone(),
                Rc::clone(&call.screen_stream),
                Rc::clone(&call.native_screen_handle),
                Rc::clone(&call.screen_sender),
                Rc::clone(&call.screen_audio_sender),
                Rc::clone(&call.active_screen_quality),
                Rc::clone(&call.active_video_codec),
                Rc::clone(&call._on_screen_ended),
                call.using_native_transport,
            )
        };

        let include_audio = voice_ctx.is_screen_audio_enabled.get_untracked();
        let scr_quality = voice_ctx.screen_quality.get_untracked();
        let optimal_codec =
            Self::choose_optimal_video_codec(scr_quality, &Self::supported_video_send_codecs());
        *active_codec_cell.borrow_mut() = optimal_codec;
        voice_ctx.video_codec_preference.set(optimal_codec);

        if using_native_transport && let Some(target_id) = native_target_id {
            native_bridge::native_start_screen_share(
                target_id,
                include_audio,
                optimal_codec,
                scr_quality,
            )
            .await?;
            *scr_quality_cell.borrow_mut() = scr_quality;
            voice_ctx.is_screen_sharing.set(true);
            let _ = WsService::update_voice_video_state(
                channel_id,
                voice_ctx.is_camera_on.get_untracked(),
                true,
            )
            .await;
            let _ = WsService::update_voice_stream_quality(
                channel_id,
                VoiceVideoTrackKind::Screen,
                scr_quality,
            )
            .await;
            return Ok(());
        }

        let (stream, is_native_capture, native_stats) = if let Some(target_id) = native_target_id {
            let is_android_screen =
                target_id == "android:screen" && native_bridge::has_android_native_media();
            let info = if is_android_screen {
                native_bridge::android_start_screen_share(include_audio, scr_quality).await?
            } else {
                native_bridge::native_start_screen_share(
                    target_id,
                    include_audio,
                    optimal_codec,
                    scr_quality,
                )
                .await?
            };
            let handle = match NativeScreenStreamHandle::open(
                info.ws_port,
                &info.auth_token,
                info.has_audio,
                move || {
                    wasm_bindgen_futures::spawn_local(async move {
                        if voice_ctx.is_screen_sharing.get_untracked() {
                            let _ = VoiceManager::stop_screen_share(voice_ctx).await;
                        }
                    });
                },
            )
            .await
            {
                Ok(h) => h,
                Err(err) => {
                    if is_android_screen {
                        let _ = native_bridge::android_stop_screen_share().await;
                    } else {
                        let _ = native_bridge::native_stop_screen_share().await;
                    }
                    return Err(err);
                }
            };
            handle.set_audio_enabled(include_audio);
            let Some(media_stream) = handle.stream() else {
                handle.stop();
                if is_android_screen {
                    let _ = native_bridge::android_stop_screen_share().await;
                } else {
                    let _ = native_bridge::native_stop_screen_share().await;
                }
                return Err("Native stream bridge did not produce a MediaStream".to_string());
            };
            if !Self::is_current_publisher(&publisher_pc) || scr_stream_cell.borrow().is_some() {
                handle.stop();
                if is_android_screen {
                    let _ = native_bridge::android_stop_screen_share().await;
                } else {
                    let _ = native_bridge::native_stop_screen_share().await;
                }
                Self::stop_media_stream_tracks(&media_stream);
                return Ok(());
            }
            *native_screen_cell.borrow_mut() = Some(handle);
            (
                media_stream,
                true,
                Some((info.width, info.height, info.fps)),
            )
        } else {
            let stream = Self::acquire_display_media(include_audio, scr_quality).await?;
            (stream, false, None)
        };

        if !Self::is_current_publisher(&publisher_pc) || scr_stream_cell.borrow().is_some() {
            if is_native_capture {
                let native_handle = native_screen_cell.borrow_mut().take();
                if let Some(handle) = native_handle {
                    handle.stop();
                    if native_bridge::has_android_native_media() {
                        let _ = native_bridge::android_stop_screen_share().await;
                    } else {
                        let _ = native_bridge::native_stop_screen_share().await;
                    }
                }
            }
            Self::stop_media_stream_tracks(&stream);
            return Ok(());
        }
        let video_tracks = stream.get_video_tracks();
        if video_tracks.length() == 0 {
            if is_native_capture {
                let native_handle = native_screen_cell.borrow_mut().take();
                if let Some(handle) = native_handle {
                    handle.stop();
                    if native_bridge::has_android_native_media() {
                        let _ = native_bridge::android_stop_screen_share().await;
                    } else {
                        let _ = native_bridge::native_stop_screen_share().await;
                    }
                }
            }
            Self::stop_media_stream_tracks(&stream);
            return Err("No video track found in screen stream".to_string());
        }
        let track: MediaStreamTrack = video_tracks.get(0).unchecked_into();
        apply_content_hint(&track, scr_quality);
        Self::bind_screen_ended_handler(&track, stream.clone(), &on_ended_cell, voice_ctx);

        let sender = publisher_pc.add_track_0(&track, &stream);
        apply_video_sender_parameters(&sender, VoiceVideoTrackKind::Screen, scr_quality).await;

        for trans in publisher_pc.get_transceivers().iter() {
            let t: web_sys::RtcRtpTransceiver = trans.unchecked_into();
            if t.sender() == sender {
                Self::apply_codec_preference(&t, optimal_codec);
            }
        }

        let audio_tracks = stream.get_audio_tracks();
        let screen_audio_sender =
            if (include_audio || is_native_capture) && audio_tracks.length() > 0 {
                let audio_track: MediaStreamTrack = audio_tracks.get(0).unchecked_into();
                audio_track.set_enabled(include_audio);
                let audio_sender = publisher_pc.add_track_0(&audio_track, &stream);
                apply_sender_max_bitrate(&audio_sender, SCREEN_AUDIO_OPUS_MAX_BITRATE_BPS).await;
                Some(audio_sender)
            } else {
                for t in audio_tracks.iter() {
                    let audio_track: MediaStreamTrack = t.unchecked_into();
                    stream.remove_track(&audio_track);
                    audio_track.stop();
                }
                if include_audio && !is_native_capture {
                    voice_ctx.is_screen_audio_enabled.set(false);
                }
                None
            };

        *scr_quality_cell.borrow_mut() = scr_quality;
        *scr_stream_cell.borrow_mut() = Some(stream.clone());
        *scr_sender_cell.borrow_mut() = Some(sender);
        *scr_audio_sender_cell.borrow_mut() = screen_audio_sender;

        voice_ctx.is_screen_sharing.set(true);
        voice_ctx.local_screen_stream.set(Some(stream.clone()));
        let initial_stats = read_video_track_settings(&track).or(native_stats);
        voice_ctx.actual_screen_stats.set(initial_stats);
        if !is_native_capture && initial_stats.is_none() {
            let track_for_stats = track.clone();
            let pub_pc_for_stats = publisher_pc.clone();
            wasm_bindgen_futures::spawn_local(async move {
                gloo_timers::future::TimeoutFuture::new(400).await;
                if Self::is_current_publisher(&pub_pc_for_stats)
                    && voice_ctx.is_screen_sharing.get_untracked()
                {
                    voice_ctx
                        .actual_screen_stats
                        .set(read_video_track_settings(&track_for_stats));
                }
            });
        }

        let publish = async {
            WsService::update_voice_video_state(
                channel_id,
                voice_ctx.is_camera_on.get_untracked(),
                true,
            )
            .await
            .map_err(|err| err.to_string())?;
            let _ = WsService::update_voice_stream_quality(
                channel_id,
                VoiceVideoTrackKind::Screen,
                scr_quality,
            )
            .await;
            Self::renegotiate_publisher(channel_id, &publisher_pc).await
        }
        .await;
        if publish.is_err()
            && voice_ctx.local_screen_stream.get_clone_untracked().as_ref() == Some(&stream)
        {
            let _ = Self::stop_screen_share_inner(voice_ctx).await;
        }
        publish
    }

    async fn set_screen_audio_inner(voice_ctx: VoiceContext, enabled: bool) -> Result<(), String> {
        voice_ctx.is_screen_audio_enabled.set(enabled);

        if !voice_ctx.is_screen_sharing.get_untracked() {
            return Ok(());
        }

        let Some((
            channel_id,
            publisher_pc,
            scr_stream_cell,
            native_screen_cell,
            scr_sender_cell,
            scr_audio_sender_cell,
            on_ended_cell,
        )) = ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let call = guard.as_ref()?;
            Some((
                call.channel_id,
                call.publisher_pc.clone(),
                Rc::clone(&call.screen_stream),
                Rc::clone(&call.native_screen_handle),
                Rc::clone(&call.screen_sender),
                Rc::clone(&call.screen_audio_sender),
                Rc::clone(&call._on_screen_ended),
            ))
        })
        else {
            return Ok(());
        };

        let has_native_screen = {
            let guard = native_screen_cell.borrow();
            if let Some(handle) = guard.as_ref() {
                handle.set_audio_enabled(enabled);
                if let Some(sender) = scr_audio_sender_cell.borrow().as_ref()
                    && let Some(track) = sender.track()
                {
                    track.set_enabled(enabled);
                }
                true
            } else {
                false
            }
        };
        if has_native_screen {
            if native_bridge::has_android_native_media() {
                native_bridge::android_set_screen_audio(enabled);
            } else {
                native_bridge::native_set_screen_audio(enabled).await;
            }
            return Ok(());
        }

        if !enabled {
            let sender = scr_audio_sender_cell.borrow_mut().take();
            if let Some(sender) = sender {
                if let Some(track) = sender.track() {
                    track.stop();
                }
                publisher_pc.remove_track(&sender);
                if let Some(stream) = scr_stream_cell.borrow().as_ref() {
                    for t in stream.get_audio_tracks().iter() {
                        let audio_track: MediaStreamTrack = t.unchecked_into();
                        stream.remove_track(&audio_track);
                        audio_track.stop();
                    }
                }
                Self::renegotiate_publisher(channel_id, &publisher_pc).await?;
            }
            return Ok(());
        }

        if scr_audio_sender_cell.borrow().is_some() {
            return Ok(());
        }

        let new_stream =
            match Self::acquire_display_media(true, voice_ctx.screen_quality.get_untracked()).await
            {
                Ok(stream) => stream,
                Err(err) => {
                    voice_ctx.is_screen_audio_enabled.set(false);
                    return Err(err);
                }
            };

        let existing_stream = scr_stream_cell.borrow().clone();
        let Some(existing_stream) = existing_stream else {
            Self::stop_media_stream_tracks(&new_stream);
            return Ok(());
        };
        if !Self::is_current_publisher(&publisher_pc) {
            Self::stop_media_stream_tracks(&new_stream);
            return Ok(());
        }

        let new_audio_tracks = new_stream.get_audio_tracks();
        if new_audio_tracks.length() == 0 {
            Self::stop_media_stream_tracks(&new_stream);
            voice_ctx.is_screen_audio_enabled.set(false);
            return Ok(());
        }
        let new_audio_track: MediaStreamTrack = new_audio_tracks.get(0).unchecked_into();

        let new_video_tracks = new_stream.get_video_tracks();
        if new_video_tracks.length() > 0 {
            let new_video_track: MediaStreamTrack = new_video_tracks.get(0).unchecked_into();
            let video_sender = scr_sender_cell.borrow().clone();
            if let Some(video_sender) = video_sender {
                let _ = wasm_bindgen_futures::JsFuture::from(
                    video_sender.replace_track(Some(&new_video_track)),
                )
                .await;
            }
            for old_track in existing_stream.get_video_tracks().iter() {
                let old_video: MediaStreamTrack = old_track.unchecked_into();
                old_video.set_onended(None);
                existing_stream.remove_track(&old_video);
                old_video.stop();
            }
            Self::bind_screen_ended_handler(
                &new_video_track,
                existing_stream.clone(),
                &on_ended_cell,
                voice_ctx,
            );
            existing_stream.add_track(&new_video_track);
        }

        for old_track in existing_stream.get_audio_tracks().iter() {
            let old_audio: MediaStreamTrack = old_track.unchecked_into();
            existing_stream.remove_track(&old_audio);
            old_audio.stop();
        }
        existing_stream.add_track(&new_audio_track);

        let audio_sender = publisher_pc.add_track_0(&new_audio_track, &existing_stream);
        apply_sender_max_bitrate(&audio_sender, SCREEN_AUDIO_OPUS_MAX_BITRATE_BPS).await;
        *scr_audio_sender_cell.borrow_mut() = Some(audio_sender);
        voice_ctx.local_screen_stream.set(Some(existing_stream));

        Self::renegotiate_publisher(channel_id, &publisher_pc).await
    }

    async fn stop_screen_share_inner(voice_ctx: VoiceContext) -> Result<(), String> {
        let (
            channel_id,
            publisher_pc,
            scr_stream_cell,
            native_screen_cell,
            scr_sender_cell,
            scr_audio_sender_cell,
            on_ended_cell,
            using_native_transport,
        ) = {
            let cell = get_active_call_cell();
            let guard = cell.borrow();
            let call = guard
                .as_ref()
                .ok_or_else(|| "No active call for screen share".to_string())?;
            (
                call.channel_id,
                call.publisher_pc.clone(),
                Rc::clone(&call.screen_stream),
                Rc::clone(&call.native_screen_handle),
                Rc::clone(&call.screen_sender),
                Rc::clone(&call.screen_audio_sender),
                Rc::clone(&call._on_screen_ended),
                call.using_native_transport,
            )
        };

        let native_handle = native_screen_cell.borrow_mut().take();
        if let Some(handle) = native_handle {
            handle.stop();
            if native_bridge::has_android_native_media() {
                let _ = native_bridge::android_stop_screen_share().await;
            } else {
                let _ = native_bridge::native_stop_screen_share().await;
            }
        } else if using_native_transport {
            let _ = native_bridge::native_stop_screen_share().await;
        } else if native_bridge::has_android_native_media() {
            let _ = native_bridge::android_stop_screen_share().await;
        }

        let Some(stream) = scr_stream_cell.borrow_mut().take() else {
            voice_ctx.is_screen_sharing.set(false);
            voice_ctx.local_screen_stream.set(None);
            return Ok(());
        };
        Self::stop_media_stream_tracks(&stream);
        if let Some(sender) = scr_sender_cell.borrow_mut().take() {
            if let Some(track) = sender.track() {
                track.set_onended(None);
                track.set_enabled(false);
                track.stop();
            }
            publisher_pc.remove_track(&sender);
        }
        if let Some(sender) = scr_audio_sender_cell.borrow_mut().take() {
            if let Some(track) = sender.track() {
                track.set_onended(None);
                track.set_enabled(false);
                track.stop();
            }
            publisher_pc.remove_track(&sender);
        }
        *on_ended_cell.borrow_mut() = None;

        voice_ctx.is_screen_sharing.set(false);
        voice_ctx.local_screen_stream.set(None);
        voice_ctx.actual_screen_stats.set(None);

        let is_cam = voice_ctx.is_camera_on.get_untracked();
        let _ = WsService::update_voice_video_state(channel_id, is_cam, false).await;

        Self::renegotiate_publisher(channel_id, &publisher_pc).await?;
        Ok(())
    }

    async fn set_stream_quality_inner(
        voice_ctx: VoiceContext,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    ) -> Result<Option<(u32, u32, u16)>, String> {
        let quality = match track_kind {
            VoiceVideoTrackKind::Camera => clamp_camera_quality_for_context(voice_ctx, quality),
            VoiceVideoTrackKind::Screen => quality,
        };
        let Some((
            channel_id,
            publisher_pc,
            cam_stream_cell,
            native_cam_cell,
            cam_sender_cell,
            scr_stream_cell,
            native_screen_cell,
            scr_sender_cell,
            cam_quality_cell,
            scr_quality_cell,
            active_codec_cell,
            using_native_transport,
        )) = ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let call = guard.as_ref()?;
            Some((
                call.channel_id,
                call.publisher_pc.clone(),
                Rc::clone(&call.camera_stream),
                Rc::clone(&call.native_camera_handle),
                Rc::clone(&call.camera_sender),
                Rc::clone(&call.screen_stream),
                Rc::clone(&call.native_screen_handle),
                Rc::clone(&call.screen_sender),
                Rc::clone(&call.active_camera_quality),
                Rc::clone(&call.active_screen_quality),
                Rc::clone(&call.active_video_codec),
                call.using_native_transport,
            ))
        })
        else {
            return Ok(None);
        };

        let has_native_screen =
            track_kind == VoiceVideoTrackKind::Screen && native_screen_cell.borrow().is_some();
        let has_native_camera =
            track_kind == VoiceVideoTrackKind::Camera && native_cam_cell.borrow().is_some();

        if has_native_camera {
            native_bridge::android_update_camera_quality(quality).await?;
        } else if has_native_screen {
            if native_bridge::has_android_native_media() {
                native_bridge::android_update_screen_quality(quality).await?;
            } else {
                native_bridge::native_set_stream_quality(track_kind, quality).await?;
            }
        } else if using_native_transport {
            native_bridge::native_set_stream_quality(track_kind, quality).await?;
        }

        let sender_opt = match track_kind {
            VoiceVideoTrackKind::Camera => cam_sender_cell.borrow().clone(),
            VoiceVideoTrackKind::Screen => scr_sender_cell.borrow().clone(),
        };
        let Some(sender) = sender_opt else {
            match track_kind {
                VoiceVideoTrackKind::Camera => *cam_quality_cell.borrow_mut() = quality,
                VoiceVideoTrackKind::Screen => *scr_quality_cell.borrow_mut() = quality,
            }
            return Ok(None);
        };

        let Some(mut active_track) = sender.track() else {
            return Ok(None);
        };

        let prev_quality = match track_kind {
            VoiceVideoTrackKind::Camera => *cam_quality_cell.borrow(),
            VoiceVideoTrackKind::Screen => *scr_quality_cell.borrow(),
        };

        voice_ctx.is_switching_quality.set(true);

        // Tier 1: Live 0ms in-band constraints + RTP sender bitrate/framerate adaptation.
        let tier1_res = if has_native_screen || has_native_camera {
            Ok(())
        } else {
            apply_video_track_constraints(&active_track, quality).await
        };
        apply_video_sender_parameters(&sender, track_kind, quality).await;

        // Tier 2: Silent USB camera track auto-restart when `applyConstraints` is ignored.
        if track_kind == VoiceVideoTrackKind::Camera && !has_native_camera {
            let mut needs_camera_restart = tier1_res.is_err();
            if !needs_camera_restart && let Some((_, target_h)) = quality.resolution.dimensions() {
                gloo_timers::future::TimeoutFuture::new(250).await;
                if let Some((_, actual_h, _)) = read_video_track_settings(&active_track)
                    && actual_h.abs_diff(target_h) > 120
                {
                    needs_camera_restart = true;
                }
            }

            if needs_camera_restart
                && Self::is_current_publisher(&publisher_pc)
                && let Some(window) = web_sys::window()
                && let Ok(media_devices) = window.navigator().media_devices()
            {
                let device_id = read_track_device_id(&active_track);
                let constraints = web_sys::MediaStreamConstraints::new();
                constraints.set_audio(&false.into());
                constraints.set_video(&build_video_track_constraints(
                    quality,
                    device_id.as_deref(),
                ));

                if let Ok(stream_promise) =
                    media_devices.get_user_media_with_constraints(&constraints)
                    && let Ok(stream_js) =
                        wasm_bindgen_futures::JsFuture::from(stream_promise).await
                {
                    let new_stream: MediaStream = stream_js.unchecked_into();
                    let new_tracks = new_stream.get_video_tracks();
                    if Self::is_current_publisher(&publisher_pc) && new_tracks.length() > 0 {
                        let new_track: MediaStreamTrack = new_tracks.get(0).unchecked_into();
                        apply_content_hint(&new_track, quality);
                        if wasm_bindgen_futures::JsFuture::from(
                            sender.replace_track(Some(&new_track)),
                        )
                        .await
                        .is_ok()
                        {
                            if let Some(old_stream) =
                                cam_stream_cell.borrow_mut().replace(new_stream.clone())
                            {
                                Self::stop_media_stream_tracks(&old_stream);
                            }
                            voice_ctx.local_camera_stream.set(Some(new_stream));
                            active_track = new_track;
                            apply_video_sender_parameters(&sender, track_kind, quality).await;
                        } else {
                            Self::stop_media_stream_tracks(&new_stream);
                        }
                    } else {
                        Self::stop_media_stream_tracks(&new_stream);
                    }
                }
            }
        } else if let Some(stream) = scr_stream_cell.borrow().as_ref()
            && let Some(video_track) = stream
                .get_video_tracks()
                .iter()
                .next()
                .and_then(|v| v.dyn_into::<MediaStreamTrack>().ok())
        {
            active_track = video_track;
        }

        match track_kind {
            VoiceVideoTrackKind::Camera => *cam_quality_cell.borrow_mut() = quality,
            VoiceVideoTrackKind::Screen => *scr_quality_cell.borrow_mut() = quality,
        }

        let optimal_codec =
            Self::choose_optimal_video_codec(quality, &Self::supported_video_send_codecs());
        let prev_codec = *active_codec_cell.borrow();
        let codec_changed = optimal_codec != prev_codec;
        if codec_changed {
            *active_codec_cell.borrow_mut() = optimal_codec;
            voice_ctx.video_codec_preference.set(optimal_codec);
            for trans in publisher_pc.get_transceivers().iter() {
                let t: web_sys::RtcRtpTransceiver = trans.unchecked_into();
                if t.sender() == sender {
                    Self::apply_codec_preference(&t, optimal_codec);
                }
            }
            if using_native_transport {
                let _ = native_bridge::native_set_video_codec(optimal_codec).await;
            }
        }

        // Tier 3: Renegotiate when auto-selected codec changes or H.264 crosses level boundaries.
        let needs_renegotiation = codec_changed
            || (optimal_codec == VideoCodecPreference::H264
                && crosses_h264_level_boundary(prev_quality, quality));
        if needs_renegotiation
            && Self::is_current_publisher(&publisher_pc)
            && let Err(err) = Self::renegotiate_publisher(channel_id, &publisher_pc).await
        {
            web_sys::console::warn_1(
                &format!("[VoiceManager] Quality codec/level renegotiation warning: {err}").into(),
            );
        }

        let actual_stats = read_video_track_settings(&active_track).or_else(|| {
            if has_native_screen {
                let fps = quality.fps.as_u16();
                native_screen_cell
                    .borrow()
                    .as_ref()
                    .and_then(NativeScreenStreamHandle::current_dimensions)
                    .or_else(|| quality.resolution.dimensions())
                    .or_else(|| {
                        voice_ctx
                            .actual_screen_stats
                            .get_untracked()
                            .map(|(w, h, _)| (w, h))
                    })
                    .map(|(w, h)| (w, h, fps))
            } else if has_native_camera {
                let fps = quality.fps.as_u16();
                native_cam_cell
                    .borrow()
                    .as_ref()
                    .and_then(NativeScreenStreamHandle::current_dimensions)
                    .or_else(|| quality.resolution.dimensions())
                    .or_else(|| {
                        voice_ctx
                            .actual_camera_stats
                            .get_untracked()
                            .map(|(w, h, _)| (w, h))
                    })
                    .map(|(w, h)| (w, h, fps))
            } else {
                None
            }
        });
        match track_kind {
            VoiceVideoTrackKind::Camera => {
                voice_ctx.actual_camera_stats.set(actual_stats);
                if has_native_camera {
                    let pub_pc_for_stats = publisher_pc.clone();
                    let target_fps = quality.fps.as_u16();
                    wasm_bindgen_futures::spawn_local(async move {
                        gloo_timers::future::TimeoutFuture::new(350).await;
                        let refreshed = ACTIVE_CALL.with(|cell| {
                            cell.borrow()
                                .as_ref()
                                .filter(|c| c.publisher_pc == pub_pc_for_stats)
                                .and_then(|c| {
                                    c.native_camera_handle
                                        .borrow()
                                        .as_ref()
                                        .and_then(NativeScreenStreamHandle::current_dimensions)
                                })
                        });
                        if let Some((w, h)) = refreshed {
                            voice_ctx.actual_camera_stats.set(Some((w, h, target_fps)));
                        }
                    });
                }
            }
            VoiceVideoTrackKind::Screen => {
                voice_ctx.actual_screen_stats.set(actual_stats);
                if has_native_screen {
                    let pub_pc_for_stats = publisher_pc.clone();
                    let target_fps = quality.fps.as_u16();
                    wasm_bindgen_futures::spawn_local(async move {
                        gloo_timers::future::TimeoutFuture::new(350).await;
                        let refreshed = ACTIVE_CALL.with(|cell| {
                            cell.borrow()
                                .as_ref()
                                .filter(|c| c.publisher_pc == pub_pc_for_stats)
                                .and_then(|c| {
                                    c.native_screen_handle
                                        .borrow()
                                        .as_ref()
                                        .and_then(NativeScreenStreamHandle::current_dimensions)
                                })
                        });
                        if let Some((w, h)) = refreshed {
                            voice_ctx.actual_screen_stats.set(Some((w, h, target_fps)));
                        }
                    });
                }
            }
        }

        let _ = WsService::update_voice_stream_quality(channel_id, track_kind, quality).await;
        voice_ctx.is_switching_quality.set(false);
        Ok(actual_stats)
    }

    fn collect_published_track_meta(
        publisher_pc: &RtcPeerConnection,
    ) -> (Vec<PublishedTrackMeta>, Option<String>, Option<String>) {
        ACTIVE_CALL.with(|cell| {
            let guard = cell.borrow();
            let Some(call) = guard.as_ref().filter(|c| c.publisher_pc == *publisher_pc) else {
                return (Vec::new(), None, None);
            };
            let mic_stream_id = call._mic_stream.id();
            let cam_stream_id = call
                .camera_stream
                .borrow()
                .as_ref()
                .map(MediaStream::id)
                .unwrap_or_default();
            let screen_stream_id = call.screen_stream.borrow().as_ref().map(MediaStream::id);
            let cam_sender = call.camera_sender.borrow().clone();
            let scr_sender = call.screen_sender.borrow().clone();
            let scr_audio_sender = call.screen_audio_sender.borrow().clone();
            let active_codec = *call.active_video_codec.borrow();
            let cam_quality = *call.active_camera_quality.borrow();
            let scr_quality = *call.active_screen_quality.borrow();

            let mut metas = Vec::new();
            let mut screen_audio_mid = None;

            for trans in publisher_pc.get_transceivers().iter() {
                let t: web_sys::RtcRtpTransceiver = trans.unchecked_into();
                if t.stopped() {
                    continue;
                }
                let sender = t.sender();
                let Some(track) = sender.track() else {
                    continue;
                };
                let mid = t.mid();
                let track_id = track.id();
                if sender == call.mic_sender {
                    metas.push(PublishedTrackMeta {
                        mid,
                        stream_id: mic_stream_id.clone(),
                        track_id,
                        source: VoiceTrackSource::Microphone,
                        codec: None,
                        layers: Vec::new(),
                    });
                } else if cam_sender.as_ref().is_some_and(|s| *s == sender) {
                    let fallback =
                        read_video_track_settings(&track).map_or((1280, 720), |(w, h, _)| (w, h));
                    metas.push(PublishedTrackMeta {
                        mid,
                        stream_id: cam_stream_id.clone(),
                        track_id,
                        source: VoiceTrackSource::Camera,
                        codec: Some(active_codec),
                        layers: build_single_high_layer(cam_quality, fallback),
                    });
                } else if scr_sender.as_ref().is_some_and(|s| *s == sender) {
                    let fallback =
                        read_video_track_settings(&track).map_or((1920, 1080), |(w, h, _)| (w, h));
                    metas.push(PublishedTrackMeta {
                        mid,
                        stream_id: screen_stream_id.clone().unwrap_or_default(),
                        track_id,
                        source: VoiceTrackSource::ScreenVideo,
                        codec: Some(active_codec),
                        layers: build_single_high_layer(scr_quality, fallback),
                    });
                } else if scr_audio_sender.as_ref().is_some_and(|s| *s == sender) {
                    screen_audio_mid = mid.clone();
                    metas.push(PublishedTrackMeta {
                        mid,
                        stream_id: screen_stream_id.clone().unwrap_or_default(),
                        track_id,
                        source: VoiceTrackSource::ScreenAudio,
                        codec: None,
                        layers: Vec::new(),
                    });
                }
            }
            (metas, screen_stream_id, screen_audio_mid)
        })
    }

    async fn rollback_publisher_if_needed(publisher_pc: &RtcPeerConnection) {
        if publisher_pc.signaling_state() != RtcSignalingState::Stable {
            let rollback = RtcSessionDescriptionInit::new(RtcSdpType::Rollback);
            let _ =
                wasm_bindgen_futures::JsFuture::from(publisher_pc.set_local_description(&rollback))
                    .await;
        }
    }

    async fn renegotiate_publisher(
        channel_id: ChannelId,
        publisher_pc: &RtcPeerConnection,
    ) -> Result<(), String> {
        let (negotiation, publisher_answer) = ACTIVE_CALL
            .with(|cell| {
                let call = cell.borrow();
                let call = call
                    .as_ref()
                    .filter(|call| call.publisher_pc == *publisher_pc)?;
                Some((
                    Rc::clone(&call.publisher_negotiation),
                    Rc::clone(&call.publisher_answer),
                ))
            })
            .ok_or_else(|| "Voice call ended".to_string())?;
        let _guard = negotiation.lock().await;
        if publisher_pc.signaling_state() != RtcSignalingState::Stable {
            Self::rollback_publisher_if_needed(publisher_pc).await;
        }
        if publisher_pc.signaling_state() != RtcSignalingState::Stable {
            return Err("Publisher is still waiting for its previous answer".to_string());
        }

        let offer_promise = publisher_pc.create_offer();
        let offer_val = wasm_bindgen_futures::JsFuture::from(offer_promise)
            .await
            .map_err(|e| format!("{e:?}"))?;
        let offer_desc: RtcSessionDescriptionInit = offer_val.clone().unchecked_into();
        let raw_sdp = get_sdp_from_js(&offer_val);

        let set_pub_local = publisher_pc.set_local_description(&offer_desc);
        wasm_bindgen_futures::JsFuture::from(set_pub_local)
            .await
            .map_err(|e| format!("{e:?}"))?;

        if !Self::is_current_publisher(publisher_pc) {
            return Err("Voice call ended".to_string());
        }

        let (published_tracks, screen_stream_id, screen_audio_mid) =
            Self::collect_published_track_meta(publisher_pc);
        let offer_sdp = tune_screen_audio_opus_sdp(&raw_sdp, screen_audio_mid.as_deref());
        if offer_sdp != raw_sdp {
            let tuned_desc = RtcSessionDescriptionInit::new(RtcSdpType::Offer);
            tuned_desc.set_sdp(&offer_sdp);
            let _ = wasm_bindgen_futures::JsFuture::from(
                publisher_pc.set_local_description(&tuned_desc),
            )
            .await;
        }

        let (reply, answer) = oneshot::channel();
        publisher_answer.replace(Some(reply));
        let send = WsService::send_voice_signal(
            channel_id,
            VoiceSignalData::Offer {
                session: VoiceSessionType::Publisher,
                sdp: offer_sdp,
                screen_stream_id,
                published_tracks,
                subscribed_tracks: Vec::new(),
            },
        )
        .await;
        let result = if let Err(err) = send {
            Err(err.to_string())
        } else {
            match select(
                answer,
                gloo_timers::future::TimeoutFuture::new(PUBLISHER_ANSWER_TIMEOUT_MS),
            )
            .await
            {
                Either::Left((Ok(result), _)) => result,
                Either::Left((Err(_), _)) => Err("Voice call ended".to_string()),
                Either::Right(_) => Err("Timed out waiting for publisher answer".to_string()),
            }
        };
        publisher_answer.borrow_mut().take();
        if result.is_err() && Self::is_current_publisher(publisher_pc) {
            Self::rollback_publisher_if_needed(publisher_pc).await;
        }
        result
    }

    fn is_current_publisher(publisher_pc: &RtcPeerConnection) -> bool {
        ACTIVE_CALL.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|call| call.publisher_pc == *publisher_pc)
        })
    }
}

fn create_rtc_configuration() -> Result<RtcConfiguration, JsValue> {
    let config = RtcConfiguration::new();
    let ice_servers = js_sys::Array::new();
    let configured = ICE_SERVERS.with(|cell| cell.borrow().clone());
    let entries = if configured.is_empty() {
        vec![IceServerConfig {
            urls: vec!["stun:127.0.0.1:3478".to_string()],
            username: None,
            credential: None,
        }]
    } else {
        configured
    };

    for entry in entries {
        if entry.urls.is_empty() {
            continue;
        }
        let ice_server = RtcIceServer::new();
        let urls = js_sys::Array::new();
        for url in &entry.urls {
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
