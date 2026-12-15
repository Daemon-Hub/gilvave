//! Fast BGRA-to-I420 scaling and reusable planar buffer for zero-allocation encoding.

use gilvave_core::dto::voice::VideoResolutionPreset;

/// Computes even OpenH264-compatible output dimensions without upscaling the source.
#[must_use]
pub fn compute_target_dimensions(
    src_w: u32,
    src_h: u32,
    preset: VideoResolutionPreset,
) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (16, 16);
    }

    let (max_w, max_h) = match preset.dimensions() {
        Some((w, h)) => {
            if src_h > src_w {
                (h, w)
            } else {
                (w, h)
            }
        }
        None => {
            if src_h > src_w {
                (2160, 3840)
            } else {
                (3840, 2160)
            }
        }
    };

    let (scaled_w, scaled_h) = if src_w <= max_w && src_h <= max_h {
        (src_w, src_h)
    } else {
        // Fit proportionally inside `max_w x max_h` without floating-point rounding drift.
        let by_width = u64::from(src_w) * u64::from(max_h);
        let by_height = u64::from(max_w) * u64::from(src_h);
        if by_width >= by_height {
            let h = ((u64::from(src_h) * u64::from(max_w)) / u64::from(src_w)) as u32;
            (max_w, h)
        } else {
            let w = ((u64::from(src_w) * u64::from(max_h)) / u64::from(src_h)) as u32;
            (w, max_h)
        }
    };

    let (cap_w, cap_h) = if scaled_h > scaled_w {
        (2160u32, 3840u32)
    } else {
        (3840u32, 2160u32)
    };

    let even_w = (scaled_w & !1).clamp(16, cap_w);
    let even_h = (scaled_h & !1).clamp(16, cap_h);
    (even_w, even_h)
}

/// Reusable planar I420 frame buffer whose allocations grow only on resolution increases.
#[derive(Debug, Default)]
pub struct ReusableI420Buffer {
    width: usize,
    height: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
    x_lut: Vec<usize>,
}

impl ReusableI420Buffer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn dimensions_u32(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    #[must_use]
    pub fn y_plane(&self) -> &[u8] {
        &self.y
    }

    #[must_use]
    pub fn u_plane(&self) -> &[u8] {
        &self.u
    }

    #[must_use]
    pub fn v_plane(&self) -> &[u8] {
        &self.v
    }

    /// Converts and nearest-scales a `Bgra8` buffer (respecting D3D11 `row_pitch`) into I420.
    ///
    /// Returns `false` if source dimensions are invalid or the slice is smaller than expected.
    pub fn convert_bgra_scaled(
        &mut self,
        bgra: &[u8],
        src_w: u32,
        src_h: u32,
        row_pitch: usize,
        dst_w: u32,
        dst_h: u32,
    ) -> bool {
        let dst_w = (dst_w as usize) & !1;
        let dst_h = (dst_h as usize) & !1;
        let src_w = src_w as usize;
        let src_h = src_h as usize;
        if src_w == 0 || src_h == 0 || dst_w < 2 || dst_h < 2 {
            return false;
        }
        let min_row_bytes = src_w.saturating_mul(4);
        if row_pitch < min_row_bytes {
            return false;
        }
        let required_len = (src_h - 1)
            .saturating_mul(row_pitch)
            .saturating_add(min_row_bytes);
        if bgra.len() < required_len {
            return false;
        }

        let y_len = dst_w.saturating_mul(dst_h);
        let uv_len = (dst_w / 2).saturating_mul(dst_h / 2);
        if self.y.len() != y_len {
            self.y.resize(y_len, 0);
        }
        if self.u.len() != uv_len {
            self.u.resize(uv_len, 128);
        }
        if self.v.len() != uv_len {
            self.v.resize(uv_len, 128);
        }
        if self.x_lut.len() != dst_w || self.width != dst_w {
            self.x_lut.resize(dst_w, 0);
        }
        self.width = dst_w;
        self.height = dst_h;

        for (dx, slot) in self.x_lut.iter_mut().enumerate() {
            let sx = (dx * src_w) / dst_w;
            *slot = sx * 4;
        }

        let uv_w = dst_w / 2;
        for dy_pair in 0..(dst_h / 2) {
            let dy0 = dy_pair * 2;
            let dy1 = dy0 + 1;
            let sy0 = (dy0 * src_h) / dst_h;
            let sy1 = (dy1 * src_h) / dst_h;
            let row0 = &bgra[(sy0 * row_pitch)..(sy0 * row_pitch + min_row_bytes)];
            let row1 = &bgra[(sy1 * row_pitch)..(sy1 * row_pitch + min_row_bytes)];

            let (y_row0, y_row1) = self.y[(dy0 * dst_w)..((dy1 + 1) * dst_w)].split_at_mut(dst_w);
            let u_row = &mut self.u[(dy_pair * uv_w)..((dy_pair + 1) * uv_w)];
            let v_row = &mut self.v[(dy_pair * uv_w)..((dy_pair + 1) * uv_w)];

            for uv_x in 0..uv_w {
                let dx0 = uv_x * 2;
                let dx1 = dx0 + 1;
                let px0 = self.x_lut[dx0];
                let px1 = self.x_lut[dx1];

                // Pixel (dx0, dy0)
                let b00 = i32::from(row0[px0]);
                let g00 = i32::from(row0[px0 + 1]);
                let r00 = i32::from(row0[px0 + 2]);
                y_row0[dx0] = (((66 * r00 + 129 * g00 + 25 * b00 + 128) >> 8) + 16) as u8;

                // Pixel (dx1, dy0)
                let b01 = i32::from(row0[px1]);
                let g01 = i32::from(row0[px1 + 1]);
                let r01 = i32::from(row0[px1 + 2]);
                y_row0[dx1] = (((66 * r01 + 129 * g01 + 25 * b01 + 128) >> 8) + 16) as u8;

                // Pixel (dx0, dy1)
                let b10 = i32::from(row1[px0]);
                let g10 = i32::from(row1[px0 + 1]);
                let r10 = i32::from(row1[px0 + 2]);
                y_row1[dx0] = (((66 * r10 + 129 * g10 + 25 * b10 + 128) >> 8) + 16) as u8;

                // Pixel (dx1, dy1)
                let b11 = i32::from(row1[px1]);
                let g11 = i32::from(row1[px1 + 1]);
                let r11 = i32::from(row1[px1 + 2]);
                y_row1[dx1] = (((66 * r11 + 129 * g11 + 25 * b11 + 128) >> 8) + 16) as u8;

                // 2x2 chroma average keeps crisp text edges relative to single-sample subsampling.
                let r_avg = (r00 + r01 + r10 + r11 + 2) >> 2;
                let g_avg = (g00 + g01 + g10 + g11 + 2) >> 2;
                let b_avg = (b00 + b01 + b10 + b11 + 2) >> 2;
                u_row[uv_x] = (((-38 * r_avg - 74 * g_avg + 112 * b_avg + 128) >> 8) + 128) as u8;
                v_row[uv_x] = (((112 * r_avg - 94 * g_avg - 18 * b_avg + 128) >> 8) + 128) as u8;
            }
        }
        true
    }
}

#[cfg(target_os = "windows")]
impl openh264::formats::YUVSource for ReusableI420Buffer {
    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn strides(&self) -> (usize, usize, usize) {
        (self.width, self.width / 2, self.width / 2)
    }

    fn y(&self) -> &[u8] {
        &self.y
    }

    fn u(&self) -> &[u8] {
        &self.u
    }

    fn v(&self) -> &[u8] {
        &self.v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_dimensions_preserves_aspect_and_never_upscales() {
        assert_eq!(
            compute_target_dimensions(1280, 720, VideoResolutionPreset::P1080),
            (1280, 720)
        );
        assert_eq!(
            compute_target_dimensions(2560, 1440, VideoResolutionPreset::P720),
            (1280, 720)
        );
        assert_eq!(
            compute_target_dimensions(1920, 1080, VideoResolutionPreset::P480),
            (852, 480)
        );
        assert_eq!(
            compute_target_dimensions(1921, 1081, VideoResolutionPreset::Source),
            (1920, 1080)
        );
        assert_eq!(
            compute_target_dimensions(5120, 2880, VideoResolutionPreset::Source),
            (3840, 2160)
        );
        assert_eq!(
            compute_target_dimensions(1080, 2400, VideoResolutionPreset::P1080),
            (864, 1920)
        );
    }

    #[test]
    fn bgra_conversion_respects_row_pitch_and_planes() {
        // 4x2 source with 4 bytes padding per row (row_pitch = 20).
        let src_w = 4u32;
        let src_h = 2u32;
        let row_pitch = 20usize;
        let mut bgra = vec![0u8; row_pitch * 2];
        // Fill first row pure green (B=0, G=255, R=0, A=255), second row pure white.
        for x in 0..4 {
            let off0 = x * 4;
            bgra[off0 + 1] = 255;
            bgra[off0 + 3] = 255;
            let off1 = row_pitch + x * 4;
            bgra[off1] = 255;
            bgra[off1 + 1] = 255;
            bgra[off1 + 2] = 255;
            bgra[off1 + 3] = 255;
        }
        let mut i420 = ReusableI420Buffer::new();
        assert!(i420.convert_bgra_scaled(&bgra, src_w, src_h, row_pitch, 4, 2));
        assert_eq!(i420.dimensions_u32(), (4, 2));
        assert_eq!(i420.y_plane().len(), 8);
        assert_eq!(i420.u_plane().len(), 2);
        assert_eq!(i420.v_plane().len(), 2);
        // White row (second row) must produce max Y (235 in studio swing).
        assert!(i420.y_plane()[4..8].iter().all(|&y| y >= 230));
    }
}
