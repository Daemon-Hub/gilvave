use wasm_bindgen::JsCast;
use web_sys::{MediaStreamTrack, RtcPeerConnection};

use gilvave_core::{
    dto::voice::{
        CameraFacing, VideoCodecPreference, VideoFpsPreset, VideoResolutionPreset,
        VideoStreamQuality, VoiceVideoTrackKind,
    },
    ids::{ChannelId, UserId},
};

use crate::{
    components::common::VoiceContext,
    voice::{native_bridge, native_stream_bridge},
};

use super::{
    ACTIVE_CALL, PENDING_REMOTE_VIDEO_TRACKS, VoiceManager,
    media_constraints::{read_track_device_id, read_video_track_settings, save_selected_camera_id},
};

impl VoiceManager {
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

    pub(super) async fn update_active_video_codec_inner(
        codec: VideoCodecPreference,
    ) -> Result<(), String> {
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

    pub(super) fn apply_codec_to_subscriber_track(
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

    pub(super) fn reapply_subscriber_track_codecs(subscriber_pc: &RtcPeerConnection) {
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
                .insert((user_id, track_kind), Clone::clone(track));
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

    pub(super) fn sync_web_track_capabilities(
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
}
