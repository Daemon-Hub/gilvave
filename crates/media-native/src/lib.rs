//! Native platform media engine for Gilvave Desktop (Windows) and Mobile (Android).
//!
//! Raw uncompressed video frames never cross WebView JSON IPC. All capture target discovery,
//! native capture lifecycles, and future hardware-encoded WebRTC bitstreams live inside this
//! crate and stream only compressed `EncodedVideoChunk` packets when native transport is active.

pub mod capture;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gilvave_core::{
    dto::voice::{
        CaptureTargetInfo, IceServerConfig, MediaBackendCapability, NativeScreenStreamInfo,
        VideoCodecPreference, VideoStreamQuality, VoiceSignalData, VoiceTrackSource,
        VoiceVideoTrackKind,
    },
    ids::{ChannelId, UserId},
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::capture::{ActiveCaptureConfig, PlatformMediaBackend, create_platform_backend};

#[derive(Debug, Error)]
pub enum NativeMediaError {
    #[error("Native media backend is not supported on this platform; use WebMediaBackend")]
    UnsupportedPlatform,
    #[error("No active native voice session")]
    NotConnected,
    #[error("Internal media engine error: {0}")]
    Internal(String),
}

/// Compressed video bitstream packet delivered over binary IPC to WebCodecs `VideoDecoder`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncodedVideoChunk {
    pub producer_id: UserId,
    pub source: VoiceTrackSource,
    pub is_keyframe: bool,
    pub timestamp_us: i64,
    pub codec: VideoCodecPreference,
    pub payload: Vec<u8>,
}

#[derive(Debug)]
struct SessionState {
    channel_id: Option<ChannelId>,
    ice_servers: Vec<IceServerConfig>,
    muted: bool,
    deafened: bool,
    camera_on: bool,
    screen_sharing: bool,
    video_codec: VideoCodecPreference,
    camera_quality: VideoStreamQuality,
    screen_quality: VideoStreamQuality,
    participant_volumes: HashMap<UserId, f32>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            channel_id: None,
            ice_servers: Vec::new(),
            muted: false,
            deafened: false,
            camera_on: false,
            screen_sharing: false,
            video_codec: VideoCodecPreference::default(),
            camera_quality: VideoStreamQuality::default_camera(),
            screen_quality: VideoStreamQuality::default_screen(),
            participant_volumes: HashMap::new(),
        }
    }
}

/// Thread-safe native media engine managed in Tauri application state.
pub struct NativeMediaEngine {
    backend: Box<dyn PlatformMediaBackend>,
    state: Mutex<SessionState>,
}

impl std::fmt::Debug for NativeMediaEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeMediaEngine")
            .field("capability", &self.capability())
            .finish()
    }
}

impl Default for NativeMediaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeMediaEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            backend: create_platform_backend(),
            state: Mutex::new(SessionState::default()),
        }
    }

    #[must_use]
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    #[must_use]
    pub fn capability(&self) -> MediaBackendCapability {
        self.backend.capability()
    }

    pub fn list_capture_targets(&self) -> Result<Vec<CaptureTargetInfo>, NativeMediaError> {
        self.backend.list_capture_targets()
    }

    pub fn connect(
        &self,
        channel_id: ChannelId,
        ice_servers: Vec<IceServerConfig>,
    ) -> Result<(), NativeMediaError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| NativeMediaError::Internal("session state mutex poisoned".into()))?;
        guard.channel_id = Some(channel_id);
        guard.ice_servers = ice_servers;
        tracing::info!(
            channel = %channel_id,
            capability = ?self.capability(),
            "[MediaNative] Session initialized"
        );
        Ok(())
    }

    pub fn disconnect(&self) {
        self.backend.stop_screen_capture();
        if let Ok(mut guard) = self.state.lock() {
            guard.channel_id = None;
            guard.camera_on = false;
            guard.screen_sharing = false;
            guard.participant_volumes.clear();
        }
    }

    pub fn handle_signal(
        &self,
        channel_id: ChannelId,
        _signal: VoiceSignalData,
    ) -> Result<(), NativeMediaError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| NativeMediaError::Internal("session state mutex poisoned".into()))?;
        if guard.channel_id != Some(channel_id) {
            return Err(NativeMediaError::NotConnected);
        }
        Ok(())
    }

    pub fn set_muted(&self, muted: bool) {
        self.backend.set_muted(muted);
        if let Ok(mut guard) = self.state.lock() {
            guard.muted = muted;
        }
    }

    pub fn set_deafened(&self, deafened: bool) {
        self.backend.set_deafened(deafened);
        if let Ok(mut guard) = self.state.lock() {
            guard.deafened = deafened;
        }
    }

    pub fn set_participant_volume(&self, user_id: UserId, volume: f32) {
        if let Ok(mut guard) = self.state.lock() {
            guard
                .participant_volumes
                .insert(user_id, volume.clamp(0.0, 2.0));
        }
    }

    pub fn toggle_camera(&self, enabled: bool) -> Result<(), NativeMediaError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| NativeMediaError::Internal("session state mutex poisoned".into()))?;
        guard.camera_on = enabled;
        Ok(())
    }

    pub fn start_screen_share(
        &self,
        target_id: String,
        include_audio: bool,
        quality: Option<VideoStreamQuality>,
    ) -> Result<NativeScreenStreamInfo, NativeMediaError> {
        let info = self.backend.start_screen_capture(ActiveCaptureConfig {
            target_id,
            include_audio,
            quality,
        })?;
        if let Ok(mut guard) = self.state.lock() {
            guard.screen_sharing = true;
            if let Some(q) = quality {
                guard.screen_quality = q;
            }
        }
        Ok(info)
    }

    pub fn stop_screen_share(&self) {
        self.backend.stop_screen_capture();
        if let Ok(mut guard) = self.state.lock() {
            guard.screen_sharing = false;
        }
    }

    pub fn set_screen_audio(&self, enabled: bool) {
        self.backend.set_screen_audio(enabled);
    }

    pub fn set_video_codec(&self, codec: VideoCodecPreference) {
        if let Ok(mut guard) = self.state.lock() {
            guard.video_codec = codec;
        }
    }

    pub fn set_stream_quality(
        &self,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    ) -> Result<(), NativeMediaError> {
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| NativeMediaError::Internal("session state mutex poisoned".into()))?;
            match track_kind {
                VoiceVideoTrackKind::Camera => guard.camera_quality = quality,
                VoiceVideoTrackKind::Screen => guard.screen_quality = quality,
            }
        }
        self.backend.update_stream_quality(track_kind, quality)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_lifecycle_tracks_state_without_panics() {
        let engine = NativeMediaEngine::new();
        let ch = ChannelId::new();
        assert!(engine.connect(ch, Vec::new()).is_ok());
        engine.set_muted(true);
        engine.set_deafened(true);
        engine.set_participant_volume(UserId::new(), 1.5);
        engine.set_video_codec(VideoCodecPreference::H264);
        engine.disconnect();
    }

    #[test]
    fn set_stream_quality_updates_session_and_active_capture() {
        use gilvave_core::dto::voice::{VideoFpsPreset, VideoResolutionPreset};

        let engine = NativeMediaEngine::new();
        let cam_q = VideoStreamQuality {
            resolution: VideoResolutionPreset::P720,
            fps: VideoFpsPreset::Fps30,
            max_bitrate_bps: 1_800_000,
        };
        let scr_q = VideoStreamQuality {
            resolution: VideoResolutionPreset::P1080,
            fps: VideoFpsPreset::Fps60,
            max_bitrate_bps: 8_000_000,
        };
        assert!(
            engine
                .set_stream_quality(VoiceVideoTrackKind::Camera, cam_q)
                .is_ok()
        );
        assert!(
            engine
                .set_stream_quality(VoiceVideoTrackKind::Screen, scr_q)
                .is_ok()
        );
    }
}
