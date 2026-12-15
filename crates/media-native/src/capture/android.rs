//! Tier-1 Android native media backend (Oboe/AAudio, Camera2, MediaProjection Foreground Service).

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use gilvave_core::dto::voice::{
    CaptureTargetInfo, CaptureTargetKind, MediaBackendCapability, NativeScreenStreamInfo,
    VideoStreamQuality, VoiceVideoTrackKind,
};

use super::{ActiveCaptureConfig, PlatformMediaBackend};
use crate::NativeMediaError;

pub struct AndroidMediaBackend {
    muted: AtomicBool,
    deafened: AtomicBool,
    active_capture: Mutex<Option<ActiveCaptureConfig>>,
}

impl AndroidMediaBackend {
    #[must_use]
    pub fn new() -> Self {
        Self {
            muted: AtomicBool::new(false),
            deafened: AtomicBool::new(false),
            active_capture: Mutex::new(None),
        }
    }
}

impl Default for AndroidMediaBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformMediaBackend for AndroidMediaBackend {
    fn capability(&self) -> MediaBackendCapability {
        MediaBackendCapability::NativeScreenCapture
    }

    fn list_capture_targets(&self) -> Result<Vec<CaptureTargetInfo>, NativeMediaError> {
        Ok(vec![CaptureTargetInfo {
            id: "android:screen".to_string(),
            kind: CaptureTargetKind::Monitor,
            title: "Экран устройства (MediaProjection)".to_string(),
            width: 0,
            height: 0,
            app_pid: None,
            thumbnail_data_url: None,
        }])
    }

    fn start_screen_capture(
        &self,
        _config: ActiveCaptureConfig,
    ) -> Result<NativeScreenStreamInfo, NativeMediaError> {
        Err(NativeMediaError::UnsupportedPlatform)
    }

    fn stop_screen_capture(&self) {
        if let Ok(mut guard) = self.active_capture.lock() {
            guard.take();
        }
    }

    fn update_stream_quality(
        &self,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    ) -> Result<(), NativeMediaError> {
        if track_kind == VoiceVideoTrackKind::Screen
            && let Ok(mut guard) = self.active_capture.lock()
            && let Some(ref mut cfg) = *guard
        {
            cfg.quality = Some(quality);
        }
        tracing::info!(
            ?track_kind,
            resolution = quality.resolution.label(),
            fps = quality.fps.as_u16(),
            max_bitrate_bps = quality.max_bitrate_bps,
            "[MediaNative/Android] Updated live stream quality preset"
        );
        Ok(())
    }

    fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    fn set_deafened(&self, deafened: bool) {
        self.deafened.store(deafened, Ordering::Relaxed);
    }
}
