use super::{App, Dashboard, Editor, crop, message};
use crate::{
    features::library::export_name,
    platform::{
        client::{Job, RenderHandle},
        clipboard, dialogs,
    },
};
use clipp_protocol::{ClipEdit, EditOutput, Quality, RenderState, RenderStatus};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
};

pub(in crate::app) struct Output {
    pending: Option<Pending>,
    // The player can close or switch clips while a render is in flight.
    ready: HashMap<String, Action>,
    sequence: fn() -> Option<u32>,
    copy_file: fn(&Path) -> bool,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            pending: None,
            ready: HashMap::new(),
            sequence: clipboard::sequence,
            copy_file: clipboard::file,
        }
    }
}

struct Pending {
    source: String,
    key: Option<(u32, u64)>,
    handle: RenderHandle,
    destination: Destination,
}

enum Destination {
    Library,
    Export(&'static str),
    Clipboard(Option<u32>),
}

enum Action {
    Open(String),
    Copy(PathBuf),
}

impl Action {
    fn message(&self) -> &'static str {
        match self {
            Self::Open(_) => "Saved to Library",
            Self::Copy(_) => "Your file is ready to copy.",
        }
    }
}

pub(super) fn export(app: &RefCell<App>, ui: &Dashboard, ext: &str) {
    let (id, created_ms) = {
        let app = app.borrow();
        let Some(clip) = &app.selected else { return };
        (clip.id.clone(), clip.created_ms)
    };
    let name = export_name(&ui.global::<Editor>().get_title(), created_ms, ext);
    match dialogs::export_destination(ui, OsStr::new(&name), ext) {
        Ok(Some(path)) => {
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            {
                return message(ui, format!("Choose a file ending in .{ext}"));
            }
            let mut app = app.borrow_mut();
            if app.selected.as_ref().is_some_and(|clip| clip.id == id) {
                let output = if ext == "mp4" {
                    EditOutput::Export { path }
                } else {
                    EditOutput::Audio { path }
                };
                app.render_edit(ui, output);
            }
        }
        Ok(None) => {}
        Err(e) => message(ui, e.to_string()),
    }
}

fn size_limit(index: i32, custom: &str) -> Result<Option<u32>, &'static str> {
    match index {
        0 => Ok(None),
        1 => Ok(Some(10)),
        2 => Ok(Some(25)),
        3 => Ok(Some(50)),
        4 => Ok(Some(100)),
        _ => custom
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=4096).contains(n))
            .map(Some)
            .ok_or("Enter a size from 1 to 4096 MB."),
    }
}

impl App {
    fn current_action(&self) -> Option<&Action> {
        self.editor.as_ref()?;
        self.render.ready.get(&self.selected.as_ref()?.id)
    }

    pub(super) fn show_result(&self, ui: &Dashboard) {
        let editor = ui.global::<Editor>();
        let action = self.current_action();
        editor.set_saved(matches!(action, Some(Action::Open(_))));
        editor.set_copy_ready(matches!(action, Some(Action::Copy(_))));
        editor.set_error(false);
        editor.set_result(action.map_or("", Action::message).into());
    }

    pub(super) fn render_edit(&mut self, ui: &Dashboard, output: EditOutput) {
        let editor = ui.global::<Editor>();
        if self.render.pending.is_some() || !editor.get_ready() {
            return;
        }
        let (Some(clip), Some(edit)) = (&self.selected, &self.editor) else {
            return;
        };
        let (limit_mb, crop) = if matches!(output, EditOutput::Audio { .. }) {
            (None, None)
        } else {
            match size_limit(editor.get_size_index(), &editor.get_custom_size()) {
                Ok(limit) => (limit, crop::request(&editor)),
                Err(e) => return self.feedback(ui, &clip.id, e, true),
            }
        };
        let count = edit.info.as_ref().map_or(0, |info| info.audio.len());
        let destination = match output {
            EditOutput::Library { .. } => Destination::Library,
            EditOutput::Export { .. } => Destination::Export("Exported MP4"),
            EditOutput::Audio { .. } => Destination::Export("Exported audio"),
            EditOutput::Clipboard => Destination::Clipboard((self.render.sequence)()),
        };
        let audio = super::audio_selection(editor.get_track(), count);
        let request = ClipEdit {
            id: clip.id.clone(),
            crop,
            output,
            limit_mb,
            start_us: edit.range.start,
            end_us: edit.range.end,
            audio,
            levels: if editor.get_adjusted() && audio.is_some() {
                super::mixer::levels(&editor)
            } else {
                vec![]
            },
            quality: match editor.get_quality() {
                0 => Quality::High,
                2 => Quality::Compact,
                _ => Quality::Balanced,
            },
        };
        let handle = RenderHandle::default();
        if self.send(ui, Job::Render(Box::new(request), handle.clone())) {
            self.render.pending = Some(Pending {
                source: clip.id.clone(),
                key: None,
                handle,
                destination,
            });
            self.show_result(ui);
            editor.set_rendering(true);
            editor.set_progress(0);
        }
    }

    pub(in crate::app) fn render_accepted(
        &mut self,
        ui: &Dashboard,
        result: Result<Option<(u32, u64)>, String>,
    ) {
        let Some(pending) = &mut self.render.pending else {
            return;
        };
        match result {
            Ok(Some(key)) => pending.key = Some(key),
            Ok(None) => self.finish_render(ui, RenderState::Cancelled),
            Err(e) => self.finish_render(ui, RenderState::Failed(e)),
        }
    }

    pub(in crate::app) fn render_status(
        &mut self,
        ui: &Dashboard,
        pid: u32,
        status: Option<RenderStatus>,
    ) {
        let editor = ui.global::<Editor>();
        editor.set_supported(status.is_some());
        let Some(key) = self.render.pending.as_ref().and_then(|job| job.key) else {
            return;
        };
        let state = status
            .filter(|s| key == (pid, s.token))
            .map_or(RenderState::Idle, |s| s.state);
        if let RenderState::Running(percent) = state {
            editor.set_progress(i32::from(percent));
            return;
        }
        self.finish_render(ui, state);
    }

    fn finish_render(&mut self, ui: &Dashboard, state: RenderState) {
        let Some(job) = self.render.pending.take() else {
            return;
        };
        ui.global::<Editor>().set_rendering(false);
        let source = job.source;
        let (action, auto_copy) = match (state, job.destination) {
            (RenderState::Saved(id), Destination::Library) => (Action::Open(id), false),
            (RenderState::Clipboard(path), Destination::Clipboard(initial)) => (
                Action::Copy(path),
                initial.is_some() && initial == (self.render.sequence)(),
            ),
            (RenderState::Exported, Destination::Export(text)) => {
                self.render.ready.remove(&source);
                if self.editing(&source) {
                    self.show_result(ui);
                }
                return self.feedback(ui, &source, text, false);
            }
            (state, _) => {
                let (text, error) = match &state {
                    RenderState::Cancelled => ("Render cancelled", false),
                    RenderState::Failed(e) => (e.as_str(), true),
                    _ => (
                        "The recorder lost the render job. Check the destination.",
                        true,
                    ),
                };
                // Keep the previous action and its label together. Report a
                // failed replacement separately from the still usable result.
                if self.render.ready.contains_key(&source) {
                    message(ui, text);
                } else {
                    self.feedback(ui, &source, text, error);
                }
                return;
            }
        };
        let text = action.message();
        self.render.ready.insert(source.clone(), action);
        if auto_copy {
            self.copy_result(ui, &source);
        } else if self.editing(&source) {
            self.show_result(ui);
        } else {
            message(ui, text);
        }
    }

    pub(super) fn cancel_render(&mut self) {
        let Some(job) = &mut self.render.pending else {
            return;
        };
        // A late cancellation can race publication. Never auto-copy after Cancel.
        if let Destination::Clipboard(initial) = &mut job.destination {
            *initial = None;
        }
        job.handle.cancel(&self.jobs);
    }

    pub(super) fn open_saved(&mut self, ui: &Dashboard) {
        if let Some(Action::Open(id)) = self.current_action() {
            let id = id.clone();
            self.open(ui, &id);
        }
    }

    pub(in crate::app) fn saved_clip_opened(&mut self, id: &str) {
        if let Some(clip) = &self.selected
            && matches!(self.render.ready.get(&clip.id), Some(Action::Open(saved)) if saved == id)
        {
            self.render.ready.remove(&clip.id);
        }
    }

    pub(super) fn copy_last(&mut self, ui: &Dashboard) {
        if self.editor.is_some()
            && let Some(clip) = &self.selected
        {
            let source = clip.id.clone();
            self.copy_result(ui, &source);
        }
    }

    fn copy_result(&mut self, ui: &Dashboard, source: &str) {
        let Some(Action::Copy(path)) = self.render.ready.get(source) else {
            return;
        };
        if (self.render.copy_file)(path) {
            self.render.ready.remove(source);
            if self.editing(source) {
                self.show_result(ui);
                super::copy_tick::play(ui);
            }
        } else {
            if self.editing(source) {
                self.show_result(ui);
            }
            self.feedback(ui, source, "Couldn’t copy the file. Try again.", true);
        }
    }

    pub(super) fn copy_original(&self, ui: &Dashboard) {
        if self
            .selected
            .as_ref()
            .is_some_and(|clip| !clip.trashed && clipboard::file(&clip.path))
        {
            super::copy_tick::play(ui);
        } else {
            message(
                ui,
                "Couldn’t copy the file. Check the original and try again.",
            );
        }
    }

    fn editing(&self, source: &str) -> bool {
        self.editor.is_some() && self.selected.as_ref().is_some_and(|clip| clip.id == source)
    }

    fn feedback(&self, ui: &Dashboard, source: &str, text: &str, error: bool) {
        if self.editing(source) {
            let editor = ui.global::<Editor>();
            editor.set_result(text.into());
            editor.set_error(error);
        } else {
            message(ui, text);
        }
    }
}

#[cfg(test)]
mod lifecycle;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn size_choices_never_silently_remove_a_limit() {
        assert_eq!(size_limit(0, ""), Ok(None));
        assert_eq!(size_limit(1, ""), Ok(Some(10)));
        assert_eq!(size_limit(5, " 9 "), Ok(Some(9)));
        for input in ["", "-1", "0", "1.5", "4097"] {
            assert!(size_limit(5, input).is_err());
        }
    }
}
