//! Keep native size and input events flowing when the software renderer
//! cannot finish one library repaint before the next resize arrives.
use crate::{AppPage, Dashboard};
use slint::{
    ComponentHandle, Timer, TimerMode,
    winit_030::{WinitWindowAccessor, winit::event::WindowEvent},
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const FAST_FRAME: Duration = Duration::from_micros(8_333);
const FRAME: Duration = Duration::from_micros(16_000);

#[derive(Default)]
pub(super) struct Resize {
    pending: bool,
    painted: Option<Instant>,
    busy: Rc<Cell<bool>>,
    measure: Timer,
    trailing: Timer,
}

impl Resize {
    pub(super) fn defer(&mut self, ui: &Dashboard, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Resized(size) => {
                self.pending = size.width > 0 && size.height > 0;
                return false;
            }
            WindowEvent::RedrawRequested if self.pending => (),
            _ => return false,
        }
        if ui.get_player_open() || ui.get_page() == AppPage::Settings || !ui.get_library_ready() {
            self.pending = false;
            self.trailing.stop();
            self.painted = None;
            return false;
        }
        // Never skip the size event itself. Collapse paints only after a slow
        // frame, with a fixed deadline that further resizes cannot postpone.
        if self.busy.get()
            && let Some(last) = self.painted
            && let Some(left) = FRAME.checked_sub(last.elapsed())
        {
            if !self.trailing.running() {
                let weak = ui.as_weak();
                self.trailing.start(TimerMode::SingleShot, left, move || {
                    if let Some(ui) = weak.upgrade() {
                        // Bypass Slint's pending-redraw flag for a deferred paint.
                        ui.window().with_winit_window(|w| w.request_redraw());
                    }
                });
            }
            return true;
        }
        self.trailing.stop();
        self.pending = false;
        let start = Instant::now();
        self.painted = Some(start);
        let busy = self.busy.clone();
        self.measure
            .start(TimerMode::SingleShot, Duration::ZERO, move || {
                busy.set(start.elapsed() > FAST_FRAME);
            });
        false
    }
}
