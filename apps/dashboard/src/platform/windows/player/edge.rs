use super::{OverlayCutout, PlaybackView, Surface, overlay::Overlay};
use anyhow::{Result, ensure};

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
fn draw_rim(pixels: &mut [[u8; 4]], width: usize, radius: f32, color: slint::Color) {
    const BAND: usize = INSET as usize + 2;
    let height = pixels.len() / width;
    let opaque = [color.blue(), color.green(), color.red(), 255];

    // Outside the corners, distance is just the distance to the nearest side.
    // Include the full band in the corner calculation when the radius is small.
    let extent = (radius.ceil() as usize).max(BAND);
    let corner_width = extent.min(width.div_ceil(2));
    let corner_height = extent.min(height.div_ceil(2));
    for y in 0..corner_height {
        let start = y * width;
        let row = &mut pixels[start..start + width];
        if y < BAND && width > 2 * corner_width {
            row[corner_width..width - corner_width].fill(opaque);
        }
        let dy = radius - y as f32 - 0.5;
        for x in 0..corner_width {
            let dx = radius - x as f32 - 0.5;
            let distance = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius;
            if distance > 0.5 || distance < -(BAND as f32) {
                continue;
            }
            let coverage = (0.5 - distance).clamp(0., 1.);
            let pixel = opaque.map(|channel| (channel as f32 * coverage).round() as u8);
            row[x] = pixel;
            row[width - 1 - x] = pixel;
        }
        pixels.copy_within(start..start + width, (height - 1 - y) * width);
    }
    let side = BAND.min(width);
    for y in corner_height..height - corner_height {
        let row = &mut pixels[y * width..(y + 1) * width];
        row[..side].fill(opaque);
        row[width - side..].fill(opaque);
    }
}

// A click-through sibling above the native video. No per-frame work.
pub(super) fn create(
    ui: &impl PlaybackView,
    panel: OverlayCutout,
    x: i32,
    y: i32,
) -> Result<Surface> {
    let r = panel.bounds;
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    ensure!(
        panel.diameter > 2 * INSET && width >= panel.diameter && height >= panel.diameter,
        "Invalid controls geometry"
    );
    let mut overlay = Overlay::new(ui, [x + r.left, y + r.top, width, height])?;
    draw_rim(
        overlay.clear_pixels(),
        width as usize,
        panel.diameter as f32 / 2.,
        ui.theme().get_surface(),
    );
    overlay.present()?;
    Ok(overlay.surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rim_matches_per_pixel_coverage_even_when_corners_meet() {
        let color = slint::Color::from_argb_u8(91, 13, 61, 242);
        for (width, height, radius) in [
            (5, 5, 2.5),
            (6, 21, 3.),
            (19, 7, 3.5),
            (9, 9, 4.),
            (21, 17, 8.5),
            (59, 93, 10.5),
            (825, 60, 30.),
        ] {
            let mut pixels = vec![[0; 4]; width * height];
            draw_rim(&mut pixels, width, radius, color);
            for y in 0..height {
                let dy = radius - y.min(height - 1 - y) as f32 - 0.5;
                for x in 0..width {
                    let dx = radius - x.min(width - 1 - x) as f32 - 0.5;
                    let distance = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius;
                    let coverage = if distance < -(INSET as f32 + 2.) {
                        0.
                    } else {
                        (0.5 - distance).clamp(0., 1.)
                    };
                    let expected =
                        [242, 61, 13, 255].map(|channel| (channel as f32 * coverage).round() as u8);
                    assert_eq!(
                        pixels[y * width + x],
                        expected,
                        "{width}x{height} r={radius} at ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn pill_blends_only_the_outer_curve_and_leaves_controls_uncovered() {
        for scale in [1., 1.25, 1.5, 2.] {
            let width = (660. * scale) as usize;
            let height = (48. * scale) as usize;
            let mut pixels = vec![[0; 4]; width * height];
            draw_rim(
                &mut pixels,
                width,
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
