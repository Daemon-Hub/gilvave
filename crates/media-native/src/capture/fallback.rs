//! Compile-safe fallback stub for Linux and macOS (transparently delegates to `WebMediaBackend`).

use gilvave_core::dto::voice::{
    CaptureTargetInfo, MediaBackendCapability, NativeScreenStreamInfo, VideoStreamQuality,
    VoiceVideoTrackKind,
};

use super::{ActiveCaptureConfig, PlatformMediaBackend};
use crate::NativeMediaError;

pub struct FallbackWebBackend;

impl PlatformMediaBackend for FallbackWebBackend {
    fn capability(&self) -> MediaBackendCapability {
        MediaBackendCapability::FallbackWeb
    }

    fn list_capture_targets(&self) -> Result<Vec<CaptureTargetInfo>, NativeMediaError> {
        Ok(Vec::new())
    }

    fn start_screen_capture(
        &self,
        _config: ActiveCaptureConfig,
    ) -> Result<NativeScreenStreamInfo, NativeMediaError> {
        Err(NativeMediaError::UnsupportedPlatform)
    }

    fn stop_screen_capture(&self) {}

    fn update_stream_quality(
        &self,
        _track_kind: VoiceVideoTrackKind,
        _quality: VideoStreamQuality,
    ) -> Result<(), NativeMediaError> {
        Ok(())
    }

    fn set_muted(&self, _muted: bool) {}

    fn set_deafened(&self, _deafened: bool) {}
}
