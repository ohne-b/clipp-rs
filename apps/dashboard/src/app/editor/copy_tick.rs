use crate::{Dashboard, Editor};
use slint::{ComponentHandle, Image};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};

#[cfg(windows)]
fn reduced_motion() -> bool {
    let mut animate = 1i32;
    // SPI_GETCLIENTAREAANIMATION writes a Win32 BOOL.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::addr_of_mut!(animate).cast()),
            Default::default(),
        );
    }
    animate == 0
}

pub(super) fn play(ui: &Dashboard) {
    let editor = ui.global::<Editor>();
    #[cfg(windows)]
    editor.set_reduced_motion(reduced_motion());
    editor.set_copy_sequence(editor.get_copy_sequence().wrapping_add(1));
}

// Slint draws static SVGs. Sample crypto-tip-ts's copy-tick keyframes with
// their CSS cubic-bezier(.36, 0, .24, 1) easing between each pair of stops.
fn ease(ms: f32, start: f32, end: f32) -> f32 {
    if ms <= start {
        return 0.;
    }
    if ms >= end {
        return 1.;
    }
    let x = (ms - start) / (end - start);
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let t = (lo + hi) / 2.;
        let u = 1. - t;
        if 3. * t * u * (0.36 * u + 0.24 * t) + t * t * t < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    lo * lo * (3. - 2. * lo)
}

pub(super) fn frame(ms: i32) -> Image {
    let ms = ms as f32;
    let back = ease(ms, 0., 135.);
    let first = ease(ms, 0., 180.);
    let last = ease(ms, 180., 300.);
    let turn = ease(ms, 0., 300.);
    let svg = include_str!("../../../../../assets/icons/copy-tick.svg");
    let (header, rest) = svg.split_once("<style>").unwrap();
    let (_, shapes) = rest.split_once("</style>").unwrap();
    let shapes = shapes
        .replace("<path ", &format!(
            r#"<path opacity="{}" stroke-dasharray="{} 32" stroke-dashoffset="{}" "#,
            1. - ease(ms, 54., 135.), 28. * (1. - back), -13. * back
        ))
        .replace(r#"rx="3""#, &format!(
            r#"rx="{}" stroke-dasharray="{} 60" stroke-dashoffset="{}" transform="translate({} {}) rotate({} 8 22)""#,
            3. * (1. - turn), 51. - 29.5 * first - 0.5 * last, -27.5 * first - 0.5 * last,
            1.5 * turn, -5. * turn, -45. * turn
        ));
    Image::load_from_svg_data(format!("{header}{shapes}").as_bytes()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_keyframes_keep_the_original_bounds() {
        for ms in [0, 54, 100, 135, 180, 240, 300] {
            let size = frame(ms).size();
            assert_eq!((size.width, size.height), (24, 24));
        }
    }

    #[test]
    fn copy_indicator_replays_and_returns_to_idle() -> anyhow::Result<()> {
        use std::{cell::Cell, rc::Rc, time::Duration};
        let now = Rc::new(Cell::new(0));
        let clock = now.clone();
        let ui = crate::test_dashboard_with_clock(move || Duration::from_millis(clock.get()))?;
        let editor = ui.global::<Editor>();
        editor.on_copy_frame(frame);
        ui.window().set_size(slint::LogicalSize::new(910., 640.));
        ui.set_player_open(true);
        ui.show()?;
        let snapshot = |ms| -> anyhow::Result<Vec<u8>> {
            now.set(ms);
            slint::platform::update_timers_and_animations();
            let image = ui.window().take_snapshot()?;
            Ok(image.as_bytes().to_vec())
        };
        let idle = snapshot(0)?;
        editor.set_copy_sequence(1);
        snapshot(1)?;
        let turning = snapshot(121)?;
        let tick = snapshot(401)?;
        assert!(idle != turning);
        assert!(turning != tick);
        assert!(tick == snapshot(1001)?);
        editor.set_copy_sequence(2);
        snapshot(1002)?;
        assert!(turning == snapshot(1122)?);
        assert!(idle == snapshot(3000)?);
        editor.set_reduced_motion(true);
        editor.set_copy_sequence(3);
        snapshot(3001)?;
        assert!(tick == snapshot(3010)?);
        assert!(idle == snapshot(4900)?);
        Ok(())
    }
}
