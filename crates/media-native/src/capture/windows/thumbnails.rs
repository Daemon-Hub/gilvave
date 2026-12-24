use std::ffi::c_void;
use std::ptr;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use jpeg_encoder::{ColorType, Encoder as JpegEncoder};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HALFTONE, HBITMAP, HDC,
        HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt,
    },
    Storage::Xps::PrintWindow,
    UI::WindowsAndMessaging::PW_RENDERFULLCONTENT,
};

const THUMB_MAX_WIDTH: u32 = 320;
const THUMB_MAX_HEIGHT: u32 = 180;
const THUMB_JPEG_QUALITY: u8 = 75;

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
pub(super) fn capture_monitor_thumbnail(rect: &RECT) -> Option<String> {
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
pub(super) fn capture_window_thumbnail(hwnd: HWND, src_w: u32, src_h: u32) -> Option<String> {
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
