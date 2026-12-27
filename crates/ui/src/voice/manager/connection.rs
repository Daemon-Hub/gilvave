use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{
    AudioContext, HtmlAudioElement, MediaStream, MediaStreamTrack, RtcPeerConnection,
    RtcPeerConnectionIceEvent, RtcPeerConnectionState, RtcTrackEvent,
};

use gilvave_core::{
    dto::voice::{
        MediaBackendCapability, SubscribedTrackMeta, VoiceSessionType, VoiceSignalData,
        VoiceTrackSource, VoiceVideoTrackKind,
    },
    ids::{ChannelId, UserId},
};

use crate::{
    components::common::{UserProfileContext, VoiceConnectionStatus, VoiceContext},
    gateway::service::WsService,
    voice::{native_bridge, vad::VadController},
};

use super::{
    ALLOW_DIRECT_MEDIA_FOR_CALL, ActiveCall, CONNECT_GENERATION, ICE_SERVERS,
    MIC_OPUS_MAX_BITRATE_BPS, MUTED_BY_DEAFEN, PENDING_REMOTE_VIDEO_TRACKS, RemoteAudioBinding,
    SESSION_EPOCH, USER_VOLUMES, VoiceControlCommand, VoiceManager, ensure_control_actor,
    get_active_call_cell,
    media_constraints::{
        apply_sender_max_bitrate, build_audio_track_constraints, create_rtc_configuration,
        parse_prefixed_user_id,
    },
};

impl VoiceManager {
    pub(super) async fn connect_inner(
        channel_id: ChannelId,
        voice_ctx: VoiceContext,
        user_profile: UserProfileContext,
        allow_direct_media: bool,
    ) -> Result<(), String> {
        ALLOW_DIRECT_MEDIA_FOR_CALL.with(|c| c.set(allow_direct_media));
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
            RefCell<
                HashMap<
                    (UserId, VoiceVideoTrackKind),
                    gilvave_core::dto::voice::VideoCodecPreference,
                >,
            >,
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
                        // Defer removal past the current JS callback so dropping `_on_ended`
                        // inside `RemoteAudioBinding::drop` never panics wasm_bindgen.
                        let on_ended = Closure::<dyn Fn()>::new(move || {
                            let track_id_owned = track_id_for_end.clone();
                            let remote_audio = Rc::clone(&remote_audio_for_end);
                            let unidentified = Rc::clone(&unidentified_for_end);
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
                            // MediaStreamTrack.clone() creates a different browser track.
                            // Cleanup must detach onended from the exact object above.
                            track,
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
                            .insert((user_id, VoiceVideoTrackKind::Camera), Clone::clone(&track));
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
                            .insert((user_id, VoiceVideoTrackKind::Screen), Clone::clone(&track));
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

    pub(super) async fn disconnect_inner(voice_ctx: VoiceContext, user_id: Option<UserId>) {
        Self::disconnect_call_preserve_ui(voice_ctx, user_id, true).await;
    }

    pub(super) async fn disconnect_call_preserve_ui(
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
            call.publisher_pc.set_onicecandidate(None);
            call.publisher_pc.set_onconnectionstatechange(None);
            call.subscriber_pc.set_onicecandidate(None);
            call.subscriber_pc.set_onconnectionstatechange(None);
            call.subscriber_pc.set_ontrack(None);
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
            ALLOW_DIRECT_MEDIA_FOR_CALL.with(|c| c.set(false));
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
}
