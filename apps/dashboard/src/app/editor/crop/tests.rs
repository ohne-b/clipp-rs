use super::*;
use crate::{EditorTab, Store};
use anyhow::Result;
use slint::ComponentHandle;

const LANDSCAPE: VideoSize = VideoSize {
    width: 1280,
    height: 720,
    pixel_aspect: 1.,
};

#[test]
fn preset_respects_pixel_aspect_and_source_bounds() {
    let size = VideoSize {
        width: 720,
        height: 576,
        pixel_aspect: 16. / 15.,
    };
    let source = CropRect {
        x: 0,
        y: 0,
        width: 720,
        height: 576,
    };
    let square = fit(size, source, CropMode::Square, 100);
    assert_eq!(
        (square.x, square.y, square.width, square.height),
        (90, 0, 540, 576)
    );
    let zoom = fit(size, square.clone(), CropMode::Square, 200);
    assert_eq!((zoom.width, zoom.height), (270, 288));
    let mut stepped = square;
    for zoom in 101..=200 {
        stepped = fit(size, stepped, CropMode::Square, zoom);
    }
    assert_eq!(stepped, zoom);
    let wide = fit(size, CropRect { x: 0, y: 0, ..zoom }, CropMode::Square, 100);
    assert_eq!((wide.x, wide.y), (0, 0));
}

#[test]
fn crop_preview_and_render_follow_the_same_draft() -> Result<()> {
    use crate::platform::client::Job;
    use std::{rc::Rc, sync::mpsc};

    let ui = crate::test_dashboard()?;
    let (tx, jobs) = mpsc::sync_channel(1);
    let app = crate::app::bind_dashboard(&ui, None, tx, mpsc::channel().1);
    ui.window().set_size(slint::LogicalSize::new(1170., 800.));
    ui.set_connected(true);
    ui.set_player_open(true);
    ui.set_playback_ready(true);
    app.borrow_mut().selected = Some(serde_json::from_value(serde_json::json!({
        "id": "test", "title": "Original", "kind": "clip",
        "path": "", "duration_ms": 12000, "created_ms": 0, "bytes": 0
    }))?);
    app.borrow_mut().start_editor(&ui, None, 0);
    let editor = ui.global::<Editor>();
    setup(&editor, LANDSCAPE);
    editor.set_ready(true);
    ui.show()?;
    ui.window().take_snapshot()?;
    assert!(request(&editor).is_none());
    ui.move_and_click(1030., 227.);
    assert!(editor.get_framing() && editor.get_free_crop() && !editor.get_cropped());
    ui.window().take_snapshot()?;
    ui.move_and_click(986., 312.);
    assert_eq!(editor.get_frame().aspect, 9. / 16.);
    assert_eq!(editor.get_video_frame().width, 1.);
    let played = Rc::new(std::cell::Cell::new(false));
    let toggle = played.clone();
    ui.on_play_toggle(move || toggle.set(true));
    ui.press_key(" ");
    assert!(played.replace(false));
    ui.window().take_snapshot()?;
    // The sidebar no longer moves the frame. The main video owns crop input.
    let centered = editor.get_frame();
    ui.move_and_click(1140., 407.);
    assert_eq!(editor.get_frame(), centered);
    ui.move_and_click(865., 407.);
    assert!(!played.get());
    let frame = editor.get_frame();
    assert_eq!(frame.x + frame.width, 1.);
    ui.move_and_click(1030., 182.);
    assert!(!editor.get_framing());
    assert_eq!(editor.get_video_frame(), frame);
    ui.move_and_click(1030., 182.);
    assert!(editor.get_framing());
    assert_eq!(editor.get_frame(), frame);
    // Unlocking the preset keeps its source pixels, including its position.
    ui.move_and_click(1120., 312.);
    assert!(editor.get_free_crop());
    let crop = request(&editor).unwrap();
    assert_eq!(
        (crop.x, crop.y, crop.width, crop.height),
        (874, 0, 406, 720)
    );
    assert_eq!(crop.aspect, CropAspect::Free);
    ui.move_and_click(986., 312.);
    ui.move_and_click(960., 227.);
    assert_eq!(editor.get_frame(), frame);
    assert_eq!(editor.get_video_frame(), frame);
    editor.invoke_copy();
    let Job::Render(edit, _) = jobs.try_recv()? else {
        panic!()
    };
    assert_eq!(
        edit.crop,
        Some(Crop {
            aspect: CropAspect::Portrait,
            ..crop
        })
    );
    editor.invoke_select_crop(CropMode::Original, 100);
    assert_eq!(editor.get_frame().width, 1.);
    assert!(request(&editor).is_none());
    Ok(())
}

#[test]
fn free_crop_drags_keep_the_opposite_edges_fixed() -> Result<()> {
    use slint::platform::{PointerEventButton, WindowEvent};
    let ui = crate::test_dashboard()?;
    ui.window().set_size(slint::LogicalSize::new(1280., 840.));
    ui.set_connected(true);
    ui.set_player_open(true);
    ui.set_playback_ready(true);
    let editor = ui.global::<Editor>();
    setup(&editor, LANDSCAPE);
    editor.set_active(true);
    editor.set_ready(true);
    editor.set_panel(EditorTab::Crop);
    ui.show()?;
    ui.window().take_snapshot()?;
    ui.move_and_click(1230., 312.);
    assert!(editor.get_free_crop() && !editor.get_cropped());
    let drag = |x, y, to_x, to_y| -> Result<_> {
        ui.window().take_snapshot()?;
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        let position = slint::LogicalPosition::new(to_x, to_y);
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        let rect = editor.get_crop();
        Ok([rect.x, rect.y, rect.width, rect.height])
    };
    // The 16:9 picture is letterboxed inside the player.
    let [left, top, width, height] = drag(61., 410., 211., 426.)?;
    assert!(left > 0 && editor.get_cropped());
    assert_eq!((left + width, top, height), (1280, 0, 720));
    let [x, y, w, h] = drag(975., 127., 806., 219.)?;
    assert!(w < width && h < height);
    assert_eq!((x, y + h), (left, 720));
    assert_eq!(drag(510., 430., 95., 185.)?, [0, 0, w, h]);
    ui.global::<Store>().set_player_fullscreen(true);
    assert!(!editor.get_framing());
    assert_eq!(editor.get_video_frame(), editor.get_frame());
    // A previous edit must not mark the next clip as cropped while it loads.
    editor.set_ready(false);
    assert!(!editor.get_cropped());
    assert_eq!(editor.get_video_frame().width, 1.);
    Ok(())
}
