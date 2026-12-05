use anyhow::{Context, Result, bail};
use cpal::{
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

pub(crate) struct Meter {
    _stream: Stream,
    peak: Arc<AtomicU32>,
}

impl Meter {
    pub fn open(name: &str) -> Result<Self> {
        let host = cpal::default_host();
        let device = if name == "default" {
            host.default_input_device()
        } else {
            host.input_devices()?
                .find(|d| d.name().ok().as_deref() == Some(name))
        }
        .context("Choose an available microphone")?;
        let native = device.default_input_config()?;
        let peak = Arc::new(AtomicU32::new(0));
        fn stream<T: SizedSample + Sample>(
            device: &Device,
            cfg: &StreamConfig,
            peak: Arc<AtomicU32>,
        ) -> Result<Stream>
        where
            f32: FromSample<T>,
        {
            let error = peak.clone();
            Ok(device.build_input_stream(
                cfg,
                move |data: &[T], _| {
                    let level = data
                        .iter()
                        .fold(0.0f32, |max, &s| max.max(f32::from_sample(s).abs()));
                    peak.fetch_max((level.min(1.) * 100.0).round() as u32, Ordering::Relaxed);
                },
                move |_| {
                    error.store(u32::MAX, Ordering::Relaxed);
                },
                None,
            )?)
        }
        let cfg = native.config();
        let meter = match native.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &cfg, peak.clone()),
            SampleFormat::I16 => stream::<i16>(&device, &cfg, peak.clone()),
            SampleFormat::I32 => stream::<i32>(&device, &cfg, peak.clone()),
            SampleFormat::U16 => stream::<u16>(&device, &cfg, peak.clone()),
            f => bail!("Unsupported microphone format {f}"),
        }?;
        meter.play()?;
        Ok(Self {
            _stream: meter,
            peak,
        })
    }
    pub fn level(&self) -> Option<u32> {
        let v = self.peak.swap(0, Ordering::Relaxed);
        (v <= 100).then_some(v)
    }
}
