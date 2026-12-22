mod copy_tick;
mod output;
pub(super) use output::Output;

use super::{App, message};
use crate::{
    Dashboard, Editor, Store,
    features::library::timestamp,
    platform::filmstrip::{self, Filmstrip, Info, Sample},
};
use clipp_protocol::MAX_EDIT_TITLE_CHARS;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};

type Frames = Rc<VecModel<slint::Image>>;

pub(super) struct Session {
    strip: Option<Filmstrip>,
    received: usize,
    cache: std::collections::VecDeque<((u64, u64), Frames)>,
    frames: Rc<VecModel<slint::Image>>,
    info: Option<Info>,
    range: Range,
    pending_scrub: bool,
    view: (u64, u64),
}

enum View {
    Full,
    Follow,
    Zoom(i32),
    Page(i32),
}

struct Range {
    duration: u64,
    frame: f64,
    start: u64,
    end: u64,
    cursor: u64,
}

fn time(us: u64) -> slint::SharedString {
    let ms = (us + 500) / 1000;
    format!("{}.{:03}", timestamp(ms / 1000), ms % 1000).into()
}

fn seconds(us: u64) -> f32 {
    (us as f64 / 1e6) as f32
}

fn micros(seconds: f32) -> u64 {
    (f64::from(seconds) * 1e6).round() as u64
}

impl Range {
    // Always calculate from the frame number. Repeated nudges at 59.94 fps
    // must not accumulate rounding error.
    fn offset(&self, point: u64, steps: i32) -> u64 {
        let n = (point as f64 / self.frame).round() + f64::from(steps);
        ((n * self.frame).round() as u64).min(self.duration)
    }

    fn set(&mut self, start: bool, at: u64) {
        if start {
            self.start = at.min(self.offset(self.end, -1));
            self.cursor = self.start;
        } else {
            self.end = at.max(self.offset(self.start, 1)).min(self.duration);
            self.cursor = self.offset(self.end, -1).max(self.start);
        }
    }

    fn show_cursor(&self, editor: &Editor) {
        editor.set_cursor(seconds(self.cursor));
        editor.set_clock(time(self.cursor));
    }

    fn show(&self, editor: &Editor) {
        editor.set_duration(seconds(self.duration));
        editor.set_start(seconds(self.start));
        editor.set_end(seconds(self.end));
        editor.set_start_label(time(self.start));
        editor.set_end_label(time(self.end));
        editor.set_selection(time(self.end - self.start));
        self.show_cursor(editor);
    }
}

impl Session {
    fn show_view(&self, editor: &Editor) {
        editor.set_view_start(seconds(self.view.0));
        editor.set_view_end(seconds(self.view.1));
        editor.set_can_zoom((self.view.1 - self.view.0) as f64 > self.range.frame * 24.);
        editor.set_frames(ModelRc::from(self.frames.clone()));
    }

    fn reset_frames(&mut self, ui: &Dashboard) {
        self.frames = Rc::new(VecModel::from(vec![
            ui.global::<Store>()
                .get_selected_clip()
                .thumbnail;
            filmstrip::CELLS
        ]));
        self.show_view(&ui.global::<Editor>());
    }
}

fn suggested_title(source: &str) -> String {
    const SUFFIX: &str = " – Clip";
    let mut title: String = source.chars().take(MAX_EDIT_TITLE_CHARS).collect();
    if title.chars().count() + SUFFIX.chars().count() <= MAX_EDIT_TITLE_CHARS {
        title.push_str(SUFFIX);
    }
    title
}

impl App {
    fn open_editor(&mut self, ui: &Dashboard) {
        let Some(clip) = self
            .selected
            .as_ref()
            .filter(|c| !c.trashed && c.kind != "screenshot")
        else {
            return;
        };
        let editor = ui.global::<Editor>();
        if !editor.get_supported() || !ui.get_playback_ready() || self.editor.is_some() {
            return;
        }
        let duration = clip.duration_ms.saturating_mul(1000);
        let strip = match Filmstrip::start(clip.path.clone(), 0, duration, true) {
            Ok(strip) => strip,
            Err(e) => return message(ui, e.to_string()),
        };
        let Some(player) = &self.player else { return };
        if let Err(e) = player.pause() {
            return message(ui, e.to_string());
        }
        let range = Range {
            duration,
            start: 0,
            end: duration,
            frame: 1.,
            cursor: ((player.position() * 1e6) as u64).min(duration),
        };
        range.show(&editor);
        let mut session = Session {
            strip: Some(strip),
            received: 0,
            cache: Default::default(),
            range,
            pending_scrub: false,
            info: None,
            frames: Default::default(),
            view: (0, duration),
        };
        session.reset_frames(ui);
        self.editor = Some(session);
        ui.global::<Store>().set_bookmarks_open(false);
        editor.set_title(suggested_title(&clip.title).into());
        editor.set_quality(1);
        editor.set_size_index(0);
        editor.set_custom_size("25".into());
        editor.set_track(0);
        editor.set_tracks(Default::default());
        editor.set_ready(false);
        editor.set_active(true);
        self.clear_result(ui);
        self.player_interval(ui, 25);
    }

    pub(super) fn close_editor(&mut self, ui: &Dashboard) {
        let Some(edit) = self.editor.take() else {
            return;
        };
        let editor = ui.global::<Editor>();
        if let (Some(info), Some(player)) = (edit.info, &mut self.player) {
            let _ = player.select_audio(&info, 0, ui.get_muted());
        }
        editor.set_active(false);
        editor.set_ready(false);
        editor.set_frames(Default::default());
        self.player_interval(ui, 125);
    }

    pub(super) fn tick_editor(&mut self, ui: &Dashboard) {
        let Some(edit) = &mut self.editor else { return };
        let editor = ui.global::<Editor>();
        // Drafts arrive before final frames. Publish at most one image per cell per tick.
        let mut pending = [const { None }; filmstrip::CELLS];
        for sample in edit.strip.iter().flat_map(|strip| strip.samples.try_iter()) {
            match sample {
                Sample::Draft(index, pixels) => pending[index] = Some(pixels),
                Sample::Frame(index, pixels) => {
                    pending[index] = Some(pixels);
                    edit.received += 1;
                }
                Sample::Info(Err(e)) => {
                    editor.set_result(format!("Could not read the clip. {e}").into());
                    editor.set_error(true);
                }
                Sample::Info(Ok(info)) => {
                    let tracks = info
                        .audio
                        .iter()
                        .map(|(_, name)| slint::SharedString::from(name.as_str()))
                        .chain(["No audio".into()])
                        .collect::<Vec<_>>();
                    editor.set_tracks(ModelRc::new(VecModel::from(tracks)));
                    edit.range.frame = info.frame_us;
                    edit.info = Some(info);
                    edit.show_view(&editor);
                    editor.set_ready(true);
                }
            }
        }
        for (index, pixels) in pending.into_iter().enumerate() {
            if let Some(pixels) = pixels {
                edit.frames
                    .set_row_data(index, slint::Image::from_rgb8(pixels));
            }
        }
        // A drag can deliver hundreds of moves per second. Submit only the
        // latest frame when Media Foundation has finished the previous seek.
        if edit.pending_scrub {
            if self.player.as_ref().is_some_and(|p| !p.seeking()) {
                edit.pending_scrub = false;
                let cursor = edit.range.cursor;
                self.with_player(ui, |p| p.seek_seconds(cursor as f64 / 1e6));
            }
            return;
        }
        if let Some(player) = &self.player
            && !player.seeking()
            && player.playing()
        {
            let range = &mut edit.range;
            range.cursor = ((player.position() * 1e6) as u64).min(range.duration);
            if range.cursor >= range.end {
                range.cursor = range.offset(range.end, -1).max(range.start);
                let _ = player
                    .pause()
                    .and_then(|_| player.seek_seconds(range.cursor as f64 / 1e6));
            }
            range.show_cursor(&editor);
            if range.cursor > edit.view.1 || range.cursor < edit.view.0 {
                self.change_view(ui, View::Follow);
            }
        }
    }

    fn scrub(&mut self, ui: &Dashboard, target: i32, at: f32, commit: bool) {
        let editor = ui.global::<Editor>();
        let Some(edit) = &mut self.editor else { return };
        if !editor.get_ready() {
            return;
        }
        let range = &mut edit.range;
        let previous = range.cursor;
        let point = range.offset(micros(at), 0);
        if target == 0 {
            range.cursor = point.min(range.offset(range.duration, -1));
            if previous != range.cursor {
                range.show_cursor(&editor);
            }
        } else {
            range.set(target == 1, point);
            range.show(&editor);
        }
        let cursor = range.cursor;
        edit.pending_scrub |= previous != cursor;
        // Always land on the release frame, even during an older preview seek.
        if commit {
            edit.pending_scrub = false;
        }
        if ui.get_playing() || commit {
            self.with_player(ui, |player| {
                if player.playing() {
                    player.pause()?;
                }
                if commit {
                    player.seek_seconds(cursor as f64 / 1e6)?;
                }
                Ok(())
            });
            ui.set_playing(false);
        }
    }

    fn move_cursor(&mut self, ui: &Dashboard, update: impl FnOnce(&mut Range)) {
        if !ui.global::<Editor>().get_ready() {
            return;
        }
        let Some(edit) = &mut self.editor else { return };
        edit.pending_scrub = false;
        update(&mut edit.range);
        let cursor = edit.range.cursor;
        let outside = cursor < edit.view.0 || cursor > edit.view.1;
        edit.range.show(&ui.global::<Editor>());
        self.with_player(ui, |player| {
            player.pause()?;
            player.seek_seconds(cursor as f64 / 1e6)
        });
        ui.set_playing(false);
        if outside {
            self.change_view(ui, View::Follow);
        }
    }

    fn change_view(&mut self, ui: &Dashboard, view: View) {
        let (Some(edit), Some(clip)) = (&mut self.editor, &self.selected) else {
            return;
        };
        if edit.info.is_none() {
            return;
        }
        let old = edit.view.1 - edit.view.0;
        let duration = edit.range.duration;
        let span = match view {
            View::Zoom(1) => (old / 2).max(1),
            View::Zoom(-1) => (old * 2 + 1).min(duration),
            View::Full => duration,
            _ => old,
        };
        let start = match view {
            View::Page(1) => edit.view.0 + span,
            View::Page(-1) => edit.view.0.saturating_sub(span),
            _ => edit.range.cursor.saturating_sub(span / 2),
        }
        .min(duration - span);
        if edit.view == (start, start + span) {
            return;
        }
        let next = (start, start + span);
        let cached = edit
            .cache
            .iter()
            .position(|(key, _)| *key == next)
            .and_then(|i| edit.cache.remove(i));
        let (strip, frames, received) = if let Some((_, frames)) = cached {
            (None, frames, filmstrip::CELLS)
        } else {
            let strip = match Filmstrip::start(clip.path.clone(), start, span, false) {
                Ok(strip) => strip,
                Err(e) => return message(ui, e.to_string()),
            };
            let poster = ui.global::<Store>().get_selected_clip().thumbnail;
            let cells = filmstrip::CELLS as u64;
            let images = (0..cells)
                .map(|i| {
                    let t = start + span * (2 * i + 1) / (2 * cells);
                    if (edit.view.0..edit.view.1).contains(&t) {
                        let index = (t - edit.view.0) * cells / old;
                        edit.frames
                            .row_data(index as usize)
                            .unwrap_or_else(|| poster.clone())
                    } else {
                        poster.clone()
                    }
                })
                .collect::<Vec<_>>();
            (Some(strip), Rc::new(VecModel::from(images)), 0)
        };
        if edit.received == filmstrip::CELLS {
            edit.cache.push_front((edit.view, edit.frames.clone()));
            edit.cache.truncate(4);
        }
        edit.strip = strip;
        edit.view = next;
        edit.frames = frames;
        edit.received = received;
        edit.show_view(&ui.global::<Editor>());
    }

    fn preview_edit(&mut self, ui: &Dashboard, restart: bool) {
        let Some(edit) = &mut self.editor else { return };
        if edit.info.is_none() {
            return;
        }
        edit.pending_scrub = false;
        let range = &mut edit.range;
        if restart || range.cursor < range.start || range.cursor >= range.offset(range.end, -1) {
            range.cursor = range.start;
        }
        range.show_cursor(&ui.global::<Editor>());
        let seconds = range.cursor as f64 / 1e6;
        self.with_player(ui, |p| p.play_from(seconds));
    }

    pub(super) fn seek_player(&mut self, ui: &Dashboard, value: f32) {
        if let Some(edit) = &mut self.editor {
            let at = (value.clamp(0., 1.) as f64 * edit.range.duration as f64) as u64;
            let resume = ui.get_playing();
            self.move_cursor(ui, |r| {
                r.cursor = r.offset(at, 0).min(r.offset(r.duration, -1))
            });
            if resume {
                self.preview_edit(ui, false);
            }
        } else {
            self.with_player(ui, |player| {
                player.seek(value)?;
                ui.set_play_position(value.clamp(0.0, 1.0));
                Ok(())
            });
        }
    }

    pub(super) fn toggle_player(&mut self, ui: &Dashboard) {
        if self.editor.is_some() && self.player.as_ref().is_some_and(|p| !p.playing()) {
            self.preview_edit(ui, false);
        } else {
            self.with_player(ui, |p| p.toggle());
        }
    }

    fn listen(&mut self, ui: &Dashboard, index: i32) {
        if let (Some(info), Some(player)) = (
            self.editor.as_ref().and_then(|e| e.info.as_ref()),
            &mut self.player,
        ) && player
            .select_audio(info, index as usize, ui.get_muted())
            .is_err()
        {
            let _ = player.select_audio(info, info.audio.len(), true);
            message(
                ui,
                "Windows can’t preview this track. The export will use your selection.",
            );
        }
    }
}

pub(super) fn attach(ui: &Dashboard, app: &Rc<RefCell<App>>) {
    let editor = ui.global::<Editor>();
    editor.on_copy_frame(copy_tick::frame);
    editor.on_divisions(|span, max| {
        // Prefer whole seconds, then half-seconds, over an arbitrary split.
        for units in [1., 2., 10.] {
            if let Some(count) = (4..=max).rev().find(|&n| {
                let step = span * units / n as f32;
                step >= 1. && (step - step.round()).abs() < 0.0001
            }) {
                return count;
            }
        }
        max
    });
    editor.on_timecode(|seconds| time(micros(seconds)));
    macro_rules! on {
        ($name:ident, |$app:ident, $ui:ident $(, $arg:ident)*| $body:expr) => {{
            let app = Rc::downgrade(app);
            let weak = ui.as_weak();
            editor.$name(move |$($arg),*| {
                if let (Some($ui),Some(app)) = (weak.upgrade(),app.upgrade()) {
                    let $app = &app;
                    $body
                }
            });
        }};
    }
    on!(on_open, |app, ui| app.borrow_mut().open_editor(&ui));
    on!(on_close, |app, ui| app.borrow_mut().close_editor(&ui));
    on!(on_set_point, |app, ui, start, at| app
        .borrow_mut()
        .move_cursor(&ui, |r| {
            let at = if at < 0. { r.cursor } else { micros(at) };
            r.set(start, r.offset(at, 0));
        }));
    on!(on_nudge, |app, ui, start, steps| app
        .borrow_mut()
        .move_cursor(&ui, |r| {
            r.set(start, r.offset(if start { r.start } else { r.end }, steps));
        }));
    on!(on_step, |app, ui, steps| app
        .borrow_mut()
        .move_cursor(&ui, |r| r.cursor =
            r.offset(r.cursor, steps).min(r.offset(r.duration, -1))));
    on!(on_scrub, |app, ui, target, at, commit| app
        .borrow_mut()
        .scrub(&ui, target, at, commit));
    on!(on_reset, |app, ui| {
        let mut app = app.borrow_mut();
        app.move_cursor(&ui, |r| {
            r.start = 0;
            r.end = r.duration;
            r.cursor = 0
        });
        app.change_view(&ui, View::Full);
    });
    on!(on_zoom, |app, ui, zoom| app
        .borrow_mut()
        .change_view(&ui, View::Zoom(zoom)));
    on!(on_page, |app, ui, page| app
        .borrow_mut()
        .change_view(&ui, View::Page(page)));
    on!(on_preview, |app, ui| app
        .borrow_mut()
        .preview_edit(&ui, true));
    on!(on_listen, |app, ui, index| app
        .borrow_mut()
        .listen(&ui, index));
    on!(on_save, |app, ui| app.borrow_mut().render_edit(
        &ui,
        clipp_protocol::EditOutput::Library {
            title: ui.global::<Editor>().get_title().trim().into()
        }
    ));
    on!(on_export_mp4, |app, ui| output::export(app, &ui));
    on!(on_copy, |app, ui| app
        .borrow_mut()
        .render_edit(&ui, clipp_protocol::EditOutput::Clipboard));
    on!(on_copy_original, |app, ui| app.borrow().copy_original(&ui));
    on!(on_cancel, |app, ui| app.borrow().cancel_render(&ui));
    on!(on_open_saved, |app, ui| app.borrow_mut().open_saved(&ui));
    on!(on_copy_last, |app, ui| app.borrow_mut().copy_last(&ui));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range() -> Range {
        Range {
            duration: 10_010_000,
            frame: 1_001_000. / 60.,
            start: 0,
            end: 10_010_000,
            cursor: 0,
        }
    }

    #[test]
    fn suggested_titles_keep_the_original_name_before_adding_a_suffix() {
        assert_eq!(suggested_title("Replay"), "Replay – Clip");
        let fits = "🎥".repeat(MAX_EDIT_TITLE_CHARS - " – Clip".chars().count());
        assert_eq!(suggested_title(&fits), format!("{fits} – Clip"));
        let full = "🎥".repeat(MAX_EDIT_TITLE_CHARS);
        assert_eq!(suggested_title(&full), full);
        assert_eq!(suggested_title(&format!("{full} extra")), full);
    }

    #[test]
    fn playback_moves_only_the_marker_and_stops_at_one_sample() -> anyhow::Result<()> {
        use std::{cell::Cell, sync::mpsc, time::Duration};

        let now = Rc::new(Cell::new(0));
        let clock = now.clone();
        let ui = crate::test_dashboard_with_clock(move || Duration::from_millis(clock.get()))?;
        let _app =
            crate::app::bind_dashboard(&ui, None, mpsc::sync_channel(1).0, mpsc::channel().1);
        ui.window().set_size(slint::LogicalSize::new(1186., 830.));
        ui.set_player_open(true);
        let editor = ui.global::<Editor>();
        editor.set_duration(3.);
        editor.set_view_end(3.);
        editor.set_end(3.);
        editor.set_cursor(1.);
        editor.set_active(true);
        editor.set_ready(true);
        editor.set_reduced_motion(false);
        ui.global::<Store>().set_playback_rate(1.);
        ui.show()?;
        let marker = |ms| -> anyhow::Result<usize> {
            now.set(ms);
            slint::platform::update_timers_and_animations();
            let image = ui.window().take_snapshot()?;
            let row = &image.as_bytes()[750 * 1186 * 4..][..1186 * 4];
            Ok(row
                .chunks_exact(4)
                .enumerate()
                .find(|(x, p)| (250..500).contains(x) && p[1] > 180 && p[0] < 100)
                .expect("playhead")
                .0)
        };
        let paused = marker(0)?;
        ui.set_playing(true);
        marker(1)?;
        let mid = marker(14)?;
        let held = marker(28)?;
        assert!(paused < mid && mid < held);
        assert_eq!(held, marker(100)?);
        assert_eq!(editor.get_cursor(), 1.);
        editor.set_cursor(1.05);
        marker(101)?;
        let resumed = marker(114)?;
        assert!(resumed > held);
        editor.set_cursor(1.);
        editor.set_reduced_motion(true);
        assert_eq!(marker(120)?, paused);
        ui.set_playing(false);
        editor.set_reduced_motion(false);
        assert_eq!(marker(130)?, paused);
        Ok(())
    }

    #[test]
    fn playhead_tracks_pointer_without_waiting_for_video() -> anyhow::Result<()> {
        use slint::platform::{PointerEventButton, WindowEvent};
        use std::{cell::Cell, sync::mpsc};

        let ui = crate::test_dashboard()?;
        let _app =
            crate::app::bind_dashboard(&ui, None, mpsc::sync_channel(1).0, mpsc::channel().1);
        ui.window().set_size(slint::LogicalSize::new(1186., 830.));
        ui.set_player_open(true);
        let editor = ui.global::<Editor>();
        editor.set_duration(18.);
        editor.set_view_start(3.);
        editor.set_view_end(12.);
        editor.set_end(18.);
        editor.set_active(true);
        editor.set_ready(true);
        let request = Rc::new(Cell::new((0., false)));
        let latest = request.clone();
        editor.on_scrub(move |_, at, commit| latest.set((at, commit)));
        ui.show()?;
        ui.window().take_snapshot()?;

        // Keep the decoder and editor clock frozen throughout this gesture.
        let point = |x| slint::LogicalPosition::new(x, 780.);
        let button = PointerEventButton::Left;
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position: point(260.),
            button,
        });
        for x in [340, 620, 410] {
            ui.window().dispatch_event(WindowEvent::PointerMoved {
                position: point(x as f32),
            });
            let image = ui.window().take_snapshot()?;
            let row = &image.as_bytes()[750 * 1186 * 4..][..1186 * 4];
            assert!(
                row[(x - 1) * 4..(x + 2) * 4]
                    .chunks_exact(4)
                    .any(|p| p[1] > 180 && p[0] < 100)
            );
            assert!(!request.get().1);
        }
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position: point(410.),
            button,
        });
        let (at, commit) = request.get();
        assert!(commit && (at - 6.676).abs() < 0.02);
        Ok(())
    }

    #[test]
    fn nudging_at_fractional_rates_does_not_accumulate_drift() {
        let mut r = range();
        for _ in 0..300 {
            r.set(true, r.offset(r.start, 1));
        }
        assert_eq!(r.start, 5_005_000);
        for _ in 0..300 {
            r.set(true, r.offset(r.start, -1));
        }
        assert_eq!(r.start, 0);
    }

    #[test]
    fn grips_stop_one_frame_apart_and_show_the_last_included_frame() {
        let mut r = range();
        r.set(false, 0);
        assert_eq!(r.end, 16_683);
        assert_eq!(r.cursor, 0);
        r.set(true, r.duration);
        assert_eq!(r.start, 0);
        r.set(false, r.duration);
        assert_eq!(r.cursor, 9_993_317);
        r.set(true, r.duration);
        assert_eq!(r.start, 9_993_317);
        r.set(false, 0);
        assert_eq!(r.end, r.duration);
        assert_eq!(r.cursor, r.start);
    }
}
