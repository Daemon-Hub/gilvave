use std::ffi::c_void;
use std::ptr::{self, addr_of_mut};

use gilvave_core::dto::voice::{CaptureTargetInfo, CaptureTargetKind};
use windows_sys::Win32::{
    Foundation::{BOOL, HWND, LPARAM, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW},
    },
    System::Threading::GetCurrentProcessId,
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowPlacement, GetWindowRect,
        GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, SW_RESTORE, ShowWindowAsync, WINDOWPLACEMENT, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    },
};

use crate::NativeMediaError;

use super::SendableCaptureTarget;
use super::thumbnails::{capture_monitor_thumbnail, capture_window_thumbnail};

const MONITORINFOF_PRIMARY: u32 = 1;
const MAX_WINDOW_THUMBNAILS: usize = 24;

#[allow(unsafe_code)]
pub(super) fn resolve_capture_target(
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
pub(super) fn enumerate_monitors() -> Vec<CaptureTargetInfo> {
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
pub(super) fn enumerate_windows() -> Vec<CaptureTargetInfo> {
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
