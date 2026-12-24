//! Tier-1 Windows native media backend (`Windows.Graphics.Capture`, WASAPI Loopback, OpenH264).

mod enumerate;
mod thumbnails;

use std::ffi::c_void;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use gilvave_core::dto::voice::{
    CaptureTargetInfo, MediaBackendCapability, NativeScreenStreamInfo, VideoStreamQuality,
    VoiceVideoTrackKind,
};
use openh264::{
    OpenH264API, Timestamp,
    encoder::{
        BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
        Profile, RateControlMode, SpsPpsStrategy, UsageType,
    },
};
use windows_capture::{
    capture::{CaptureControl, Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    monitor::Monitor,
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    },
    window::Window,
};

use super::{
    ActiveCaptureConfig, PlatformMediaBackend,
    stream_server::{
        END_REASON_TARGET_CLOSED, NativeStreamServerHandle, StreamServerSenders,
        encode_video_packet,
    },
    wasapi_loopback::WasapiLoopbackGuard,
    yuv::{ReusableI420Buffer, compute_target_dimensions},
};
use crate::NativeMediaError;
use enumerate::{enumerate_monitors, enumerate_windows, resolve_capture_target};

pub struct WindowsMediaBackend {
    muted: AtomicBool,
    deafened: AtomicBool,
    active_session: Mutex<Option<ActiveWindowsSession>>,
}

struct ActiveWindowsSession {
    stop_flag: Arc<AtomicBool>,
    capture_control: Option<CaptureControl<WgcCaptureHandler, String>>,
    wasapi: Option<WasapiLoopbackGuard>,
    stream_server: NativeStreamServerHandle,
    shared_quality: Arc<Mutex<VideoStreamQuality>>,
    quality_dirty: Arc<AtomicBool>,
    force_keyframe: Arc<AtomicBool>,
    audio_enabled: Arc<AtomicBool>,
}

impl ActiveWindowsSession {
    fn shutdown(mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(control) = self.capture_control.take() {
            let _ = control.stop();
        }
        if let Some(mut wasapi) = self.wasapi.take() {
            wasapi.stop();
        }
        self.stream_server.stop();
    }
}

impl WindowsMediaBackend {
    #[must_use]
    pub fn new() -> Self {
        Self {
            muted: AtomicBool::new(false),
            deafened: AtomicBool::new(false),
            active_session: Mutex::new(None),
        }
    }
}

impl Default for WindowsMediaBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for WindowsMediaBackend {
    fn drop(&mut self) {
        self.stop_screen_capture();
    }
}

impl PlatformMediaBackend for WindowsMediaBackend {
    fn capability(&self) -> MediaBackendCapability {
        MediaBackendCapability::NativeScreenCapture
    }

    fn list_capture_targets(&self) -> Result<Vec<CaptureTargetInfo>, NativeMediaError> {
        let mut targets = enumerate_monitors();
        targets.extend(enumerate_windows());
        Ok(targets)
    }

    fn start_screen_capture(
        &self,
        config: ActiveCaptureConfig,
    ) -> Result<NativeScreenStreamInfo, NativeMediaError> {
        // Stop any existing session before starting a new one without holding the lock across join.
        let prev = self
            .active_session
            .lock()
            .map_err(|_| NativeMediaError::Internal("Windows capture mutex poisoned".into()))?
            .take();
        if let Some(old_session) = prev {
            old_session.shutdown();
        }

        let (target, src_w, src_h, app_pid) = resolve_capture_target(&config.target_id)?;
        let quality = config
            .quality
            .unwrap_or_else(VideoStreamQuality::default_screen);
        let (out_w, out_h) = compute_target_dimensions(src_w, src_h, quality.resolution);
        let fps = quality.fps.as_u16().max(1);

        let stream_server = NativeStreamServerHandle::start()?;
        let start_instant = Instant::now();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let shared_quality = Arc::new(Mutex::new(quality));
        let quality_dirty = Arc::new(AtomicBool::new(false));
        let force_keyframe = Arc::clone(&stream_server.senders.force_keyframe);
        let audio_enabled = Arc::new(AtomicBool::new(config.include_audio));

        let wasapi = match WasapiLoopbackGuard::start(
            app_pid,
            Arc::clone(&audio_enabled),
            stream_server.senders.audio_tx.clone(),
            start_instant,
        ) {
            Ok(guard) => Some(guard),
            Err(err) => {
                tracing::warn!(%err, "[MediaNative/Windows] WASAPI Process Loopback disabled for this session");
                None
            }
        };
        let has_audio = wasapi.is_some();

        let flags = WgcHandlerFlags {
            stop_flag: Arc::clone(&stop_flag),
            senders: stream_server.senders.clone(),
            shared_quality: Arc::clone(&shared_quality),
            quality_dirty: Arc::clone(&quality_dirty),
            start_instant,
        };
        let settings = Settings::new(
            target,
            CursorCaptureSettings::Default,
            DrawBorderSettings::Default,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            flags,
        );

        let capture_control = match WgcCaptureHandler::start_free_threaded(settings) {
            Ok(control) => control,
            Err(err) => {
                stop_flag.store(true, Ordering::Release);
                drop(wasapi);
                drop(stream_server);
                return Err(NativeMediaError::Internal(format!(
                    "Windows.Graphics.Capture start failed: {err}"
                )));
            }
        };

        let ws_port = stream_server.ws_port;
        let auth_token = stream_server.auth_token.clone();

        let session = ActiveWindowsSession {
            stop_flag,
            capture_control: Some(capture_control),
            wasapi,
            stream_server,
            shared_quality,
            quality_dirty,
            force_keyframe,
            audio_enabled,
        };

        {
            let mut guard = self
                .active_session
                .lock()
                .map_err(|_| NativeMediaError::Internal("Windows capture mutex poisoned".into()))?;
            *guard = Some(session);
        }

        tracing::info!(
            target_id = %config.target_id,
            width = out_w,
            height = out_h,
            fps,
            has_audio,
            ws_port,
            "[MediaNative/Windows] Started WGC + OpenH264 native capture session"
        );

        Ok(NativeScreenStreamInfo {
            ws_port,
            auth_token,
            width: out_w,
            height: out_h,
            fps,
            has_audio,
        })
    }

    fn stop_screen_capture(&self) {
        let taken = self
            .active_session
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(session) = taken {
            tracing::info!("[MediaNative/Windows] Stopping active native capture session");
            session.shutdown();
        }
    }

    fn set_screen_audio(&self, enabled: bool) {
        if let Ok(guard) = self.active_session.lock()
            && let Some(ref session) = *guard
        {
            session.audio_enabled.store(enabled, Ordering::Release);
        }
    }

    fn update_stream_quality(
        &self,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    ) -> Result<(), NativeMediaError> {
        if track_kind == VoiceVideoTrackKind::Screen
            && let Ok(guard) = self.active_session.lock()
            && let Some(ref session) = *guard
        {
            if let Ok(mut q) = session.shared_quality.lock() {
                *q = quality;
            }
            session.quality_dirty.store(true, Ordering::Release);
            session.force_keyframe.store(true, Ordering::Release);
        }
        tracing::info!(
            ?track_kind,
            resolution = quality.resolution.label(),
            fps = quality.fps.as_u16(),
            max_bitrate_bps = quality.max_bitrate_bps,
            "[MediaNative/Windows] Updated live stream quality preset"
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

#[derive(Clone, Copy)]
pub(super) enum SendableCaptureTarget {
    MonitorRaw(usize),
    WindowRaw(usize),
}

impl TryInto<GraphicsCaptureItemType> for SendableCaptureTarget {
    type Error = String;

    fn try_into(self) -> Result<GraphicsCaptureItemType, Self::Error> {
        match self {
            Self::MonitorRaw(raw) => Monitor::from_raw_hmonitor(raw as *mut c_void)
                .try_into()
                .map_err(|err| format!("Monitor capture item creation failed: {err}")),
            Self::WindowRaw(raw) => Window::from_raw_hwnd(raw as *mut c_void)
                .try_into()
                .map_err(|err| format!("Window capture item creation failed: {err}")),
        }
    }
}

struct WgcHandlerFlags {
    stop_flag: Arc<AtomicBool>,
    senders: StreamServerSenders,
    shared_quality: Arc<Mutex<VideoStreamQuality>>,
    quality_dirty: Arc<AtomicBool>,
    start_instant: Instant,
}

struct WgcCaptureHandler {
    flags: WgcHandlerFlags,
    i420: ReusableI420Buffer,
    encoder: Option<Encoder>,
    encoder_dims: Option<(u32, u32)>,
    last_encoded_at: Option<Instant>,
}

impl GraphicsCaptureApiHandler for WgcCaptureHandler {
    type Flags = WgcHandlerFlags;
    type Error = String;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self {
            flags: ctx.flags,
            i420: ReusableI420Buffer::new(),
            encoder: None,
            encoder_dims: None,
            last_encoded_at: None,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.flags.stop_flag.load(Ordering::Acquire) {
            capture_control.stop();
            return Ok(());
        }

        let quality = self
            .flags
            .shared_quality
            .lock()
            .map(|q| *q)
            .unwrap_or_else(|_| VideoStreamQuality::default_screen());
        let fps = quality.fps.as_u16().max(1);
        let min_frame_us = (1_000_000u64 / u64::from(fps)) * 90 / 100;
        let now = Instant::now();
        if let Some(prev) = self.last_encoded_at
            && now.duration_since(prev).as_micros() < u128::from(min_frame_us)
        {
            return Ok(());
        }

        let src_w = frame.width();
        let src_h = frame.height();
        if src_w < 16 || src_h < 16 {
            return Ok(());
        }

        let (dst_w, dst_h) = compute_target_dimensions(src_w, src_h, quality.resolution);
        let mut fb = frame
            .buffer()
            .map_err(|e| format!("WGC buffer error: {e}"))?;
        let row_pitch = fb.row_pitch() as usize;
        let raw_bgra = fb.as_raw_buffer();
        if !self
            .i420
            .convert_bgra_scaled(raw_bgra, src_w, src_h, row_pitch, dst_w, dst_h)
        {
            return Ok(());
        }
        drop(fb);

        let needs_reinit = self.encoder.is_none()
            || self.encoder_dims != Some((dst_w, dst_h))
            || self.flags.quality_dirty.swap(false, Ordering::AcqRel);
        if needs_reinit {
            self.encoder = Some(build_openh264_encoder(quality)?);
            self.encoder_dims = Some((dst_w, dst_h));
            self.flags
                .senders
                .force_keyframe
                .store(true, Ordering::Release);
        }

        let Some(encoder) = self.encoder.as_mut() else {
            return Ok(());
        };
        if self
            .flags
            .senders
            .force_keyframe
            .swap(false, Ordering::AcqRel)
        {
            encoder.force_intra_frame();
        }

        let elapsed = now.duration_since(self.flags.start_instant);
        let ts_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        let ts_us = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);

        let bitstream = encoder
            .encode_at(&self.i420, Timestamp::from_millis(ts_ms))
            .map_err(|err| format!("OpenH264 encode failed: {err}"))?;
        let frame_type = bitstream.frame_type();
        if matches!(frame_type, FrameType::Skip | FrameType::Invalid) {
            return Ok(());
        }
        let is_keyframe = matches!(frame_type, FrameType::IDR | FrameType::I);
        let annex_b = bitstream.to_vec();
        if annex_b.is_empty() {
            return Ok(());
        }

        let packet = encode_video_packet(
            is_keyframe,
            u16::try_from(dst_w).unwrap_or(u16::MAX),
            u16::try_from(dst_h).unwrap_or(u16::MAX),
            ts_us,
            &annex_b,
        );
        if is_keyframe && let Ok(mut guard) = self.flags.senders.latest_keyframe.lock() {
            *guard = Some(packet.clone());
        }
        self.last_encoded_at = Some(now);
        if let Err(tokio::sync::mpsc::error::TrySendError::Full(_)) =
            self.flags.senders.video_tx.try_send(packet)
        {
            self.flags
                .senders
                .force_keyframe
                .store(true, Ordering::Release);
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        let _ = self
            .flags
            .senders
            .control_tx
            .try_send(END_REASON_TARGET_CLOSED);
        Ok(())
    }
}

fn build_openh264_encoder(quality: VideoStreamQuality) -> Result<Encoder, String> {
    let fps = quality.fps.as_u16().max(1);
    let bitrate_bps = quality.max_bitrate_bps.clamp(500_000, 12_000_000);
    let config = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(bitrate_bps))
        .max_frame_rate(FrameRate::from_hz(f32::from(fps)))
        .profile(Profile::Baseline)
        .sps_pps_strategy(SpsPpsStrategy::ConstantId)
        .complexity(Complexity::Low)
        .intra_frame_period(IntraFramePeriod::from_num_frames(u32::from(fps) * 2))
        .skip_frames(false)
        .num_threads(0);

    Encoder::with_api_config(OpenH264API::from_source(), config)
        .map_err(|err| format!("OpenH264 init failed: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_backend_enumerates_without_panicking() {
        let backend = WindowsMediaBackend::new();
        assert_eq!(
            backend.capability(),
            MediaBackendCapability::NativeScreenCapture
        );
        let targets = backend.list_capture_targets();
        assert!(targets.is_ok());
    }

    #[test]
    fn reject_invalid_capture_target_ids() {
        let backend = WindowsMediaBackend::new();
        let res = backend.start_screen_capture(ActiveCaptureConfig {
            target_id: "monitor:0".to_string(),
            include_audio: false,
            quality: None,
        });
        assert!(res.is_err());
    }
}
