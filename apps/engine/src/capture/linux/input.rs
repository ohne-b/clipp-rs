use super::{Selector, frame::Frame, pipewire, pixels};
use anyhow::{Context, Result, ensure};
use std::sync::{Arc, Mutex};

enum Stream {
    X11(Box<pixels::Reader>),
    PipeWire(pipewire::Reader),
}

impl Stream {
    fn next(&mut self, first: bool) -> Result<Option<Frame>> {
        match self {
            Self::X11(reader) => reader.next().map(Some),
            Self::PipeWire(reader) => reader.next(first),
        }
    }
}

pub(in crate::capture) struct Input {
    stream: Mutex<Stream>,
    current: Mutex<Arc<Frame>>,
}

impl Input {
    pub fn open(selector: Selector, cursor: bool) -> Result<Self> {
        let mut stream = match selector {
            Selector::Display(_) | Selector::Window(_) => {
                Stream::X11(Box::new(pixels::Reader::open(selector, cursor)?))
            }
            Selector::PortalMonitor | Selector::PortalWindow => Stream::PipeWire(
                pipewire::Reader::open(selector == Selector::PortalWindow, cursor)?,
            ),
        };
        let frame = stream
            .next(true)?
            .context("No frames from selected source")?;
        selector.check()?;
        Ok(Self {
            stream: Mutex::new(stream),
            current: Mutex::new(Arc::new(frame)),
        })
    }

    pub(super) fn snapshot(&self) -> Arc<Frame> {
        self.current.lock().unwrap().clone()
    }

    pub(super) fn next(&self) -> Result<Arc<Frame>> {
        // Wayland can send only damage. Keep the last frame for still
        // images and screenshots without building a queue of old frames.
        let frame = self.stream.lock().unwrap().next(false)?;
        let mut current = self.current.lock().unwrap();
        if let Some(frame) = frame {
            ensure!(
                (frame.width, frame.height) == (current.width, current.height),
                "Source resolution changed. Restart capture"
            );
            *current = Arc::new(frame);
        }
        Ok(current.clone())
    }
}
