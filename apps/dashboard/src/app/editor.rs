mod copy_tick;
mod crop;
mod mixer;
mod output;
mod preview;
mod retry;
pub(super) use output::Output;
pub(super) use retry::Retry;

use super::{App, message};
use crate::{
    Dashboard, Editor, EditorTab, Store,
    features::library::timestamp,
    platform::filmstrip::{self, Filmstrip, Info, Sample},
};
use anyhow::Result;
use clipp_protocol::{EditAudio, MAX_EDIT_TITLE_CHARS};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};

type Frames = Rc<VecModel<slint::Image>>;

#[test]
fn all_tracks_precedes_no_audio_only_for_multitrack_clips() {
    assert_eq!(audio_selection(0, 0), None);
    assert_eq!(audio_selection(0, 1), Some(EditAudio::Track(0)));
    assert_eq!(audio_selection(1, 1), None);
    assert_eq!(audio_selection(10, 11), Some(EditAudio::Track(10)));
    assert_eq!(audio_selection(11, 11), Some(EditAudio::All));
    assert_eq!(audio_selection(12, 11), None);
}

fn audio_selection(index: i32, count: usize) -> Option<EditAudio> {
    let index = usize::try_from(index).ok()?;
    if index < count {
        Some(EditAudio::Track(index.try_into().ok()?))
    } else if count > 1 && index == count {
        Some(EditAudio::All)
    } else {
        None
    }
}

pub(super) struct Session {
    strip: Option<Filmstrip>,
    received: usize,
    cache: std::collections::VecDeque<((u64, u64), Frames)>,
    frames: Rc<VecModel<slint::Image>>,
    info: Option<Info>,
    pub(super) preview: Option<preview::Preview>,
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

    fn playback_cursor(
        &self,
        position: f64,
        pause: impl FnOnce() -> Result<()>,
        seek: impl FnOnce(f64) -> Result<()>,
    ) -> Result<u64> {
        let cursor = ((position * 1e6) as u64).min(self.duration);
        if cursor < self.end {
            return Ok(cursor);
        }
        let last = self.offset(self.end, -1).max(self.start);
        pause()?;
        seek(last as f64 / 1e6)?;
        Ok(last)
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
        self.start_editor(ui, Some(strip), (player.position() * 1e6) as u64);
    }

    fn start_editor(&mut self, ui: &Dashboard, strip: Option<Filmstrip>, cursor: u64) {
        let Some(clip) = &self.selected else { return };
        let editor = ui.global::<Editor>();
        let duration = clip.duration_ms.saturating_mul(1000);
        let range = Range {
            duration,
            start: 0,
            end: duration,
            frame: 1.,
            cursor: cursor.min(duration),
        };
        range.show(&editor);
        let store = ui.global::<Store>();
        let poster = store.get_selected_clip().thumbnail;
        let session = Session {
            strip,
            received: 0,
            cache: Default::default(),
            range,
            pending_scrub: false,
            info: None,
            preview: None,
            frames: Rc::new(VecModel::from(vec![poster; filmstrip::CELLS])),
            view: (0, duration),
        };
        session.show_view(&editor);
        self.editor = Some(session);
        store.set_bookmarks_open(false);
        editor.set_title(suggested_title(&clip.title).into());
        editor.set_quality(1);
        editor.set_size_index(0);
        editor.set_custom_size("25".into());
        editor.invoke_select_panel(EditorTab::Clip);
        editor.set_adjusted(false);
        editor.set_faders(Default::default());
        editor.set_track(0);
        editor.set_tracks(Default::default());
        editor.set_active(true);
        self.show_result(ui);
        self.player_interval(ui, 25);
    }

    pub(super) fn close_editor(&mut self, ui: &Dashboard) {
        let Some(mut edit) = self.editor.take() else {
            return;
        };
        let editor = ui.global::<Editor>();
        edit.preview = None;
        self.editor_retry.close_editor(edit.range.cursor);
        if ui.get_playback_ready()
            && let (Some(info), Some(player)) = (edit.info, &mut self.player)
        {
            let _ = player.select_audio(&info, 0, ui.get_muted());
        }
        editor.set_active(false);
        editor.set_ready(false);
        editor.set_frames(Default::default());
        if self.player.is_some() {
            self.player_interval(ui, 125);
        } else {
            self.player_timer.stop();
        }
    }

    pub(super) fn begin_editor_retry(&mut self) {
        if let Some(edit) = &self.editor {
            self.editor_retry = Retry::Opening(edit.range.cursor);
        }
    }

    pub(super) fn restore_editor_playback(&mut self, ui: &Dashboard) {
        use retry::Action;
        let Some(player) = &mut self.player else {
            return;
        };
        let cursor = self.editor.as_ref().map(|edit| edit.range.cursor);
        let track = self
            .editor
            .as_ref()
            .and_then(|edit| edit.info.as_ref())
            .map(|info| (info, ui.global::<Editor>().get_track()));
        let restoring = matches!(self.editor_retry, Retry::Opening(_)) && ui.get_playback_ready();
        let result = self
            .editor_retry
            .tick(ui.get_playback_ready(), cursor, track, |action| {
                match action {
                    Action::Hold => ui.set_playing(false),
                    Action::Pause => player.pause()?,
                    Action::Seek(seconds) => player.seek_seconds(seconds)?,
                    Action::RestoreMute => player.set_muted(ui.get_muted())?,
                    Action::Select((info, index)) => Self::select_track(ui, player, info, index),
                }
                Ok(())
            });
        if let Err(error) = result {
            self.fail_player(ui, error);
        } else if restoring && let Some(edit) = &mut self.editor {
            edit.pending_scrub = false;
        }
    }

    pub(super) fn tick_editor(&mut self, ui: &Dashboard) {
        let Some(edit) = &mut self.editor else { return };
        let editor = ui.global::<Editor>();
        // Drafts arrive before final frames. Publish at most one image per cell per tick.
        let mut pending = [const { None }; filmstrip::CELLS];
        while let Some(strip) = &edit.strip {
            let sample = match strip.samples.try_recv() {
                Ok(sample) => sample,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    edit.strip = None;
                    break;
                }
            };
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
                        .chain((info.audio.len() > 1).then(|| "Keep all tracks".into()))
                        .chain(["No audio".into()])
                        .collect::<Vec<_>>();
                    editor.set_tracks(ModelRc::new(VecModel::from(tracks)));
                    crop::setup(&editor, info.size);
                    mixer::reset(&editor, &info);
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
        // A replacement player starts at zero. Keep the draft's cursor until it is ready.
        if !ui.get_playback_ready() {
            if self.player.is_none() && edit.strip.is_none() {
                self.player_timer.stop();
            }
            return;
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
            let cursor = edit.range.playback_cursor(
                player.position(),
                || player.pause(),
                |at| player.seek_seconds(at),
            );
            self.update_playback_cursor(ui, cursor);
        }
    }

    fn update_playback_cursor(&mut self, ui: &Dashboard, cursor: Result<u64>) {
        let cursor = match cursor {
            Ok(cursor) => cursor,
            Err(error) => return self.fail_player(ui, error),
        };
        let Some(edit) = &mut self.editor else { return };
        edit.range.cursor = cursor;
        edit.range.show_cursor(&ui.global::<Editor>());
        if cursor > edit.view.1 || cursor < edit.view.0 {
            self.change_view(ui, View::Follow);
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
        if edit.strip.is_some() && !self.player_timer.running() {
            self.player_interval(ui, 25);
        }
    }

    fn preview_edit(&mut self, ui: &Dashboard, restart: bool) {
        let Some(edit) = &mut self.editor else { return };
        if edit.info.is_none() || !ui.get_playback_ready() {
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
        if let Some(edit) = &mut self.editor {
            edit.preview = None;
            if let Some(info) = &edit.info {
                mixer::show_tracks(&ui.global::<Editor>(), info, index);
            }
        }
        if !ui.get_playback_ready() {
            return;
        }
        if let (Some(info), Some(player)) = (
            self.editor.as_ref().and_then(|e| e.info.as_ref()),
            &mut self.player,
        ) {
            Self::select_track(ui, player, info, index);
        }
    }

    fn select_track(
        ui: &Dashboard,
        player: &mut crate::platform::player::Player,
        info: &Info,
        index: i32,
    ) {
        let preview = if mixer::route(&ui.global::<Editor>(), info, index).is_some() {
            info.audio.len()
        } else {
            match audio_selection(index, info.audio.len()) {
                Some(EditAudio::All) => 0,
                Some(EditAudio::Track(track)) => usize::from(track),
                None => info.audio.len(),
            }
        };
        if player.select_audio(info, preview, ui.get_muted()).is_err() {
            let _ = player.select_audio(info, info.audio.len(), true);
            message(
                ui,
                "The player can’t preview this track. The export will use your selection.",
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
    on!(on_adjust, |app, ui, i, level| app
        .borrow_mut()
        .adjust(&ui, Some((i, Some(level)))));
    on!(on_mute, |app, ui, i| app
        .borrow_mut()
        .adjust(&ui, Some((i, None))));
    on!(on_reset_mix, |app, ui| app.borrow_mut().adjust(&ui, None));
    on!(on_listen, |app, ui, index| app
        .borrow_mut()
        .listen(&ui, index));
    on!(on_save, |app, ui| app.borrow_mut().render_edit(
        &ui,
        clipp_protocol::EditOutput::Library {
            title: ui.global::<Editor>().get_title().trim().into()
        }
    ));
    on!(on_export_file, |app, ui, ext| output::export(
        app, &ui, &ext
    ));
    on!(on_copy, |app, ui| app
        .borrow_mut()
        .render_edit(&ui, clipp_protocol::EditOutput::Clipboard));
    on!(on_copy_original, |app, ui| app.borrow().copy_original(&ui));
    on!(on_cancel, |app, _ui| app.borrow_mut().cancel_render());
    on!(on_open_saved, |app, ui| app.borrow_mut().open_saved(&ui));
    on!(on_copy_last, |app, ui| app.borrow_mut().copy_last(&ui));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_mixer_uses_clip_levels_and_only_edits_the_render_request() -> Result<()> {
        use std::sync::mpsc;
        let ui = crate::test_dashboard()?;
        let (tx, jobs) = mpsc::sync_channel(2);
        let app = crate::app::bind_dashboard(&ui, None, tx, mpsc::channel().1);
        let store = ui.global::<Store>();
        ui.window().set_size(slint::LogicalSize::new(1170., 800.));
        ui.set_connected(true);
        ui.set_player_open(true);
        ui.set_playback_ready(true);
        store.set_playback_has_audio(true);
        store.set_playback_rate(1.);
        let image = if let Some(frame) = std::env::var_os("CLIPP_TEST_EDITOR_FRAME") {
            slint::Image::load_from_path(std::path::Path::new(&frame))?
        } else {
            slint::Image::default()
        };
        store.set_playback_frame(image.clone());
        store.set_selected_clip(crate::ClipCard {
            title: "Practice session".into(),
            thumbnail: image,
            ..Default::default()
        });
        app.borrow_mut().selected = Some(serde_json::from_value(serde_json::json!({
            "id": "test", "title": "Practice session", "kind": "clip",
            "path": "", "duration_ms": 18000, "created_ms": 0, "bytes": 0
        }))?);
        app.borrow_mut().start_editor(&ui, None, 4_000_000);
        let editor = ui.global::<Editor>();
        editor.set_ready(true);
        editor.set_tracks(ModelRc::new(VecModel::from(
            [
                "Recording mix",
                "Game",
                "Microphone",
                "Discord",
                "Keep all tracks",
                "No audio",
            ]
            .map(slint::SharedString::from)
            .to_vec(),
        )));
        let info = Info {
            size: Default::default(),
            frame_us: 33333.,
            audio: ["Recording mix", "Game", "Microphone", "Discord"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| ((i + 1) as u32, name.into()))
                .collect(),
            mix: clipp_protocol::mixer::RecordedMix {
                system: Some(100),
                sources: [100, 90, 70]
                    .into_iter()
                    .enumerate()
                    .map(|(i, level)| clipp_protocol::mixer::Source {
                        level,
                        grouped: i != 1,
                        pre_fader: true,
                    })
                    .collect(),
            },
            #[cfg(windows)]
            streams: 5,
        };
        ui.show()?;
        ui.window().take_snapshot()?;
        // The switch stays in place but Mixer needs an audio source.
        ui.move_and_click(1090., 227.);
        assert!(!editor.get_mixer_open());
        mixer::reset(&editor, &info);
        app.borrow_mut().editor.as_mut().unwrap().info = Some(info);
        ui.window().take_snapshot()?;
        ui.move_and_click(1090., 227.);
        assert!(editor.get_mixer_open());
        // A pointer click should leave Space available for playback.
        let played = Rc::new(std::cell::Cell::new(false));
        let toggle = played.clone();
        ui.on_play_toggle(move || toggle.set(true));
        ui.press_key(" ");
        assert!(played.get());
        ui.window().take_snapshot()?;
        // Cross from original playback to processed audio mid-drag. The
        // next movement must update gain before pointer release.
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = |x| slint::LogicalPosition::new(x, 368.);
        let button = PointerEventButton::Left;
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position: position(1002.),
            button,
        });
        for (x, expected) in [(1043., 150), (1067., 180)] {
            ui.window().dispatch_event(WindowEvent::PointerMoved {
                position: position(x),
            });
            ui.window().take_snapshot()?;
            assert!(mixer::levels(&editor)[0].abs_diff(expected) <= 3);
        }
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position: position(1067.),
            button,
        });
        let adjusted = mixer::levels(&editor);
        ui.move_and_click(972., 227.);
        assert!(!editor.get_mixer_open());
        assert!(editor.get_adjusted());
        ui.window().dispatch_event(WindowEvent::PointerExited);
        if let Some(path) = std::env::var_os("CLIPP_TEST_EDITOR_PNG") {
            crate::save_snapshot(
                std::path::Path::new(&path).with_extension("clip.png"),
                &ui.window().take_snapshot()?,
            )?;
        }
        ui.move_and_click(1090., 227.);
        assert!(editor.get_mixer_open());
        assert_eq!(mixer::levels(&editor), adjusted);
        ui.window().dispatch_event(WindowEvent::PointerExited);
        editor.invoke_reset_mix();
        assert!(!editor.get_adjusted());
        if let Some(path) = std::env::var_os("CLIPP_TEST_EDITOR_PNG") {
            crate::save_snapshot(&path, &ui.window().take_snapshot()?)?;
            ui.window().set_size(slint::LogicalSize::new(910., 640.));
            crate::save_snapshot(
                std::path::Path::new(&path).with_extension("small.png"),
                &ui.window().take_snapshot()?,
            )?;
        }
        assert_eq!(
            editor.get_visible_faders().iter().collect::<Vec<_>>(),
            [0, 1, 2, 4, 3]
        );
        editor.set_track(3);
        editor.invoke_listen(3);
        assert_eq!(
            editor.get_visible_faders().iter().collect::<Vec<_>>(),
            [0, 1, 4]
        );
        editor.set_track(0);
        editor.invoke_listen(0);
        assert_eq!(mixer::levels(&editor), [100, 100, 100, 90, 70]);
        editor.invoke_adjust(4, 140);
        editor.invoke_mute(3);
        editor.set_track(5);
        editor.invoke_listen(5);
        assert!(editor.get_mixer_open());
        assert_eq!(editor.get_visible_faders().row_count(), 0);
        editor.set_track(0);
        editor.invoke_listen(0);
        assert_eq!(editor.get_visible_faders().row_count(), 5);
        assert_eq!(mixer::levels(&editor), [100, 100, 100, 0, 140]);
        editor.invoke_mute(3);
        assert_eq!(mixer::levels(&editor)[3], 90);
        editor.invoke_reset_mix();
        assert_eq!(mixer::levels(&editor), [100, 100, 100, 90, 70]);
        assert!(!editor.get_adjusted());
        editor.invoke_adjust(0, 210);
        editor.invoke_mute(4);
        editor.set_track(4);
        editor.invoke_copy();
        let crate::platform::client::Job::Render(request, _) = jobs.try_recv()? else {
            panic!()
        };
        assert_eq!(request.audio, Some(EditAudio::All));
        assert_eq!(request.levels, [200, 100, 100, 90, 0]);
        assert!(jobs.try_recv().is_err());
        Ok(())
    }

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
    fn selection_end_seeks_only_after_pausing_and_reports_the_last_frame() -> Result<()> {
        let range = Range {
            end: 5_005_000,
            ..range()
        };
        assert_eq!(
            range.playback_cursor(4., || panic!("early pause"), |_| panic!("early seek"))?,
            4_000_000
        );
        let paused = std::cell::Cell::new(false);
        let mut sought = None;
        let cursor = range.playback_cursor(
            5.005,
            || {
                paused.set(true);
                Ok(())
            },
            |at| {
                assert!(paused.get());
                sought = Some(at);
                Ok(())
            },
        )?;
        assert_eq!(sought, Some(4.988317));
        assert_eq!(cursor, 4_988_317);
        Ok(())
    }

    #[test]
    fn selection_end_pause_failure_skips_seek_and_keeps_draft() -> Result<()> {
        check_selection_failure(
            || anyhow::bail!("pause failed"),
            |_| panic!("seek after failed pause"),
            "pause failed",
        )
    }

    #[test]
    fn selection_end_seek_failure_keeps_draft() -> Result<()> {
        check_selection_failure(|| Ok(()), |_| anyhow::bail!("seek failed"), "seek failed")
    }

    fn check_selection_failure(
        pause: impl FnOnce() -> Result<()>,
        seek: impl FnOnce(f64) -> Result<()>,
        error: &str,
    ) -> Result<()> {
        use crate::platform::client::Job;
        use clipp_protocol::{EditOutput, Quality};
        use std::sync::mpsc;

        let ui = crate::test_dashboard()?;
        let (tx, jobs) = mpsc::sync_channel(1);
        let app = crate::app::bind_dashboard(&ui, None, tx, mpsc::channel().1);
        let editor = ui.global::<Editor>();
        // An empty path forces retry to fail before any media can play.
        app.borrow_mut().selected = Some(serde_json::from_value(serde_json::json!({
            "id": "test", "title": "Original", "kind": "clip",
            "path": "", "duration_ms": 10010, "created_ms": 0, "bytes": 0
        }))?);
        app.borrow_mut().start_editor(&ui, None, 4_004_000);
        {
            let mut app = app.borrow_mut();
            let edit = app.editor.as_mut().unwrap();
            edit.range.start = 1_001_000;
            edit.range.end = 5_005_000;
            edit.range.frame = range().frame;
            edit.range.show(&editor);
            edit.view = (3_003_000, 4_504_500);
            edit.show_view(&editor);
            edit.info = Some(Info {
                size: Default::default(),
                frame_us: edit.range.frame,
                mix: Default::default(),
                audio: vec![(1, "Game".into())],
                #[cfg(windows)]
                streams: 2,
            });
        }
        editor.set_ready(true);
        editor.set_title("Unfinished trim".into());
        editor.set_quality(2);
        editor.set_tracks(ModelRc::new(VecModel::from(vec![
            "Game".into(),
            "No audio".into(),
        ])));
        editor.set_track(1);
        ui.set_playback_ready(true);
        ui.set_playing(true);
        ui.set_muted(true);
        let cursor = {
            let app = app.borrow();
            let edit = app.editor.as_ref().unwrap();
            edit.range.playback_cursor(5.1, pause, seek)
        };
        app.borrow_mut().update_playback_cursor(&ui, cursor);
        assert_eq!(ui.get_playback_error(), error);
        let check_draft = || {
            let app = app.borrow();
            let edit = app.editor.as_ref().unwrap();
            assert!(editor.get_active() && editor.get_ready());
            assert_eq!(editor.get_frames().row_count(), filmstrip::CELLS);
            assert!(!ui.get_playback_ready() && !ui.get_playing() && ui.get_muted());
            assert_eq!((edit.range.start, edit.range.end), (1_001_000, 5_005_000));
            assert_eq!(edit.view, (3_003_000, 4_504_500));
            assert_eq!(edit.range.cursor, 4_004_000);
            assert_eq!(editor.get_cursor(), 4.004);
            assert_eq!(editor.get_clock(), time(4_004_000));
            assert_eq!(editor.get_title(), "Unfinished trim");
            assert_eq!((editor.get_quality(), editor.get_track()), (2, 1));
        };
        check_draft();
        ui.invoke_dispatch();
        assert!(!app.borrow().player_timer.running());
        editor.invoke_preview();
        ui.global::<Store>().invoke_retry_playback();
        assert!(!ui.get_playback_error().is_empty());
        assert_ne!(ui.get_playback_error(), error);
        check_draft();
        editor.invoke_save();
        let Job::Render(request, _) = jobs.try_recv()? else {
            panic!("expected a render request");
        };
        assert_eq!((request.start_us, request.end_us), (1_001_000, 5_005_000));
        assert!(
            matches!(request.output, EditOutput::Library { title } if title == "Unfinished trim")
        );
        assert!(matches!(request.quality, Quality::Compact));
        assert_eq!(request.audio, None);
        editor.invoke_close();
        assert!(!editor.get_active() && !app.borrow().player_timer.running());
        Ok(())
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
