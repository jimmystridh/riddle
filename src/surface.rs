//! Drawing surface abstraction: same drawing code renders into either the
//! qtfb RGB565 shared memory (in-xochitl backend) or Quill's discovered
//! RGB565/RGB32 vendor framebuffer (takeover backend). Colors are RGB565 u16
//! at the API; the surface converts on write.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixFmt {
    /// 2 bytes/px, little-endian RGB565.
    Rgb565,
    /// 4 bytes/px, QImage Format_RGB32: bytes B,G,R,0xFF.
    #[cfg(any(feature = "takeover", test))]
    Rgb32,
}

pub struct Surface {
    ptr: *mut u8,
    len: usize,
    w: usize,
    h: usize,
    stride: usize,
    fmt: PixFmt,
}

pub const WHITE: u16 = 0xFFFF;
pub const BLACK: u16 = 0x0000;
/// Old ink: how the diary writes its memories (a readable e-ink gray).
pub const FADED: u16 = 0x7BCF;

#[inline]
#[cfg(any(feature = "takeover", test))]
fn expand565(c: u16) -> (u8, u8, u8) {
    let r = ((c >> 11) & 0x1f) as u32;
    let g = ((c >> 5) & 0x3f) as u32;
    let b = (c & 0x1f) as u32;
    (
        ((r * 255 + 15) / 31) as u8,
        ((g * 255 + 31) / 63) as u8,
        ((b * 255 + 15) / 31) as u8,
    )
}

impl Surface {
    /// Build a drawing view over externally owned pixel storage.
    ///
    /// # Safety
    ///
    /// `ptr` must remain valid for reads and exclusive writes of `len` bytes
    /// for the lifetime of this value. `len` must not exceed `isize::MAX`, must
    /// cover `stride * h`, and each row must hold at least `w` pixels in `fmt`.
    pub unsafe fn from_raw_parts(
        ptr: *mut u8,
        len: usize,
        w: usize,
        h: usize,
        stride: usize,
        fmt: PixFmt,
    ) -> Self {
        Self {
            ptr,
            len,
            w,
            h,
            stride,
            fmt,
        }
    }

    pub fn screen(&self) -> crate::fb::Screen {
        crate::fb::Screen::new(self.w, self.h)
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    pub fn stride(&self) -> usize {
        self.stride
    }

    #[cfg(test)]
    pub fn format(&self) -> PixFmt {
        self.fmt
    }

    #[inline]
    fn buf(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    #[inline]
    fn buf_ref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    #[inline]
    pub fn put_px(&mut self, x: i32, y: i32, c: u16) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let (stride, fmt) = (self.stride, self.fmt);
        match fmt {
            PixFmt::Rgb565 => {
                let i = y as usize * stride + x as usize * 2;
                let b = self.buf();
                b[i] = (c & 0xff) as u8;
                b[i + 1] = (c >> 8) as u8;
            }
            #[cfg(any(feature = "takeover", test))]
            PixFmt::Rgb32 => {
                let (r, g, bl) = expand565(c);
                let i = y as usize * stride + x as usize * 4;
                let b = self.buf();
                b[i] = bl;
                b[i + 1] = g;
                b[i + 2] = r;
                b[i + 3] = 0xFF;
            }
        }
    }

    /// Luminance 0..255 — used by the PNG rasterizer and dissolve inkness test.
    #[inline]
    pub fn luma(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return 255;
        }
        let b = self.buf_ref();
        match self.fmt {
            PixFmt::Rgb565 => {
                let i = y as usize * self.stride + x as usize * 2;
                let px = (b[i] as u16) | ((b[i + 1] as u16) << 8);
                (((px >> 5) & 0x3f) as u32 * 255 / 63) as u8
            }
            #[cfg(any(feature = "takeover", test))]
            PixFmt::Rgb32 => {
                let i = y as usize * self.stride + x as usize * 4;
                // Green approximates luma well enough for mono ink.
                b[i + 1]
            }
        }
    }

    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: u16) {
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        for row in y..y1 {
            for col in x..x1 {
                self.put_px(col as i32, row as i32, c);
            }
        }
    }

    #[inline]
    fn bpp(&self) -> usize {
        match self.fmt {
            PixFmt::Rgb565 => 2,
            #[cfg(any(feature = "takeover", test))]
            PixFmt::Rgb32 => 4,
        }
    }

    /// Snapshot a rect's raw bytes (for save-under panels).
    pub fn copy_rect(&self, x: usize, y: usize, w: usize, h: usize) -> Vec<u8> {
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        let bpp = self.bpp();
        let b = self.buf_ref();
        let mut out = Vec::with_capacity((x1 - x) * (y1 - y) * bpp);
        for row in y..y1 {
            let s = row * self.stride + x * bpp;
            out.extend_from_slice(&b[s..s + (x1 - x) * bpp]);
        }
        out
    }

    /// Put back bytes captured by `copy_rect` with the same geometry.
    pub fn paste_rect(&mut self, x: usize, y: usize, w: usize, h: usize, data: &[u8]) {
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        let (bpp, stride) = (self.bpp(), self.stride);
        let row_len = (x1 - x) * bpp;
        let b = self.buf();
        for (i, row) in (y..y1).enumerate() {
            let s = row * stride + x * bpp;
            b[s..s + row_len].copy_from_slice(&data[i * row_len..(i + 1) * row_len]);
        }
    }

    pub fn stamp(&mut self, cx: i32, cy: i32, r: i32, c: u16) {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r * r {
                    self.put_px(cx + dx, cy + dy, c);
                }
            }
        }
    }

    pub fn brush_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, r: i32, c: u16) {
        let dx = (x1 - x0).abs();
        let dy = (y1 - y0).abs();
        let steps = dx.max(dy).max(1);
        for i in 0..=steps {
            let x = x0 + (x1 - x0) * i / steps;
            let y = y0 + (y1 - y0) * i / steps;
            self.stamp(x, y, r, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_view_exposes_read_only_layout_and_honors_stride() {
        let mut pixels = vec![0xFF; 24];
        let mut surface = unsafe {
            Surface::from_raw_parts(pixels.as_mut_ptr(), pixels.len(), 2, 2, 12, PixFmt::Rgb32)
        };

        assert_eq!(surface.screen(), crate::fb::Screen::new(2, 2));
        assert_eq!(surface.width(), 2);
        assert_eq!(surface.height(), 2);
        assert_eq!(surface.stride(), 12);
        assert_eq!(surface.format(), PixFmt::Rgb32);

        surface.put_px(1, 1, BLACK);
        assert_eq!(&pixels[16..20], &[0, 0, 0, 0xFF]);
        assert_eq!(&pixels[20..24], &[0xFF; 4]);
    }
}
