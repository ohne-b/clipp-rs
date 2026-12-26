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
    _stop: std::sync::mpsc::Sender<()>,
    error: std::sync::mpsc::Receiver<String>,
    peak: Arc<AtomicU32>,
}

impl Meter {
    pub fn open(name: &str) -> Result<Self> {
        let peak = Arc::new(AtomicU32::new(0));
        let level = peak.clone();
        let name = name.to_owned();
        let (stop, closed) = std::sync::mpsc::channel();
        let (report, error) = std::sync::mpsc::channel();
        // Keep construction, playback and destruction on the same worker.
        // Dropping the sender stops the test, even while the driver is opening.
        std::thread::Builder::new()
            .name("mic-test".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    let stream = Self::prepare(&name, level)?;
                    if closed
                        .try_recv()
                        .is_err_and(|e| e == std::sync::mpsc::TryRecvError::Empty)
                    {
                        stream.play()?;
                        let _ = closed.recv();
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    let _ = report.send(e.to_string());
                }
            })?;
        Ok(Self {
            _stop: stop,
            peak,
            error,
        })
    }

    fn prepare(name: &str, peak: Arc<AtomicU32>) -> Result<Stream> {
        let host = cpal::default_host();
        let device = if name == "default" {
            host.default_input_device()
        } else {
            host.input_devices()?
                .find(|d| d.name().ok().as_deref() == Some(name))
        }
        .context("Choose an available microphone")?;
        let native = device.default_input_config()?;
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
        Ok(meter)
    }
    pub fn error(&self) -> Option<String> {
        self.error.try_recv().ok()
    }
    pub fn level(&self) -> Option<u32> {
        let v = self.peak.swap(0, Ordering::Relaxed);
        (v <= 100).then_some(v)
    }
}
