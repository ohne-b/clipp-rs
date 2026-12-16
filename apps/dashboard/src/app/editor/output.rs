use super::{App, Dashboard, Editor, message};
use crate::{
    features::library::export_name,
    platform::{client::Job, dialogs},
};
use arboard::SetExtWindows;
use clipp_protocol::{ClipEdit, Command, EditOutput, Quality, RenderState, RenderStatus};
use slint::{ComponentHandle, Model};
use std::{
    cell::RefCell,
    ffi::OsStr,
    path::{Path, PathBuf},
};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

#[derive(Default)]
pub(in crate::app) struct Output {
    pending: Option<(u32, u64)>,
    clipboard_sequence: Option<u32>,
    last_copy: Option<PathBuf>,
    saved: Option<String>,
}

fn copy_file(path: &Path) -> bool {
    path.is_file()
        && arboard::Clipboard::new()
            .and_then(|mut clipboard| {
                clipboard
                    .set()
                    .exclude_from_history()
                    .exclude_from_cloud()
                    .file_list(&[path])
            })
            .is_ok()
}

pub(super) fn export(app: &RefCell<App>, ui: &Dashboard) {
    let Some(clip) = app.borrow().selected.clone() else {
        return;
    };
    let name = export_name(&ui.global::<Editor>().get_title(), clip.created_ms, false);
    match dialogs::export_destination(ui, OsStr::new(&name), false) {
        Ok(Some(path)) => {
            let mut app = app.borrow_mut();
            if app.selected.as_ref().is_some_and(|c| c.id == clip.id) {
                app.render_edit(ui, EditOutput::Export { path });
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
    pub(super) fn clear_result(&mut self, ui: &Dashboard) {
        let editor = ui.global::<Editor>();
        self.render.last_copy = None;
        self.render.saved = None;
        editor.set_saved(false);
        editor.set_copy_ready(false);
        editor.set_error(false);
        editor.set_result(Default::default());
    }

    pub(super) fn render_edit(&mut self, ui: &Dashboard, output: EditOutput) {
        let editor = ui.global::<Editor>();
        if editor.get_rendering() || !editor.get_ready() {
            return;
        }
        self.clear_result(ui);
        let (Some(clip), Some(edit)) = (&self.selected, &self.editor) else {
            return;
        };
        let limit_mb = match size_limit(editor.get_size_index(), &editor.get_custom_size()) {
            Ok(limit) => limit,
            Err(e) => return feedback(ui, e, true),
        };
        let audio = editor.get_track().max(0) as usize;
        let copy = matches!(output, EditOutput::Clipboard);
        let request = ClipEdit {
            id: clip.id.clone(),
            output,
            limit_mb,
            start_us: edit.range.start,
            end_us: edit.range.end,
            audio: (audio + 1 < editor.get_tracks().row_count()).then_some(audio as u8),
            quality: match editor.get_quality() {
                0 => Quality::High,
                2 => Quality::Compact,
                _ => Quality::Balanced,
            },
        };
        if self.send(ui, Job::Render(Box::new(request))) {
            editor.set_rendering(true);
            editor.set_progress(0);
            self.render.clipboard_sequence = copy.then(|| unsafe { GetClipboardSequenceNumber() });
        }
    }

    pub(in crate::app) fn render_accepted(
        &mut self,
        ui: &Dashboard,
        result: Result<(u32, u64), String>,
    ) {
        match result {
            Ok(key) => self.render.pending = Some(key),
            Err(e) => {
                self.render.clipboard_sequence = None;
                ui.global::<Editor>().set_rendering(false);
                feedback(ui, &e, true);
            }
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
        let Some(key) = self.render.pending else {
            return;
        };
        let state = status
            .filter(|s| key == (pid, s.token))
            .map(|s| s.state)
            .unwrap_or_else(|| {
                RenderState::Failed(
                    "The recorder lost the render job. Check the destination.".into(),
                )
            });
        if let RenderState::Running(percent) = state {
            editor.set_progress(i32::from(percent));
            return;
        }
        self.render.pending = None;
        editor.set_rendering(false);
        let sequence = self.render.clipboard_sequence.take();
        match state {
            RenderState::Saved(id) => {
                self.render.saved = Some(id);
                editor.set_saved(true);
                feedback(ui, "Saved to Library", false);
            }
            RenderState::Exported => feedback(ui, "Exported MP4", false),
            RenderState::Cancelled => feedback(ui, "Render cancelled", false),
            RenderState::Clipboard(path) => {
                self.render.last_copy = Some(path);
                if sequence == Some(unsafe { GetClipboardSequenceNumber() }) {
                    self.copy_last(ui);
                } else {
                    editor.set_copy_ready(true);
                    feedback(ui, "Clipboard changed. Your file is ready to copy.", false);
                }
            }
            RenderState::Failed(e) => feedback(ui, &e, true),
            _ => {}
        }
    }

    pub(super) fn cancel_render(&self, ui: &Dashboard) {
        if let Some((_, token)) = self.render.pending {
            self.request(ui, Command::CancelRender { token });
        }
    }

    pub(super) fn open_saved(&mut self, ui: &Dashboard) {
        if let Some(id) = self.render.saved.take() {
            self.open(ui, &id);
        }
    }

    pub(super) fn copy_last(&mut self, ui: &Dashboard) {
        let copied = self.render.last_copy.as_deref().is_some_and(copy_file);
        let editor = ui.global::<Editor>();
        editor.set_copy_ready(!copied);
        if copied {
            editor.set_result(Default::default());
            editor.set_error(false);
            if editor.get_active() {
                super::copy_tick::play(ui);
            }
        } else {
            feedback(ui, "Couldn’t copy the file. Try again.", true);
        }
    }

    pub(super) fn copy_original(&self, ui: &Dashboard) {
        if self
            .selected
            .as_ref()
            .is_some_and(|clip| !clip.trashed && copy_file(&clip.path))
        {
            super::copy_tick::play(ui);
        } else {
            message(
                ui,
                "Couldn’t copy the file. Check the original and try again.",
            );
        }
    }
}

fn feedback(ui: &Dashboard, text: &str, error: bool) {
    let editor = ui.global::<Editor>();
    if editor.get_active() {
        editor.set_result(text.into());
        editor.set_error(error);
    } else {
        message(ui, text);
    }
}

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
