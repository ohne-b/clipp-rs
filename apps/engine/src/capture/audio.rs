use anyhow::{Context, Result, bail};
use clipp_protocol::Choice;
use cpal::{
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    collections::VecDeque,
    io::Write,
    process::ChildStdin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 48_000;
const BLOCK: usize = 480;
type Stereo = [f32; 2];

fn devices(output: bool) -> Result<Vec<Device>> {
    let host = cpal::default_host();
    Ok(if output {
        host.output_devices()?.collect()
    } else {
        host.input_devices()?.collect()
    })
}

pub(super) fn choices(output: bool) -> Vec<Choice> {
    let mut list = vec![
        Choice {
            id: String::new(),
            label: "Off".into(),
        },
        Choice {
            id: "default".into(),
            label: "Windows default".into(),
        },
    ];
    for device in devices(output).unwrap_or_default() {
        if let Ok(name) = device.name()
            && !list.iter().any(|e| e.id == name)
        {
            list.push(Choice {
                id: name.clone(),
                label: name,
            });
        }
    }
    list
}

struct Input {
    _stream: Stream,
    receiver: Receiver<Packet>,
    queue: VecDeque<Packet>,
}

struct Packet {
    start: u64,
    samples: Vec<Stereo>,
}

fn mix_packets(queue: &mut VecDeque<Packet>, start: u64, dst: &mut [Stereo]) {
    let end = start + dst.len() as u64;
    while let Some(p) = queue.front() {
        let packet_end = p.start + p.samples.len() as u64;
        if p.start >= end {
            break;
        }
        let from = p.start.max(start);
        let until = end.min(packet_end);
        for i in from..until {
            let frame = &mut dst[(i - start) as usize];
            let sample = p.samples[(i - p.start) as usize];
            frame[0] += sample[0];
            frame[1] += sample[1];
        }
        if packet_end > end {
            break;
        }
        queue.pop_front();
    }
}

fn stream<T>(
    device: &Device,
    cfg: &StreamConfig,
    sender: SyncSender<Packet>,
    origin: Instant,
    failure: Arc<Mutex<Option<String>>>,
) -> Result<Stream>
where
    T: SizedSample + Sample,
    f32: FromSample<T>,
{
    let channels = cfg.channels as usize;
    let rate = cfg.sample_rate.0;
    let mut phase = 0u32;
    let mut prior = [0.0; 2];
    let mut anchor: Option<(cpal::StreamInstant, u64)> = None;
    let mut previous_end = 0;
    Ok(device.build_input_stream(
        cfg,
        move |data: &[T], info| {
            // WASAPI timestamps the first sample, including after a silent loopback interval.
            let t = info.timestamp();
            let (stamp, base) = *anchor.get_or_insert_with(|| {
                let age = t.callback.duration_since(&t.capture).unwrap_or_default();
                let position = origin.elapsed().saturating_sub(age);
                (
                    t.capture,
                    (position.as_secs_f64() * RATE as f64).round() as u64,
                )
            });
            let elapsed = t.capture.duration_since(&stamp).unwrap_or_default();
            let measured = base + (elapsed.as_secs_f64() * RATE as f64).round() as u64;
            let start = if measured.abs_diff(previous_end) <= 2 {
                previous_end
            } else {
                measured
            };
            let mut block =
                Vec::with_capacity(data.len() / channels * RATE as usize / rate as usize + 1);
            for frame in data.chunks_exact(channels) {
                let left = f32::from_sample(frame[0]);
                let current = [
                    left,
                    frame.get(1).map(|&r| f32::from_sample(r)).unwrap_or(left),
                ];
                phase += RATE;
                while phase >= rate {
                    phase -= rate;
                    let f = 1.0 - phase as f32 / RATE as f32;
                    block.push([
                        prior[0] + f * (current[0] - prior[0]),
                        prior[1] + f * (current[1] - prior[1]),
                    ]);
                }
                prior = current;
            }
            previous_end = start + block.len() as u64;
            let _ = sender.try_send(Packet {
                start,
                samples: block,
            });
        },
        move |e| *failure.lock().unwrap() = Some(format!("Audio endpoint stopped: {e}")),
        None,
    )?)
}

impl Input {
    fn open(
        name: &str,
        output: bool,
        origin: Instant,
        failure: Arc<Mutex<Option<String>>>,
    ) -> Result<Self> {
        let device = if name == "default" {
            let host = cpal::default_host();
            if output {
                host.default_output_device()
            } else {
                host.default_input_device()
            }
        } else {
            devices(output)?
                .into_iter()
                .find(|d| d.name().ok().as_deref() == Some(name))
        }
        .with_context(|| format!("Audio endpoint '{name}' is unavailable"))?;
        let native = if output {
            device.default_output_config()?
        } else {
            device.default_input_config()?
        };
        let cfg = native.config();
        let (tx, receiver) = mpsc::sync_channel(12);
        let stream = match native.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &cfg, tx, origin, failure),
            SampleFormat::I16 => stream::<i16>(&device, &cfg, tx, origin, failure),
            SampleFormat::U16 => stream::<u16>(&device, &cfg, tx, origin, failure),
            SampleFormat::I32 => stream::<i32>(&device, &cfg, tx, origin, failure),
            format => bail!("Unsupported WASAPI format {format}"),
        }?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            receiver,
            queue: VecDeque::new(),
        })
    }
}

pub(super) struct Audio {
    stop: Arc<AtomicBool>,
    pub failure: Arc<Mutex<Option<String>>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Audio {
    pub fn start(
        mut pipe: ChildStdin,
        desktop: String,
        mic: String,
        origin: Instant,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let failure = Arc::new(Mutex::new(None));
        let (ready, init) = mpsc::sync_channel(1);
        let done = stop.clone();
        let error = failure.clone();
        let worker = thread::spawn(move || {
            let inputs = [(desktop, true), (mic, false)]
                .into_iter()
                .filter(|(name, _)| !name.is_empty())
                .map(|(name, output)| Input::open(&name, output, origin, error.clone()))
                .collect::<Result<Vec<_>>>();
            let mut inputs = match inputs {
                Ok(inputs) => {
                    if ready.send(Ok(())).is_err() {
                        return;
                    }
                    inputs
                }
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return;
                }
            };
            let mut next = origin + Duration::from_millis(40);
            let mut sample_index = 0;
            let mut bytes = [0u8; BLOCK * 4];
            while !done.load(Ordering::Acquire) {
                thread::sleep(next.saturating_duration_since(Instant::now()));
                let mut mix = [[0.0, 0.0]; BLOCK];
                for input in &mut inputs {
                    input.queue.extend(input.receiver.try_iter());
                    while input.queue.len() > 20 {
                        input.queue.pop_front();
                    }
                    mix_packets(&mut input.queue, sample_index, &mut mix);
                }
                for (frame, stereo) in bytes.chunks_exact_mut(4).zip(mix) {
                    for (ch, sample) in frame.chunks_exact_mut(2).zip(stereo) {
                        ch.copy_from_slice(
                            &((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes(),
                        );
                    }
                }
                if pipe.write_all(&bytes).is_err() {
                    break;
                }
                sample_index += BLOCK as u64;
                next += Duration::from_millis(10);
            }
        });
        init.recv_timeout(Duration::from_secs(8))
            .context("Opening WASAPI endpoint")??;
        Ok(Self {
            stop,
            failure,
            worker: Some(worker),
        })
    }
    pub fn signal(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.signal();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixing_keeps_timestamped_silence_and_spans_blocks() {
        let mut q = VecDeque::from([
            Packet {
                start: 2,
                samples: vec![[1., 0.5]; 3],
            },
            Packet {
                start: 7,
                samples: vec![[0.5, 1.]],
            },
        ]);
        let mut a = [[0., 0.]; 4];
        mix_packets(&mut q, 0, &mut a);
        assert_eq!(a, [[0., 0.], [0., 0.], [1., 0.5], [1., 0.5]]);
        let mut b = [[0., 0.]; 4];
        mix_packets(&mut q, 4, &mut b);
        assert_eq!(b, [[1., 0.5], [0., 0.], [0., 0.], [0.5, 1.]]);
        assert!(q.is_empty());
    }
}
