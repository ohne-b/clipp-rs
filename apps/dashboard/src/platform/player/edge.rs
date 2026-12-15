use super::{Dashboard, OverlayCutout, Surface, hwnd};
use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::{POINT, SIZE},
        Graphics::Gdi::{
            AC_SRC_ALPHA, BLENDFUNCTION, CreateBitmap, CreateCompatibleDC, DeleteDC, SelectObject,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, HWND_TOP, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ULW_ALPHA,
            UpdateLayeredWindow, WS_CHILD, WS_DISABLED, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TRANSPARENT,
        },
    },
    core::{Owned, w},
};

const INSET: i32 = 2;

impl OverlayCutout {
    pub(super) fn inset(mut self) -> Self {
        self.bounds.left += INSET;
        self.bounds.top += INSET;
        self.bounds.right -= INSET;
        self.bounds.bottom -= INSET;
        self.diameter -= 2 * INSET;
        self
    }
}

// Render only a narrow rim. Leave the middle empty for the real controls.
// The bitmap is symmetric, so the bottom-up GDI scan order is immaterial.
fn rim(width: i32, height: i32, radius: f32, color: slint::Color) -> Vec<[u8; 4]> {
    let mut pixels = vec![[0; 4]; (width * height) as usize];
    for y in 0..height {
        let dy = radius - y.min(height - 1 - y) as f32 - 0.5;
        for x in 0..width {
            let dx = radius - x.min(width - 1 - x) as f32 - 0.5;
            let distance = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius;
            if distance > 0.5 || distance < -(INSET as f32 + 2.) {
                continue;
            }
            let coverage = (0.5 - distance).clamp(0., 1.);
            pixels[(y * width + x) as usize] = [color.blue(), color.green(), color.red(), 255]
                .map(|channel| (channel as f32 * coverage).round() as u8);
        }
    }
    pixels
}

// A click-through sibling above the native video. No per-frame work.
pub(super) fn create(ui: &Dashboard, panel: OverlayCutout, x: i32, y: i32) -> Result<Surface> {
    let r = panel.bounds;
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    ensure!(
        panel.diameter > 2 * INSET && width >= panel.diameter && height >= panel.diameter,
        "Invalid controls geometry"
    );
    let pixels = rim(
        width,
        height,
        panel.diameter as f32 / 2.,
        ui.get_player_surface().color(),
    );
    let parent = hwnd(ui)?;
    unsafe {
        let window = Surface(CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            w!("Static"),
            w!("Playback rim"),
            WS_CHILD | WS_DISABLED,
            x + r.left,
            y + r.top,
            width,
            height,
            Some(parent),
            None,
            None,
            None,
        )?);
        let bitmap = Owned::new(CreateBitmap(
            width,
            height,
            1,
            32,
            Some(pixels.as_ptr().cast()),
        ));
        ensure!(!bitmap.is_invalid(), "Create playback rim");
        let dc = CreateCompatibleDC(None);
        ensure!(!dc.is_invalid(), "Create playback rim context");
        let old = SelectObject(dc, (*bitmap).into());
        let blend = BLENDFUNCTION {
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        let result = UpdateLayeredWindow(
            window.0,
            None,
            None,
            Some(&SIZE {
                cx: width,
                cy: height,
            }),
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
            window.0,
            Some(HWND_TOP),
            x + r.left,
            y + r.top,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;
        Ok(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_blends_only_the_outer_curve_and_leaves_controls_uncovered() {
        for scale in [1., 1.25, 1.5, 2.] {
            let width = (660. * scale) as usize;
            let height = (48. * scale) as usize;
            let pixels = rim(
                width as i32,
                height as i32,
                24. * scale,
                slint::Color::from_rgb_u8(30, 30, 30),
            );
            assert_eq!(pixels[0], [0; 4]);
            assert_eq!(pixels[width / 2], [30, 30, 30, 255]);
            assert_eq!(pixels[height / 2 * width + height / 2], [0; 4]);
            assert!(
                pixels[..height / 2]
                    .iter()
                    .any(|p| (1..255).contains(&p[3]))
            );
            assert!(pixels.iter().eq(pixels.iter().rev()));
        }
    }
}
