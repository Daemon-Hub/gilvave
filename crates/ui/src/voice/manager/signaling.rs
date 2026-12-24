use futures_channel::oneshot;
use futures_util::future::{Either, select};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    MediaStream, RtcIceCandidateInit, RtcPeerConnection, RtcSdpType, RtcSessionDescriptionInit,
    RtcSignalingState,
};

use gilvave_core::{
    dto::voice::{PublishedTrackMeta, VoiceSessionType, VoiceSignalData, VoiceTrackSource},
    ids::ChannelId,
};

use crate::gateway::service::WsService;

use super::{
    ACTIVE_CALL, LAST_ICE_RESTART_MS, PUBLISHER_ANSWER_TIMEOUT_MS, VoiceManager,
    get_active_call_cell,
    media_constraints::{
        build_single_high_layer, get_sdp_from_js, read_video_track_settings,
        tune_screen_audio_opus_sdp,
    },
};

impl VoiceManager {
    pub(super) async fn handle_signal_inner(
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

    pub(super) async fn perform_ice_restart(channel_id: ChannelId) {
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

    pub(super) async fn renegotiate_publisher(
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

    pub(super) fn is_current_publisher(publisher_pc: &RtcPeerConnection) -> bool {
        ACTIVE_CALL.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|call| call.publisher_pc == *publisher_pc)
        })
    }
}
