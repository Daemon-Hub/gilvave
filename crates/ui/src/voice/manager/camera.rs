use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::{MediaStream, MediaStreamTrack};

use gilvave_core::dto::voice::VoiceVideoTrackKind;

use crate::{
    components::common::VoiceContext,
    gateway::service::WsService,
    voice::{
        native_bridge,
        native_stream_bridge::{self, NativeScreenStreamHandle},
    },
};

use super::{
    ACTIVE_CALL, ActiveCall, VoiceManager, get_active_call_cell,
    media_constraints::{
        apply_content_hint, apply_video_sender_parameters, apply_video_track_constraints,
        build_video_track_constraints, build_video_track_constraints_ex,
        clamp_camera_quality_for_context, read_video_track_settings, save_selected_camera_id,
        selected_camera_info,
    },
};

impl VoiceManager {
    pub(super) async fn toggle_camera_inner(voice_ctx: VoiceContext) -> Result<(), String> {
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
            *cam_stream_cell.borrow_mut() = Some(Clone::clone(&stream));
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

    pub(super) async fn switch_camera_inner(
        voice_ctx: VoiceContext,
        camera_id: String,
    ) -> Result<(), String> {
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

        if let Some(old_stream) = cam_stream_cell
            .borrow_mut()
            .replace(Clone::clone(&new_stream))
        {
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

    pub(super) fn stop_all_call_media_immediately(call: &ActiveCall, voice_ctx: VoiceContext) {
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

    pub(super) fn stop_media_stream_tracks(stream: &MediaStream) {
        for track in stream.get_tracks().iter() {
            let track: MediaStreamTrack = track.unchecked_into();
            track.set_onended(None);
            track.set_enabled(false);
            track.stop();
        }
    }
}
