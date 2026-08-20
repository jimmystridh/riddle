//! Display backends: qtfb (windowed, inside xochitl) and quill (takeover,
//! vendor engine, xochitl stopped). Selected at runtime: if QTFB_KEY is set
//! we're an AppLoad app; otherwise we assume takeover.

use crate::device::{Model, Profile};
use crate::pen::PenSample;
use crate::surface::{PixFmt, Surface};
use std::io;

/// Owns both the backend and its framebuffer view. Keeping these fields
/// inseparable prevents a `Surface` from outliving the mapping behind it.
pub struct OpenedDisplay {
    // Fields drop in declaration order, so the view goes before its owner.
    surface: Surface,
    controller: Display,
}

pub struct Display {
    backend: Backend,
    profile: Profile,
}

enum Backend {
    Qtfb(crate::qtfb::QtfbClient),
    #[cfg(feature = "takeover")]
    Quill,
}

#[cfg(any(feature = "takeover", test))]
mod quill_descriptor {
    use super::*;
    use crate::device::PenOrientation;
    use crate::fb::Screen;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct QuillSurface {
        pub(super) pixels: *mut u8,
        pub(super) width: i32,
        pub(super) height: i32,
        pub(super) stride: i32,
        pub(super) format: i32,
        pub(super) bytes_per_pixel: i32,
        pub(super) size: usize,
        pub(super) model: i32,
        pub(super) capabilities: u32,
        pub(super) pen_orientation: i32,
    }

    #[cfg(target_pointer_width = "32")]
    const _: [(); 40] = [(); std::mem::size_of::<QuillSurface>()];

    #[cfg(target_pointer_width = "64")]
    const _: [(); 56] = [(); std::mem::size_of::<QuillSurface>()];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct SurfaceLayout {
        pub(super) screen: Screen,
        pub(super) stride: usize,
        pub(super) size: usize,
        pub(super) format: PixFmt,
    }

    pub(super) fn validate_abi(version: u32, surface_size: usize) -> io::Result<()> {
        const ABI_VERSION: u32 = 1;
        let expected_size = std::mem::size_of::<QuillSurface>();
        if version != ABI_VERSION || surface_size != expected_size {
            return Err(io::Error::other(format!(
                "incompatible quill ABI: version {version}, surface size {surface_size}; expected version {ABI_VERSION}, size {expected_size}"
            )));
        }
        Ok(())
    }

    /// Validate the descriptor without dereferencing its vendor-owned pixel
    /// pointer. This remains unit-testable without linking Quill.
    pub(super) fn validate(raw: &QuillSurface) -> io::Result<(SurfaceLayout, Profile)> {
        if raw.pixels.is_null()
            || raw.width <= 0
            || raw.height <= 0
            || raw.stride <= 0
            || raw.bytes_per_pixel <= 0
        {
            return Err(io::Error::other("quill returned an invalid surface"));
        }

        let format = match (raw.format, raw.bytes_per_pixel) {
            (4, 4) => PixFmt::Rgb32,
            (7, 2) => PixFmt::Rgb565,
            (format, bytes) => {
                return Err(io::Error::other(format!(
                    "unsupported quill pixel format {format} ({bytes} bytes per pixel)"
                )));
            }
        };
        let screen = Screen::new(raw.width as usize, raw.height as usize);
        let stride = raw.stride as usize;
        let minimum_stride = screen
            .w
            .checked_mul(raw.bytes_per_pixel as usize)
            .ok_or_else(|| io::Error::other("quill surface stride overflow"))?;
        let expected_size = stride
            .checked_mul(screen.h)
            .ok_or_else(|| io::Error::other("quill surface size overflow"))?;
        if stride < minimum_stride
            || raw.size != expected_size
            || expected_size > isize::MAX as usize
        {
            return Err(io::Error::other(
                "quill returned an incoherent surface layout",
            ));
        }

        let model = match raw.model {
            0 => {
                return Err(io::Error::other(format!(
                    "quill has no device profile for {}x{}",
                    raw.width, raw.height
                )));
            }
            1 => Model::Remarkable2,
            2 => Model::PaperPro,
            model => return Err(io::Error::other(format!("unknown quill model {model}"))),
        };
        let pen_orientation = match raw.pen_orientation {
            -1 => {
                return Err(io::Error::other(format!(
                    "quill has no pen profile for {}x{}",
                    raw.width, raw.height
                )));
            }
            0 => PenOrientation::Direct,
            1 => PenOrientation::Rotate270,
            orientation => {
                return Err(io::Error::other(format!(
                    "unknown quill pen orientation {orientation}"
                )));
            }
        };

        let reported = Profile::reported(model, screen, pen_orientation, raw.capabilities & 1 != 0);
        let canonical = model.profile();
        if reported != canonical {
            return Err(io::Error::other(format!(
                "quill returned an incoherent {} device profile: {reported:?}",
                canonical.model().name()
            )));
        }

        Ok((
            SurfaceLayout {
                screen,
                stride,
                size: raw.size,
                format,
            },
            reported,
        ))
    }

    pub(super) unsafe fn make_surface(raw: QuillSurface) -> io::Result<(Surface, Profile)> {
        let (layout, profile) = validate(&raw)?;
        let surface = unsafe {
            Surface::from_raw_parts(
                raw.pixels,
                layout.size,
                layout.screen.w,
                layout.screen.h,
                layout.stride,
                layout.format,
            )
        };
        Ok((surface, profile))
    }
}

#[cfg(any(feature = "takeover", test))]
use quill_descriptor::QuillSurface;

#[cfg(feature = "takeover")]
mod quill_ffi {
    use super::QuillSurface;

    extern "C" {
        pub fn quill_abi_version() -> u32;
        pub fn quill_surface_size() -> usize;
        pub fn quill_init() -> i32;
        pub fn quill_get_surface(surface: *mut QuillSurface) -> i32;
        pub fn quill_swap(x: i32, y: i32, w: i32, h: i32, mode: i32, full: i32) -> libc::c_ulong;
        pub fn quill_swap_mono_fast(x: i32, y: i32, w: i32, h: i32) -> libc::c_ulong;
        pub fn quill_swap_mono_quality(x: i32, y: i32, w: i32, h: i32) -> libc::c_ulong;
        pub fn quill_process_events();
    }
}

#[cfg(feature = "takeover")]
#[derive(Clone, Copy)]
enum SwapKind {
    MonoFast,
    MonoQuality,
    FullRefresh(i32),
}

#[cfg(feature = "takeover")]
fn quill_swap(kind: SwapKind, x: i32, y: i32, w: i32, h: i32) -> io::Result<()> {
    let token = unsafe {
        let token = match kind {
            SwapKind::MonoFast => quill_ffi::quill_swap_mono_fast(x, y, w, h),
            SwapKind::MonoQuality => quill_ffi::quill_swap_mono_quality(x, y, w, h),
            SwapKind::FullRefresh(mode) => quill_ffi::quill_swap(x, y, w, h, mode, 1),
        };
        quill_ffi::quill_process_events();
        token
    };
    let operation = match kind {
        SwapKind::MonoFast => "fast partial update",
        SwapKind::MonoQuality => "quality update",
        SwapKind::FullRefresh(_) => "full refresh",
    };
    quill_swap_result(token, operation)
}

#[cfg(any(feature = "takeover", test))]
fn full_refresh_mode(profile: Profile) -> i32 {
    match profile.model() {
        Model::Remarkable2 => 3,
        Model::PaperPro => 4,
    }
}

impl OpenedDisplay {
    pub fn parts(&mut self) -> (&Display, &mut Surface) {
        debug_assert_eq!(self.controller.profile.screen(), self.surface.screen());
        (&self.controller, &mut self.surface)
    }
}

impl Display {
    pub fn open() -> io::Result<OpenedDisplay> {
        if let Ok(key) = std::env::var("QTFB_KEY") {
            let key: i32 = key.parse().map_err(io::Error::other)?;
            let profile = Model::PaperPro.profile();
            let screen = profile.screen();
            let mut client = crate::qtfb::QtfbClient::connect(
                key,
                crate::qtfb::FBFMT_RMPP_RGB565,
                screen.w,
                screen.h,
                2,
            )?;
            let _ = client.set_refresh_mode(crate::qtfb::REFRESH_MODE_UFAST);
            let buf = client.framebuffer();
            let (ptr, len) = (buf.as_mut_ptr(), buf.len());
            let surface = unsafe {
                Surface::from_raw_parts(ptr, len, screen.w, screen.h, screen.w * 2, PixFmt::Rgb565)
            };
            return Ok(OpenedDisplay {
                surface,
                controller: Display {
                    backend: Backend::Qtfb(client),
                    profile,
                },
            });
        }

        #[cfg(feature = "takeover")]
        {
            unsafe {
                quill_descriptor::validate_abi(
                    quill_ffi::quill_abi_version(),
                    quill_ffi::quill_surface_size(),
                )?;
                let init_result = quill_ffi::quill_init();
                if init_result != 0 {
                    return Err(io::Error::other(format!(
                        "quill_init failed ({init_result})"
                    )));
                }
                let mut raw: QuillSurface = std::mem::zeroed();
                if quill_ffi::quill_get_surface(&mut raw) != 0 {
                    return Err(io::Error::other("quill surface unavailable"));
                }
                let (surface, profile) = quill_descriptor::make_surface(raw)?;
                Ok(OpenedDisplay {
                    surface,
                    controller: Display {
                        backend: Backend::Quill,
                        profile,
                    },
                })
            }
        }
        #[cfg(not(feature = "takeover"))]
        Err(io::Error::other(
            "QTFB_KEY not set and this build has no takeover backend",
        ))
    }

    /// Push a region to the panel. Interactive partial failures are logged but
    /// do not tear down the diary session.
    pub fn update(&self, x: i32, y: i32, w: i32, h: i32, _fast: bool) {
        let result = match &self.backend {
            Backend::Qtfb(client) => client.update_partial(x, y, w, h),
            #[cfg(feature = "takeover")]
            Backend::Quill => quill_swap(
                if _fast {
                    SwapKind::MonoFast
                } else {
                    SwapKind::MonoQuality
                },
                x,
                y,
                w,
                h,
            ),
        };
        if let Err(error) = result {
            eprintln!("riddle: display partial update failed: {error}");
        }
    }

    pub fn update_all(&self) -> io::Result<()> {
        match &self.backend {
            Backend::Qtfb(client) => client.update_all(),
            #[cfg(feature = "takeover")]
            Backend::Quill => {
                let screen = self.profile.screen();
                quill_swap(
                    SwapKind::MonoQuality,
                    0,
                    0,
                    screen.w as i32,
                    screen.h as i32,
                )
            }
        }
    }

    /// Flashing clear of the whole panel (ghost removal).
    pub fn full_refresh(&self) -> io::Result<()> {
        match &self.backend {
            Backend::Qtfb(client) => client.request_full_refresh(),
            #[cfg(feature = "takeover")]
            Backend::Quill => {
                let screen = self.profile.screen();
                quill_swap(
                    SwapKind::FullRefresh(full_refresh_mode(self.profile)),
                    0,
                    0,
                    screen.w as i32,
                    screen.h as i32,
                )
            }
        }
    }
    /// Drain normalized window-system pen samples. For qtfb this also detects
    /// window close (returns Err); takeover pen input comes from evdev.
    pub fn pump(&self) -> io::Result<Vec<PenSample>> {
        match &self.backend {
            Backend::Qtfb(client) => client.drain_pen_samples(),
            #[cfg(feature = "takeover")]
            Backend::Quill => {
                unsafe { quill_ffi::quill_process_events() };
                Ok(Vec::new())
            }
        }
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    pub fn is_takeover(&self) -> bool {
        match &self.backend {
            Backend::Qtfb(_) => false,
            #[cfg(feature = "takeover")]
            Backend::Quill => true,
        }
    }
}

#[cfg(any(feature = "takeover", test))]
fn quill_swap_result(token: libc::c_ulong, operation: &str) -> io::Result<()> {
    if token == 0 {
        Err(io::Error::other(format!("quill rejected {operation}")))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::PenOrientation;

    fn descriptor(
        pixels: *mut u8,
        profile: Profile,
        format: i32,
        bytes_per_pixel: i32,
    ) -> QuillSurface {
        let screen = profile.screen();
        let (width, height) = (screen.w as i32, screen.h as i32);
        let stride = width * bytes_per_pixel;
        QuillSurface {
            pixels,
            width,
            height,
            stride,
            format,
            bytes_per_pixel,
            size: stride as usize * height as usize,
            model: match profile.model() {
                Model::Remarkable2 => 1,
                Model::PaperPro => 2,
            },
            capabilities: u32::from(profile.supports_color()),
            pen_orientation: match profile.pen_orientation() {
                PenOrientation::Direct => 0,
                PenOrientation::Rotate270 => 1,
            },
        }
    }

    #[test]
    fn quill_surface_matches_pointer_width_abi() {
        let expected = if cfg!(target_pointer_width = "32") {
            40
        } else {
            56
        };
        assert_eq!(std::mem::size_of::<QuillSurface>(), expected);
        assert!(quill_descriptor::validate_abi(1, expected).is_ok());
        assert!(quill_descriptor::validate_abi(2, expected).is_err());
        assert!(quill_descriptor::validate_abi(1, expected + 1).is_err());
    }

    #[test]
    fn validates_rm2_rgb32_descriptor_without_dereferencing_pixels() {
        let mut pixels = vec![0; 1404 * 1872 * 4];
        let raw = descriptor(pixels.as_mut_ptr(), Profile::REMARKABLE_2, 4, 4);
        let (layout, profile) = quill_descriptor::validate(&raw).unwrap();
        assert_eq!(layout.screen, crate::fb::REMARKABLE_2);
        assert_eq!(layout.stride, 5616);
        assert_eq!(layout.format, PixFmt::Rgb32);
        assert_eq!(profile, Profile::REMARKABLE_2);
    }

    #[test]
    fn builds_rgb565_surface_from_validated_descriptor() {
        let mut pixels = vec![0; 1620 * 2160 * 2];
        let raw = descriptor(pixels.as_mut_ptr(), Profile::PAPER_PRO, 7, 2);
        let (surface, profile) = unsafe { quill_descriptor::make_surface(raw) }.unwrap();
        assert_eq!(surface.screen(), crate::fb::PAPER_PRO);
        assert_eq!(surface.stride(), 3240);
        assert_eq!(surface.format(), PixFmt::Rgb565);
        assert_eq!(profile, Profile::PAPER_PRO);
    }

    #[test]
    fn rejects_incoherent_quill_surface() {
        let mut pixels = vec![0; 1404 * 1872 * 4];
        let mut raw = descriptor(pixels.as_mut_ptr(), Profile::REMARKABLE_2, 4, 4);
        raw.size -= 1;
        let error = quill_descriptor::validate(&raw).unwrap_err();
        assert!(error.to_string().contains("incoherent"));
    }

    #[test]
    fn rejects_profile_that_differs_from_canonical_model() {
        let mut pixels = vec![0; 1404 * 1872 * 4];
        let mut raw = descriptor(pixels.as_mut_ptr(), Profile::REMARKABLE_2, 4, 4);
        raw.pen_orientation = 0;
        let error = quill_descriptor::validate(&raw).unwrap_err();
        assert!(error.to_string().contains("device profile"));
    }

    #[test]
    fn rejects_zero_swap_tokens() {
        assert!(quill_swap_result(0, "test update").is_err());
        assert!(quill_swap_result(1, "test update").is_ok());
    }

    #[test]
    fn preserves_model_specific_full_refresh_waveforms() {
        assert_eq!(full_refresh_mode(Profile::REMARKABLE_2), 3);
        assert_eq!(full_refresh_mode(Profile::PAPER_PRO), 4);
    }
}
