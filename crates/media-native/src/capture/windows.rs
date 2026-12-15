//! Tier-1 Windows native media backend (`Windows.Graphics.Capture`, WASAPI Loopback, OpenH264).

use std::ffi::c_void;
use std::ptr::{self, addr_of_mut};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gilvave_core::dto::voice::{
    CaptureTargetInfo, CaptureTargetKind, MediaBackendCapability, NativeScreenStreamInfo,
    VideoStreamQuality, VoiceVideoTrackKind,
};
use jpeg_encoder::{ColorType, Encoder as JpegEncoder};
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
use windows_sys::Win32::{
    Foundation::{BOOL, HWND, LPARAM, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
            CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
            GetMonitorInfoW, HALFTONE, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO,
            MONITORINFOEXW, ReleaseDC, SRCCOPY, SelectObject, SetBrushOrgEx, SetStretchBltMode,
            StretchBlt,
        },
    },
    Storage::Xps::PrintWindow,
    System::Threading::GetCurrentProcessId,
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowPlacement, GetWindowRect,
        GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, PW_RENDERFULLCONTENT, SW_RESTORE, ShowWindowAsync, WINDOWPLACEMENT,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    },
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

const MONITORINFOF_PRIMARY: u32 = 1;
const THUMB_MAX_WIDTH: u32 = 320;
const THUMB_MAX_HEIGHT: u32 = 180;
const THUMB_JPEG_QUALITY: u8 = 75;
const MAX_WINDOW_THUMBNAILS: usize = 24;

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
enum SendableCaptureTarget {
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

#[allow(unsafe_code)]
fn resolve_capture_target(
    target_id: &str,
) -> Result<(SendableCaptureTarget, u32, u32, Option<u32>), NativeMediaError> {
    if let Some(raw_str) = target_id.strip_prefix("monitor:") {
        let raw: usize = raw_str
            .parse()
            .map_err(|_| NativeMediaError::Internal("Invalid monitor capture target ID".into()))?;
        if raw == 0 {
            return Err(NativeMediaError::Internal("Null monitor handle".into()));
        }
        let hmonitor = raw as *mut c_void as HMONITOR;
        let mut info = MONITORINFOEXW {
            monitorInfo: MONITORINFO {
                cbSize: u32::try_from(std::mem::size_of::<MONITORINFOEXW>()).unwrap_or(0),
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            },
            szDevice: [0u16; 32],
        };
        // SAFETY: `info.monitorInfo.cbSize` is initialized to the struct size; `GetMonitorInfoW` validates `hmonitor`.
        let ok = unsafe { GetMonitorInfoW(hmonitor, addr_of_mut!(info).cast()) };
        if ok == 0 {
            return Err(NativeMediaError::Internal(
                "Selected monitor is no longer available".into(),
            ));
        }
        let rect = info.monitorInfo.rcMonitor;
        let width = u32::try_from(rect.right - rect.left).unwrap_or(1920);
        let height = u32::try_from(rect.bottom - rect.top).unwrap_or(1080);
        return Ok((SendableCaptureTarget::MonitorRaw(raw), width, height, None));
    }

    if let Some(raw_str) = target_id.strip_prefix("window:") {
        let raw: usize = raw_str
            .parse()
            .map_err(|_| NativeMediaError::Internal("Invalid window capture target ID".into()))?;
        if raw == 0 {
            return Err(NativeMediaError::Internal("Null window handle".into()));
        }
        let hwnd = raw as *mut c_void as HWND;
        // SAFETY: `IsWindow` safely validates whether an integer HWND currently exists in the OS.
        if unsafe { IsWindow(hwnd) } == 0 {
            return Err(NativeMediaError::Internal(
                "Selected window is closed".into(),
            ));
        }
        // SAFETY: `hwnd` passed `IsWindow` check; restore if minimized so WGC gets live frames.
        let (width, height) = unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindowAsync(hwnd, SW_RESTORE);
                let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
                placement.length =
                    u32::try_from(std::mem::size_of::<WINDOWPLACEMENT>()).unwrap_or(0);
                if GetWindowPlacement(hwnd, &raw mut placement) != 0 {
                    let r = placement.rcNormalPosition;
                    (
                        u32::try_from(r.right - r.left).unwrap_or(1280),
                        u32::try_from(r.bottom - r.top).unwrap_or(720),
                    )
                } else {
                    (1280, 720)
                }
            } else {
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &raw mut rect) == 0 {
                    return Err(NativeMediaError::Internal(
                        "Failed to read window dimensions".into(),
                    ));
                }
                (
                    u32::try_from(rect.right - rect.left).unwrap_or(1280),
                    u32::try_from(rect.bottom - rect.top).unwrap_or(720),
                )
            }
        };
        let mut pid: u32 = 0;
        // SAFETY: `hwnd` is a valid OS handle and `pid` points to stack memory.
        unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) };
        return Ok((
            SendableCaptureTarget::WindowRaw(raw),
            width,
            height,
            (pid > 0).then_some(pid),
        ));
    }

    Err(NativeMediaError::Internal(format!(
        "Unsupported capture target ID: {target_id}"
    )))
}

#[allow(unsafe_code)]
fn enumerate_monitors() -> Vec<CaptureTargetInfo> {
    struct MonitorAcc {
        list: Vec<CaptureTargetInfo>,
        index: usize,
    }

    unsafe extern "system" fn monitor_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        if lparam == 0 {
            return 0;
        }
        // SAFETY: `lparam` is a valid mutable pointer to `MonitorAcc` passed synchronously
        // by `EnumDisplayMonitors` on the same thread and outlives this callback.
        let acc = unsafe { &mut *(lparam as *mut MonitorAcc) };

        let mut info = MONITORINFOEXW {
            monitorInfo: MONITORINFO {
                cbSize: u32::try_from(std::mem::size_of::<MONITORINFOEXW>()).unwrap_or(0),
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            },
            szDevice: [0u16; 32],
        };

        // SAFETY: `info` is properly initialized with `cbSize` matching `MONITORINFOEXW`.
        let ok = unsafe { GetMonitorInfoW(hmonitor, addr_of_mut!(info).cast()) };
        if ok != 0 {
            acc.index += 1;
            let rect = info.monitorInfo.rcMonitor;
            let width = u32::try_from(rect.right - rect.left).unwrap_or(0);
            let height = u32::try_from(rect.bottom - rect.top).unwrap_or(0);
            let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
            let label = if is_primary {
                format!("Экран {} (основной) {width}x{height}", acc.index)
            } else {
                format!("Экран {} {width}x{height}", acc.index)
            };
            let thumbnail_data_url = capture_monitor_thumbnail(&rect);
            acc.list.push(CaptureTargetInfo {
                id: format!("monitor:{}", hmonitor as usize),
                kind: CaptureTargetKind::Monitor,
                title: label,
                width,
                height,
                app_pid: None,
                thumbnail_data_url,
            });
        }
        1
    }

    let mut acc = MonitorAcc {
        list: Vec::new(),
        index: 0,
    };
    // SAFETY: `monitor_proc` does not unwind and `acc` lives on the stack for the duration
    // of the synchronous `EnumDisplayMonitors` call.
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(monitor_proc),
            addr_of_mut!(acc) as LPARAM,
        );
    }
    acc.list
}

#[allow(unsafe_code)]
fn enumerate_windows() -> Vec<CaptureTargetInfo> {
    struct WindowAcc {
        list: Vec<CaptureTargetInfo>,
        self_pid: u32,
        thumbs_captured: usize,
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if lparam == 0 {
            return 0;
        }
        // SAFETY: `lparam` points to stack-allocated `WindowAcc` for the synchronous
        // duration of `EnumWindows`.
        let acc = unsafe { &mut *(lparam as *mut WindowAcc) };

        // SAFETY: Read-only Win32 window queries on an OS-supplied `HWND`.
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)) != 0 {
                return 1;
            }

            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&raw mut cloaked).cast(),
                u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4),
            ) >= 0
                && cloaked != 0
            {
                return 1;
            }

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &raw mut pid);
            if pid == acc.self_pid {
                return 1;
            }

            let title_len = GetWindowTextLengthW(hwnd);
            if title_len <= 0 {
                return 1;
            }
            let buf_len = (title_len as usize).saturating_add(1).min(256);
            let mut buf = vec![0u16; buf_len];
            let written = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf_len as i32);
            if written <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&buf[..written as usize])
                .trim()
                .to_string();
            if title.is_empty() || title == "Program Manager" {
                return 1;
            }

            let is_minimized = IsIconic(hwnd) != 0;
            let (width, height) = if is_minimized {
                let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
                placement.length =
                    u32::try_from(std::mem::size_of::<WINDOWPLACEMENT>()).unwrap_or(0);
                if GetWindowPlacement(hwnd, &raw mut placement) == 0 {
                    return 1;
                }
                let norm = placement.rcNormalPosition;
                (
                    u32::try_from(norm.right - norm.left).unwrap_or(0),
                    u32::try_from(norm.bottom - norm.top).unwrap_or(0),
                )
            } else {
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &raw mut rect) == 0 {
                    return 1;
                }
                (
                    u32::try_from(rect.right - rect.left).unwrap_or(0),
                    u32::try_from(rect.bottom - rect.top).unwrap_or(0),
                )
            };
            if width < 120 || height < 80 {
                return 1;
            }

            let thumbnail_data_url = if !is_minimized && acc.thumbs_captured < MAX_WINDOW_THUMBNAILS
            {
                let thumb = capture_window_thumbnail(hwnd, width, height);
                if thumb.is_some() {
                    acc.thumbs_captured += 1;
                }
                thumb
            } else {
                None
            };

            acc.list.push(CaptureTargetInfo {
                id: format!("window:{}", hwnd as usize),
                kind: CaptureTargetKind::Window,
                title,
                width,
                height,
                app_pid: Some(pid),
                thumbnail_data_url,
            });
        }
        1
    }

    // SAFETY: `GetCurrentProcessId` takes no pointers and always succeeds.
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut acc = WindowAcc {
        list: Vec::new(),
        self_pid,
        thumbs_captured: 0,
    };
    // SAFETY: `window_proc` does not unwind and `acc` outlives the synchronous `EnumWindows` call.
    unsafe {
        EnumWindows(Some(window_proc), addr_of_mut!(acc) as LPARAM);
    }
    acc.list
}

#[allow(unsafe_code)]
struct ScreenDcGuard(HDC);

#[allow(unsafe_code)]
impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Releases the screen DC acquired via `GetDC(null)`.
            unsafe {
                ReleaseDC(ptr::null_mut(), self.0);
            }
        }
    }
}

#[allow(unsafe_code)]
struct MemDcGuard(HDC);

#[allow(unsafe_code)]
impl Drop for MemDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Deletes the memory DC created via `CreateCompatibleDC`.
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
}

#[allow(unsafe_code)]
struct DibGuard {
    dc: HDC,
    bitmap: HBITMAP,
    prev: HGDIOBJ,
}

#[allow(unsafe_code)]
impl Drop for DibGuard {
    fn drop(&mut self) {
        // SAFETY: Restores previous GDI bitmap before deleting our owned `HBITMAP`.
        unsafe {
            if !self.dc.is_null() && !self.prev.is_null() {
                SelectObject(self.dc, self.prev);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
    }
}

fn thumbnail_dimensions(src_w: u32, src_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT);
    }
    let scale = (f64::from(THUMB_MAX_WIDTH) / f64::from(src_w))
        .min(f64::from(THUMB_MAX_HEIGHT) / f64::from(src_h))
        .min(1.0);
    let w = (f64::from(src_w) * scale).round().max(16.0) as u32;
    let h = (f64::from(src_h) * scale).round().max(16.0) as u32;
    (w, h)
}

#[allow(unsafe_code)]
fn capture_monitor_thumbnail(rect: &RECT) -> Option<String> {
    let src_w = u32::try_from(rect.right - rect.left).ok()?;
    let src_h = u32::try_from(rect.bottom - rect.top).ok()?;
    if src_w < 16 || src_h < 16 {
        return None;
    }

    // SAFETY: Balanced GDI acquisition wrapped in RAII `Drop` guards.
    let screen_dc = ScreenDcGuard(unsafe { GetDC(ptr::null_mut()) });
    if screen_dc.0.is_null() {
        return None;
    }
    scale_dc_to_jpeg_data_url(
        screen_dc.0,
        rect.left,
        rect.top,
        i32::try_from(src_w).ok()?,
        i32::try_from(src_h).ok()?,
        src_w,
        src_h,
    )
}

#[allow(unsafe_code)]
fn capture_window_thumbnail(hwnd: HWND, src_w: u32, src_h: u32) -> Option<String> {
    if src_w < 16 || src_h < 16 {
        return None;
    }
    // SAFETY: Balanced GDI DC and bitmap allocation wrapped in RAII `Drop` guards.
    unsafe {
        let screen_dc = ScreenDcGuard(GetDC(ptr::null_mut()));
        if screen_dc.0.is_null() {
            return None;
        }
        let full_dc = MemDcGuard(CreateCompatibleDC(screen_dc.0));
        if full_dc.0.is_null() {
            return None;
        }
        let full_bmp = CreateCompatibleBitmap(
            screen_dc.0,
            i32::try_from(src_w).ok()?,
            i32::try_from(src_h).ok()?,
        );
        if full_bmp.is_null() {
            return None;
        }
        let prev = SelectObject(full_dc.0, full_bmp);
        let _bmp_guard = DibGuard {
            dc: full_dc.0,
            bitmap: full_bmp,
            prev,
        };

        if PrintWindow(hwnd, full_dc.0, PW_RENDERFULLCONTENT) == 0 {
            return None;
        }

        scale_dc_to_jpeg_data_url(
            full_dc.0,
            0,
            0,
            i32::try_from(src_w).ok()?,
            i32::try_from(src_h).ok()?,
            src_w,
            src_h,
        )
    }
}

#[allow(unsafe_code)]
fn scale_dc_to_jpeg_data_url(
    src_dc: HDC,
    src_x: i32,
    src_y: i32,
    src_w_i: i32,
    src_h_i: i32,
    src_w: u32,
    src_h: u32,
) -> Option<String> {
    let (dst_w, dst_h) = thumbnail_dimensions(src_w, src_h);
    let dst_w_i = i32::try_from(dst_w).ok()?;
    let dst_h_i = i32::try_from(dst_h).ok()?;

    // SAFETY: All GDI objects are owned locally and released before return via RAII guards.
    unsafe {
        let dst_dc = MemDcGuard(CreateCompatibleDC(src_dc));
        if dst_dc.0.is_null() {
            return None;
        }

        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).ok()?;
        bmi.bmiHeader.biWidth = dst_w_i;
        bmi.bmiHeader.biHeight = -dst_h_i; // Top-down DIB layout matches JPEG row order.
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits_ptr: *mut c_void = ptr::null_mut();
        let dib = CreateDIBSection(
            dst_dc.0,
            &raw const bmi,
            DIB_RGB_COLORS,
            &raw mut bits_ptr,
            ptr::null_mut(),
            0,
        );
        if dib.is_null() || bits_ptr.is_null() {
            if !dib.is_null() {
                DeleteObject(dib);
            }
            return None;
        }
        let prev = SelectObject(dst_dc.0, dib);
        let _dib_guard = DibGuard {
            dc: dst_dc.0,
            bitmap: dib,
            prev,
        };

        SetStretchBltMode(dst_dc.0, HALFTONE);
        SetBrushOrgEx(dst_dc.0, 0, 0, ptr::null_mut());

        if StretchBlt(
            dst_dc.0, 0, 0, dst_w_i, dst_h_i, src_dc, src_x, src_y, src_w_i, src_h_i, SRCCOPY,
        ) == 0
        {
            return None;
        }

        let byte_len = (dst_w as usize)
            .checked_mul(dst_h as usize)?
            .checked_mul(4)?;
        let bgra = std::slice::from_raw_parts(bits_ptr.cast::<u8>(), byte_len);

        let mut jpg = Vec::with_capacity(12 * 1024);
        let encoder = JpegEncoder::new(&mut jpg, THUMB_JPEG_QUALITY);
        encoder
            .encode(
                bgra,
                u16::try_from(dst_w).ok()?,
                u16::try_from(dst_h).ok()?,
                ColorType::Bgra,
            )
            .ok()?;

        Some(format!("data:image/jpeg;base64,{}", STANDARD.encode(&jpg)))
    }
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
