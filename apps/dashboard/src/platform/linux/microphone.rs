use anyhow::{Context, Result};
use gst::{ClockTime, State, prelude::*};
use gst_app::AppSink;

// Use the same PulseAudio source ID as recording, including on PipeWire.
pub struct Meter {
    pipeline: gst::Pipeline,
    sink: AppSink,
    bus: gst::Bus,
}

impl Meter {
    pub fn open(name: &str) -> Result<Self> {
        gst::init()?;
        let source = gst::ElementFactory::make("pulsesrc").build()?;
        if name != "default" {
            source.set_property("device", name);
        }
        let convert = gst::ElementFactory::make("audioconvert").build()?;
        let caps = gst::Caps::builder("audio/x-raw")
            .field("format", "F32LE")
            .field("channels", 1i32)
            .build();
        let sink = AppSink::builder()
            .caps(&caps)
            .max_buffers(8)
            .drop(true)
            .sync(false)
            .build();
        let pipeline = gst::Pipeline::new();
        let elements = [&source, &convert, sink.upcast_ref()];
        pipeline.add_many(elements)?;
        gst::Element::link_many(elements)?;
        let bus = pipeline.bus().context("Missing microphone bus")?;
        let meter = Self {
            pipeline,
            sink,
            bus,
        };
        meter.pipeline.set_state(State::Playing)?;
        Ok(meter)
    }

    pub fn error(&self) -> Option<String> {
        while let Some(message) = self.bus.pop() {
            if let gst::MessageView::Error(e) = message.view() {
                return Some(e.error().to_string());
            }
        }
        None
    }

    pub fn level(&self) -> Option<u32> {
        let mut peak = 0f32;
        while let Some(sample) = self.sink.try_pull_sample(ClockTime::ZERO) {
            let buffer = sample.buffer()?.map_readable().ok()?;
            for bytes in buffer.as_slice().chunks_exact(4) {
                peak = peak.max(f32::from_le_bytes(bytes.try_into().ok()?).abs());
            }
        }
        (!self.sink.is_eos()).then_some((peak.min(1.) * 100.).round() as u32)
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(State::Null);
    }
}
