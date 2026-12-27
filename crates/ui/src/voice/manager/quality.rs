use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::{MediaStream, MediaStreamTrack};

use gilvave_core::dto::voice::{VideoCodecPreference, VideoStreamQuality, VoiceVideoTrackKind};

use crate::{
    components::common::VoiceContext,
    gateway::service::WsService,
    voice::{native_bridge, native_stream_bridge::NativeScreenStreamHandle},
};

use super::{
    ACTIVE_CALL, VoiceManager,
    media_constraints::{
        apply_content_hint, apply_video_sender_parameters, apply_video_track_constraints,
        build_video_track_constraints, clamp_camera_quality_for_context,
        crosses_h264_level_boundary, read_track_device_id, read_video_track_settings,
    },
};

impl VoiceManager {
    pub(super) async fn set_stream_quality_inner(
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
                            if let Some(old_stream) = cam_stream_cell
                                .borrow_mut()
                                .replace(Clone::clone(&new_stream))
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
}
