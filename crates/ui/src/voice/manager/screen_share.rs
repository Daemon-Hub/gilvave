use std::rc::Rc;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{MediaStream, MediaStreamTrack};

use gilvave_core::dto::voice::{VideoStreamQuality, VoiceVideoTrackKind};

use crate::{
    components::common::VoiceContext,
    gateway::service::WsService,
    voice::{native_bridge, native_stream_bridge::NativeScreenStreamHandle},
};

use super::{
    ACTIVE_CALL, SCREEN_AUDIO_OPUS_MAX_BITRATE_BPS, ScreenEndedClosure, VoiceManager,
    get_active_call_cell,
    media_constraints::{
        apply_content_hint, apply_sender_max_bitrate, apply_video_sender_parameters,
        build_display_constraints, read_video_track_settings,
    },
};

impl VoiceManager {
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
            let ended_stream = Clone::clone(&stream);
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

    pub(super) async fn start_screen_share_inner(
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
        Self::bind_screen_ended_handler(&track, Clone::clone(&stream), &on_ended_cell, voice_ctx);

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
        *scr_stream_cell.borrow_mut() = Some(Clone::clone(&stream));
        *scr_sender_cell.borrow_mut() = Some(sender);
        *scr_audio_sender_cell.borrow_mut() = screen_audio_sender;

        voice_ctx.is_screen_sharing.set(true);
        voice_ctx
            .local_screen_stream
            .set(Some(Clone::clone(&stream)));
        let initial_stats = read_video_track_settings(&track).or(native_stats);
        voice_ctx.actual_screen_stats.set(initial_stats);
        if !is_native_capture && initial_stats.is_none() {
            let track_for_stats = track;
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

    pub(super) async fn set_screen_audio_inner(
        voice_ctx: VoiceContext,
        enabled: bool,
    ) -> Result<(), String> {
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
                Clone::clone(&existing_stream),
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

    pub(super) async fn stop_screen_share_inner(voice_ctx: VoiceContext) -> Result<(), String> {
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
}
