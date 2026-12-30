//! Click-through child above the native video. Keep the window and its bitmap
//! together so a crop drag can repaint in place.
use super::{PlaybackView, Surface, hwnd};
use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::{POINT, SIZE},
        Graphics::Gdi::{
            AC_SRC_ALPHA, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
            CreateDIBSection, DIB_RGB_COLORS, DeleteDC, HBITMAP, SelectObject,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SetWindowPos, ULW_ALPHA, UpdateLayeredWindow, WS_CHILD, WS_DISABLED, WS_EX_LAYERED,
            WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
        },
    },
    core::{Owned, w},
};

pub(super) struct Overlay {
    pub(super) surface: Surface,
    bitmap: Owned<HBITMAP>,
    bits: *mut [u8; 4],
    size: SIZE,
}

impl Overlay {
    pub(super) fn new(ui: &impl PlaybackView, [x, y, width, height]: [i32; 4]) -> Result<Self> {
        ensure!(width > 0 && height > 0, "Invalid overlay size");
        let parent = hwnd(ui)?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // Top-down, like the player's logical coordinates.
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let surface = Surface(CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
                w!("Static"),
                w!("Playback overlay"),
                WS_CHILD | WS_DISABLED,
                x,
                y,
                width,
                height,
                Some(parent),
                None,
                None,
                None,
            )?);
            let mut bits = std::ptr::null_mut();
            let bitmap = Owned::new(CreateDIBSection(
                None,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                None,
                0,
            )?);
            ensure!(!bits.is_null(), "Create playback bitmap");
            Ok(Self {
                surface,
                bitmap,
                bits: bits.cast(),
                size: SIZE {
                    cx: width,
                    cy: height,
                },
            })
        }
    }

    pub(super) fn clear_pixels(&mut self) -> &mut [[u8; 4]] {
        // The owned 32-bit DIB has exactly four bytes per pixel and no row padding.
        // It is selected into a DC only during present(), outside this borrow.
        let len = self.size.cx as usize * self.size.cy as usize;
        unsafe {
            self.bits.write_bytes(0, len);
            std::slice::from_raw_parts_mut(self.bits, len)
        }
    }

    pub(super) fn present(&self) -> Result<()> {
        let blend = BLENDFUNCTION {
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            ensure!(!dc.is_invalid(), "Create playback overlay context");
            let old = SelectObject(dc, (*self.bitmap).into());
            let result = UpdateLayeredWindow(
                self.surface.0,
                None,
                None,
                Some(&self.size),
                Some(dc),
                Some(&POINT::default()),
                Default::default(),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            result?;
            SetWindowPos(
                self.surface.0,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            )?;
        }
        Ok(())
    }
}
