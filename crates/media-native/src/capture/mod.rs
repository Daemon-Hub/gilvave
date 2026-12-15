//! Platform-adaptive native capture, audio DSP, and media transport backends.

use gilvave_core::dto::voice::{
    CaptureTargetInfo, MediaBackendCapability, NativeScreenStreamInfo, VideoStreamQuality,
    VoiceVideoTrackKind,
};

use crate::NativeMediaError;

pub mod yuv;

#[cfg(target_os = "windows")]
mod stream_server;

#[cfg(target_os = "windows")]
mod wasapi_loopback;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "android")]
mod android;

#[cfg(not(any(target_os = "windows", target_os = "android")))]
mod fallback;

#[derive(Debug, Clone)]
pub struct ActiveCaptureConfig {
    pub target_id: String,
    pub include_audio: bool,
    pub quality: Option<VideoStreamQuality>,
}

pub trait PlatformMediaBackend: Send + Sync {
    fn capability(&self) -> MediaBackendCapability;

    fn list_capture_targets(&self) -> Result<Vec<CaptureTargetInfo>, NativeMediaError>;

    fn start_screen_capture(
        &self,
        config: ActiveCaptureConfig,
    ) -> Result<NativeScreenStreamInfo, NativeMediaError>;

    fn stop_screen_capture(&self);

    fn set_screen_audio(&self, _enabled: bool) {}

    fn update_stream_quality(
        &self,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    ) -> Result<(), NativeMediaError>;

    fn set_muted(&self, muted: bool);

    fn set_deafened(&self, deafened: bool);
}

#[must_use]
pub fn create_platform_backend() -> Box<dyn PlatformMediaBackend> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsMediaBackend::new())
    }
    #[cfg(target_os = "android")]
    {
        Box::new(android::AndroidMediaBackend::new())
    }
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        Box::new(fallback::FallbackWebBackend)
    }
}
