//! Read only the PipeWire stream granted by the desktop portal.
use super::{
    frame::Frame,
    portal::{Share, Target},
};
use anyhow::{Context, Result, bail, ensure};
use gst::prelude::*;
use std::{
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

pub(super) struct Reader {
    pipeline: gst::Pipeline,
    sink: gst_app::AppSink,
    share: Share,
}

impl Reader {
    pub fn open(window: bool, cursor: bool) -> Result<Self> {
        gst::init()?;
        let share = Share::open(window, cursor)?;
        let source = gst::ElementFactory::make("pipewiresrc")
            .property("fd", share.remote.as_raw_fd())
            .build()
            .context("Install the GStreamer PipeWire plugin")?;
        // A compositor may stop producing the node without closing its
        // D-Bus session. End capture even if the last frame was stationary.
        if source.has_property("on-disconnect") {
            source.set_property_from_str("on-disconnect", "eos");
        }
        // A grant can go stale between the dialog and stream creation.
        // Never let session policy link another video source in its place.
        source.set_property(
            "stream-properties",
            gst::Structure::builder("props")
                .field("node.dont-fallback", true)
                .field("node.dont-move", true)
                .field("node.dont-reconnect", true)
                .build(),
        );
        match share.target {
            Target::Serial(serial) => {
                ensure!(
                    source.has_property("target-object"),
                    "Update the GStreamer PipeWire plugin to select a stream by serial"
                );
                source.set_property("target-object", serial.to_string());
            }
            Target::Node(id) => source.set_property("path", id.to_string()),
        }
        let convert = gst::ElementFactory::make("videoconvert").build()?;
        let sink = gst_app::AppSink::builder()
            .caps(
                &gst::Caps::builder("video/x-raw")
                    .field("format", "BGRx")
                    .build(),
            )
            .max_buffers(1)
            .drop(true)
            .sync(false)
            .build();
        let pipeline = gst::Pipeline::new();
        let elements = [&source, &convert, sink.upcast_ref()];
        pipeline.add_many(elements)?;
        gst::Element::link_many(elements)?;
        let result = Self {
            pipeline,
            sink,
            share,
        };
        result
            .pipeline
            .set_state(gst::State::Playing)
            .context("Start the selected PipeWire video source")?;
        Ok(result)
    }

    pub fn next(&self, first: bool) -> Result<Option<Frame>> {
        // A compositor may revoke the grant before it sends the first frame.
        // Check for that between short waits, then switch to nonblocking reads.
        if first {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(frame) = self.pull(gst::ClockTime::from_mseconds(50))? {
                    return Ok(Some(frame));
                }
            }
            return Ok(None);
        }
        self.pull(gst::ClockTime::ZERO)
    }

    fn pull(&self, wait: gst::ClockTime) -> Result<Option<Frame>> {
        self.share.check()?;
        let sample = self.sink.try_pull_sample(wait);
        if let Some(bus) = self.pipeline.bus() {
            while let Some(message) = bus.pop() {
                match message.view() {
                    gst::MessageView::Error(e) => bail!("PipeWire: {}", e.error()),
                    gst::MessageView::Eos(_) => bail!("The selected source stopped sharing"),
                    _ => {}
                }
            }
        }
        ensure!(!self.sink.is_eos(), "Screen sharing ended");
        self.share.check()?;
        sample.map(Frame::from_sample).transpose()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
