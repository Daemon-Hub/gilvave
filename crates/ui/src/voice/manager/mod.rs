//! Serialized client voice controller (`WebMediaBackend` + `NativeMediaBackend` bridge).

mod camera;
mod codecs;
mod connection;
mod media_constraints;
mod quality;
mod screen_share;
mod signaling;

use futures_channel::{
    mpsc::{UnboundedSender, unbounded},
    oneshot,
};
use futures_util::{StreamExt, lock::Mutex};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use web_sys::{
    AudioContext, GainNode, HtmlAudioElement, MediaStream, MediaStreamAudioSourceNode,
    MediaStreamTrack, RtcIceCandidateInit, RtcPeerConnection, RtcPeerConnectionIceEvent,
    RtcTrackEvent,
};

use gilvave_core::{
    dto::voice::{
        CameraFacing, IceServerConfig, SubscribedTrackMeta, VideoCodecPreference,
        VideoStreamQuality, VoiceSignalData, VoiceVideoTrackKind,
    },
    ids::{ChannelId, UserId},
};

use crate::{
    components::common::{UserProfileContext, VoiceConnectionStatus, VoiceContext},
    gateway::service::WsService,
    voice::{native_bridge, native_stream_bridge::NativeScreenStreamHandle, vad::VadController},
};

use media_constraints::{
    clamp_camera_quality_for_context, save_quality_preference, save_selected_camera_id,
};

pub(super) type ScreenEndedClosure = Rc<RefCell<Option<Closure<dyn Fn()>>>>;
pub(super) type PublisherAnswer = Rc<RefCell<Option<oneshot::Sender<Result<(), String>>>>>;
pub(super) type StreamQualityReply = oneshot::Sender<Result<Option<(u32, u32, u16)>, String>>;

pub(super) const PUBLISHER_ANSWER_TIMEOUT_MS: u32 = 10_000;
const WS_RECONNECT_GRACE_MS: u32 = 20_000;
pub(super) const MIC_OPUS_MAX_BITRATE_BPS: u32 = 64_000;
pub(super) const SCREEN_AUDIO_OPUS_MAX_BITRATE_BPS: u32 = 160_000;

pub(super) struct RemoteAudioBinding {
    pub(super) element: HtmlAudioElement,
    pub(super) track: MediaStreamTrack,
    pub(super) source_node: Option<MediaStreamAudioSourceNode>,
    pub(super) gain_node: Option<GainNode>,
    pub(super) track_id: String,
    pub(super) _on_ended: Option<Closure<dyn Fn()>>,
}

impl RemoteAudioBinding {
    pub(super) fn dispose(&mut self) {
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct VoiceProxyPolicy {
    pub(super) manual_proxy: bool,
    pub(super) strict: bool,
    pub(super) server_host_override: Option<String>,
}

pub(super) enum VoiceControlCommand {
    Connect {
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
        allow_direct_media: bool,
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

pub(super) struct ActiveCall {
    pub(super) channel_id: ChannelId,
    pub(super) session_epoch: u64,
    pub(super) using_native_transport: bool,
    pub(super) publisher_pc: RtcPeerConnection,
    pub(super) publisher_negotiation: Rc<Mutex<()>>,
    pub(super) publisher_answer: PublisherAnswer,
    pub(super) subscriber_pc: RtcPeerConnection,
    pub(super) pending_pub_candidates: Rc<RefCell<Vec<RtcIceCandidateInit>>>,
    pub(super) pending_sub_candidates: Rc<RefCell<Vec<RtcIceCandidateInit>>>,
    pub(super) subscribed_tracks: Rc<RefCell<Vec<SubscribedTrackMeta>>>,
    pub(super) _mic_stream: MediaStream,
    pub(super) mic_track: MediaStreamTrack,
    pub(super) mic_sender: web_sys::RtcRtpSender,
    pub(super) vad: Option<VadController>,
    pub(super) remote_audio: Rc<RefCell<HashMap<UserId, RemoteAudioBinding>>>,
    pub(super) unidentified_audio: Rc<RefCell<HashMap<String, RemoteAudioBinding>>>,
    pub(super) audio_ctx: Option<AudioContext>,
    pub(super) _on_publisher_ice: Closure<dyn Fn(RtcPeerConnectionIceEvent)>,
    pub(super) _on_subscriber_ice: Closure<dyn Fn(RtcPeerConnectionIceEvent)>,
    pub(super) _on_subscriber_track: Closure<dyn Fn(RtcTrackEvent)>,
    pub(super) _on_publisher_state: Closure<dyn Fn()>,
    pub(super) _on_subscriber_state: Closure<dyn Fn()>,
    pub(super) camera_stream: Rc<RefCell<Option<MediaStream>>>,
    pub(super) native_camera_handle: Rc<RefCell<Option<NativeScreenStreamHandle>>>,
    pub(super) camera_sender: Rc<RefCell<Option<web_sys::RtcRtpSender>>>,
    pub(super) screen_stream: Rc<RefCell<Option<MediaStream>>>,
    pub(super) native_screen_handle: Rc<RefCell<Option<NativeScreenStreamHandle>>>,
    pub(super) screen_sender: Rc<RefCell<Option<web_sys::RtcRtpSender>>>,
    pub(super) screen_audio_sender: Rc<RefCell<Option<web_sys::RtcRtpSender>>>,
    pub(super) active_camera_quality: Rc<RefCell<VideoStreamQuality>>,
    pub(super) active_screen_quality: Rc<RefCell<VideoStreamQuality>>,
    pub(super) active_video_codec: Rc<RefCell<VideoCodecPreference>>,
    pub(super) remote_video_tracks:
        Rc<RefCell<HashMap<(UserId, VoiceVideoTrackKind), MediaStreamTrack>>>,
    pub(super) remote_track_codecs:
        Rc<RefCell<HashMap<(UserId, VoiceVideoTrackKind), VideoCodecPreference>>>,
    pub(super) _on_screen_ended: ScreenEndedClosure,
}

thread_local! {
    pub(super) static ACTIVE_CALL: Rc<RefCell<Option<ActiveCall>>> = Rc::new(RefCell::new(None));
    static CONTROL_TX: RefCell<Option<UnboundedSender<VoiceControlCommand>>> = const { RefCell::new(None) };
    static SIGNAL_TX: RefCell<Option<UnboundedSender<VoiceSignalCommand>>> = const { RefCell::new(None) };
    pub(super) static PENDING_REMOTE_VIDEO_TRACKS: RefCell<Vec<(MediaStream, MediaStreamTrack, String, String)>> = const { RefCell::new(Vec::new()) };
    pub(super) static CONNECT_GENERATION: Cell<u64> = const { Cell::new(0) };
    pub(super) static SESSION_EPOCH: Cell<u64> = const { Cell::new(0) };
    pub(super) static WS_GRACE_GENERATION: Cell<u64> = const { Cell::new(0) };
    pub(super) static LAST_ICE_RESTART_MS: Cell<f64> = const { Cell::new(0.0) };
    pub(super) static MUTED_BY_DEAFEN: Cell<bool> = const { Cell::new(false) };
    pub(super) static ICE_SERVERS: RefCell<Vec<IceServerConfig>> = const { RefCell::new(Vec::new()) };
    pub(super) static VOICE_PROXY_POLICY: RefCell<VoiceProxyPolicy> = const { RefCell::new(VoiceProxyPolicy {
        manual_proxy: false,
        strict: false,
        server_host_override: None,
    }) };
    pub(super) static ALLOW_DIRECT_MEDIA_FOR_CALL: Cell<bool> = const { Cell::new(false) };
    pub(super) static USER_VOLUMES: RefCell<HashMap<UserId, f64>> = RefCell::new(HashMap::new());
}

pub(super) fn get_active_call_cell() -> Rc<RefCell<Option<ActiveCall>>> {
    ACTIVE_CALL.with(Rc::clone)
}

pub(super) fn ensure_control_actor() -> UnboundedSender<VoiceControlCommand> {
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
                        allow_direct_media,
                        reply,
                    } => {
                        let res = VoiceManager::connect_inner(
                            channel_id,
                            voice_ctx,
                            user_profile,
                            allow_direct_media,
                        )
                        .await;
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
                            let allow_direct = ALLOW_DIRECT_MEDIA_FOR_CALL.with(Cell::get);
                            let _ = VoiceManager::connect_inner(
                                channel_id,
                                voice_ctx,
                                user_profile,
                                allow_direct,
                            )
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

pub struct VoiceManager;

impl VoiceManager {
    pub fn set_proxy_policy(mode: &gilvave_core::proxy::ProxyMode) {
        let next = match mode {
            gilvave_core::proxy::ProxyMode::Manual(m) => VoiceProxyPolicy {
                manual_proxy: true,
                strict: m.strict,
                server_host_override: m
                    .server_host_override
                    .as_ref()
                    .map(|h| h.as_str().to_string()),
            },
            _ => VoiceProxyPolicy::default(),
        };
        VOICE_PROXY_POLICY.with(|cell| {
            *cell.borrow_mut() = next;
        });
    }

    pub fn has_routable_proxy_turn_server() -> bool {
        if crate::utils::is_android_webview() {
            return false;
        }
        ICE_SERVERS.with(|cell| {
            cell.borrow().iter().any(|srv| {
                srv.urls
                    .iter()
                    .any(|url| gilvave_core::dto::voice::is_routable_proxy_turn_url(url))
            })
        })
    }

    pub fn needs_direct_media_confirmation() -> bool {
        let policy = VOICE_PROXY_POLICY.with(|c| c.borrow().clone());
        policy.manual_proxy && policy.strict && !Self::has_routable_proxy_turn_server()
    }

    pub fn will_use_direct_media_under_proxy() -> bool {
        let policy = VOICE_PROXY_POLICY.with(|c| c.borrow().clone());
        policy.manual_proxy && !Self::has_routable_proxy_turn_server()
    }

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
        Self::connect_with_direct_media_override(channel_id, voice_ctx, user_profile, false).await
    }

    pub async fn connect_allowing_direct_media(
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
    ) -> Result<(), String> {
        Self::connect_with_direct_media_override(channel_id, voice_ctx, user_profile, true).await
    }

    async fn connect_with_direct_media_override(
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
        allow_direct_media: bool,
    ) -> Result<(), String> {
        let tx = ensure_control_actor();
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.unbounded_send(VoiceControlCommand::Connect {
            channel_id,
            voice_ctx,
            user_profile,
            allow_direct_media,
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
}
