use anyhow::{Context, Result, bail};
use clipp_protocol::{Choice, Settings};
use cpal::{
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    collections::VecDeque,
    io::Write,
    process::ChildStdin,
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

mod applications;
mod denoise;
pub(super) use applications::active_applications;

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
    if output {
        list.push(Choice {
            id: clipp_protocol::APPLICATION_AUDIO.into(),
            label: "Specific applications".into(),
        });
    }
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

fn mix_packets(
    queue: &mut VecDeque<Packet>,
    start: u64,
    dst: &mut [Stereo],
    gain: f32,
    mono: bool,
) {
    let end = start + dst.len() as u64;
    let mut cursor = start;
    while let Some(p) = queue.front() {
        let packet_end = p.start + p.samples.len() as u64;
        if p.start >= end {
            break;
        }
        let from = p.start.max(cursor);
        let until = end.min(packet_end);
        for i in from..until {
            let frame = &mut dst[(i - start) as usize];
            let [left, right] = p.samples[(i - p.start) as usize];
            if mono {
                let center = (left + right) * 0.5 * gain;
                frame[0] += center;
                frame[1] += center;
            } else {
                frame[0] += left * gain;
                frame[1] += right * gain;
            }
        }
        cursor = cursor.max(until);
        if packet_end > end {
            break;
        }
        queue.pop_front();
    }
}

#[derive(Default)]
struct Resampler {
    end: Option<u64>,
    phase: f64,
    previous: Stereo,
}

impl Resampler {
    fn packet<T>(&mut self, data: &[T], channels: usize, rate: u32, measured: u64) -> Packet
    where
        T: Sample,
        f32: FromSample<T>,
    {
        let contiguous = self
            .end
            .filter(|end| measured.abs_diff(*end) <= u64::from(RATE / 200));
        let start = contiguous.unwrap_or(measured);
        // Correct small device-clock errors gradually. Inserting a gap at each callback clicks.
        let drift = (measured as f64 - start as f64).clamp(-96.0, 96.0);
        let output_rate = f64::from(RATE) + drift;
        if contiguous.is_none() {
            self.phase = 0.0;
        }
        let mut samples =
            Vec::with_capacity(data.len() / channels * RATE as usize / rate as usize + 2);
        for (index, frame) in data.chunks_exact(channels).enumerate() {
            let left = f32::from_sample(frame[0]);
            let current = [
                left,
                frame.get(1).map(|&r| f32::from_sample(r)).unwrap_or(left),
            ];
            if contiguous.is_none() && index == 0 {
                self.previous = current;
            }
            self.phase += output_rate;
            while self.phase >= f64::from(rate) {
                self.phase -= f64::from(rate);
                let f = (1.0 - self.phase / output_rate) as f32;
                samples.push([
                    self.previous[0] + f * (current[0] - self.previous[0]),
                    self.previous[1] + f * (current[1] - self.previous[1]),
                ]);
            }
            self.previous = current;
        }
        self.end = Some(start + samples.len() as u64);
        Packet { start, samples }
    }
}

fn stream<T>(
    device: &Device,
    cfg: &StreamConfig,
    sender: SyncSender<Packet>,
    origin: Instant,
    failure: Arc<Mutex<Option<String>>>,
    talk_key: u16,
) -> Result<Stream>
where
    T: SizedSample + Sample,
    f32: FromSample<T>,
{
    let channels = cfg.channels as usize;
    let rate = cfg.sample_rate.0;
    let mut anchor: Option<(cpal::StreamInstant, u64)> = None;
    let mut resampler = Resampler::default();
    let mut key_was_down = false;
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
            if talk_key != 0 {
                let down = unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(i32::from(
                        talk_key,
                    ))
                } < 0;
                let audible = down && key_was_down;
                key_was_down = down;
                if !audible {
                    resampler = Resampler::default();
                    return;
                }
            }
            let _ = sender.try_send(resampler.packet(data, channels, rate, measured));
        },
        move |e| *failure.lock().unwrap() = Some(format!("Audio endpoint stopped: {e}")),
        None,
    )?)
}

impl Input {
    fn open(
        name: &str,
        output: bool,
        key: u16,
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
        let (tx, receiver) = mpsc::sync_channel(64);
        let stream = match native.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &cfg, tx, origin, failure, key),
            SampleFormat::I16 => stream::<i16>(&device, &cfg, tx, origin, failure, key),
            SampleFormat::U16 => stream::<u16>(&device, &cfg, tx, origin, failure, key),
            SampleFormat::I32 => stream::<i32>(&device, &cfg, tx, origin, failure, key),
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
    pub(super) game: Arc<Mutex<Option<std::path::PathBuf>>>,
    stop: Arc<OnceLock<Instant>>,
    pub failure: Arc<Mutex<Option<String>>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Audio {
    pub fn start(
        mut pipe: ChildStdin,
        settings: &Settings,
        origin: Instant,
        initial_game: Option<std::path::PathBuf>,
    ) -> Result<Self> {
        let stop = Arc::new(OnceLock::<Instant>::new());
        let failure = Arc::new(Mutex::new(None));
        let (ready, init) = mpsc::sync_channel(1);
        let done = stop.clone();
        let error = failure.clone();
        let options = settings.recording_options.unwrap_or_default();
        let prefs = settings.preferences.clone().unwrap_or_default();
        let denoise = !settings.microphone.is_empty()
            && settings.encoding.unwrap_or_default().suppress_mic_noise;
        let game = Arc::new(Mutex::new(initial_game));
        let tracked_game = game.clone();
        let process_capture = settings.desktop_audio == clipp_protocol::APPLICATION_AUDIO;
        let sources = [
            (
                settings.desktop_audio.clone(),
                true,
                options.system_volume,
                false,
            ),
            (
                settings.microphone.clone(),
                false,
                options.mic_volume,
                options.mono_mic,
            ),
        ];
        let worker = thread::spawn(move || {
            let inputs = sources
                .into_iter()
                .filter(|(name, output, ..)| !name.is_empty() && !(*output && process_capture))
                .map(|(name, output, volume, mono)| {
                    let input = Input::open(
                        &name,
                        output,
                        if output { 0 } else { prefs.talk_key },
                        origin,
                        error.clone(),
                    )?;
                    Ok((input, f32::from(volume) / 100.0, mono, output))
                })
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
            let mut apps = if process_capture {
                Some(applications::ProcessMix::new(
                    prefs.applications,
                    tracked_game,
                    prefs.game_volume,
                    origin,
                ))
            } else {
                None
            };
            let tracks = if prefs.separate_tracks { 3 } else { 1 };
            let mut filter = denoise.then(denoise::MicFilter::new);
            let mut next = origin + Duration::from_millis(80);
            let mut sample_index = 0;
            let mut bytes = vec![0u8; BLOCK * 4 * tracks];
            loop {
                thread::sleep(next.saturating_duration_since(Instant::now()));
                let count = done.get().map_or(BLOCK, |end| {
                    let frames =
                        (end.duration_since(origin).as_secs_f64() * f64::from(RATE)).round() as u64;
                    frames.saturating_sub(sample_index).min(BLOCK as u64) as usize
                });
                if count == 0 {
                    break;
                }
                let mut system = [[0.; 2]; BLOCK];
                let mut mic = [[0.; 2]; BLOCK];
                if let Some(apps) = &mut apps
                    && let Err(e) = apps.mix(sample_index, &mut system, options.system_volume)
                {
                    *error.lock().unwrap() = Some(format!("Application audio: {e:#}"));
                    break;
                }
                for (input, gain, mono, output) in &mut inputs {
                    input.queue.extend(input.receiver.try_iter());
                    while input.queue.len() > 128 {
                        input.queue.pop_front();
                    }
                    if !*output && let Some(filter) = &mut filter {
                        filter.render(&mut input.queue, sample_index, &mut mic, *gain, *mono);
                        continue;
                    }
                    mix_packets(
                        &mut input.queue,
                        sample_index,
                        if *output { &mut system } else { &mut mic },
                        *gain,
                        *mono,
                    );
                }
                for (i, frame) in bytes.chunks_exact_mut(4 * tracks).enumerate() {
                    let mic = mic[i];
                    let mix = [system[i][0] + mic[0], system[i][1] + mic[1]];
                    for (dst, samples) in frame.chunks_exact_mut(4).zip([mix, system[i], mic]) {
                        for (ch, sample) in dst.chunks_exact_mut(2).zip(samples) {
                            ch.copy_from_slice(
                                &((sample.clamp(-1., 1.) * i16::MAX as f32) as i16).to_le_bytes(),
                            );
                        }
                    }
                }
                if pipe.write_all(&bytes[..count * 4 * tracks]).is_err() {
                    break;
                }
                sample_index += count as u64;
                next += Duration::from_millis(10);
            }
        });
        init.recv_timeout(Duration::from_secs(8))
            .context("Opening WASAPI endpoint")??;
        Ok(Self {
            game,
            stop,
            failure,
            worker: Some(worker),
        })
    }
    pub fn signal(&self, end: Instant) {
        let _ = self.stop.set(end);
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.signal(Instant::now());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jitter_and_device_drift_keep_pcm_contiguous_but_silence_stays_silent() {
        let mut resampler = Resampler::default();
        let mut end = 0;
        for i in 0..1000 {
            let measured = (i * 480 + i / 8) + if i % 2 == 0 { 0 } else { 12 };
            let packet = resampler.packet(&[0.5f32; 441], 1, 44_100, measured);
            assert_eq!(packet.start, end);
            assert!(packet.samples.iter().all(|s| *s == [0.5, 0.5]));
            end += packet.samples.len() as u64;
        }
        assert!(end.abs_diff(480_125) < 20);
        let resumed = resampler.packet(&[-0.5f32; 441], 1, 44_100, end + 4800);
        assert_eq!(resumed.start, end + 4800);
        assert_eq!(resumed.samples[0], [-0.5, -0.5]);
    }
    #[test]
    fn overlapping_packets_from_one_endpoint_are_mixed_once() {
        let mut q = VecDeque::from([
            Packet {
                start: 0,
                samples: vec![[0.5; 2]; 5],
            },
            Packet {
                start: 2,
                samples: vec![[0.25; 2]; 5],
            },
        ]);
        let mut a = [[0.; 2]; 3];
        let mut b = [[0.; 2]; 4];
        mix_packets(&mut q, 0, &mut a, 1.0, false);
        mix_packets(&mut q, 3, &mut b, 1.0, false);
        assert_eq!(a, [[0.5; 2]; 3]);
        assert_eq!(b, [[0.5; 2], [0.5; 2], [0.25; 2], [0.25; 2]]);
    }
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
        mix_packets(&mut q, 0, &mut a, 1.0, false);
        assert_eq!(a, [[0., 0.], [0., 0.], [1., 0.5], [1., 0.5]]);
        let mut b = [[0., 0.]; 4];
        mix_packets(&mut q, 4, &mut b, 1.0, false);
        assert_eq!(b, [[1., 0.5], [0., 0.], [0., 0.], [0.5, 1.]]);
        assert!(q.is_empty());
    }

    #[test]
    fn microphone_downmix_and_volume_preserve_system_stereo() {
        let packets = |sample| {
            VecDeque::from([Packet {
                start: 0,
                samples: vec![sample],
            }])
        };
        let mut mix = [[0.0; 2]];
        mix_packets(&mut packets([1.0, -0.5]), 0, &mut mix, 0.5, false);
        mix_packets(&mut packets([0.0, 1.0]), 0, &mut mix, 0.25, true);
        mix_packets(&mut packets([1.0, 1.0]), 0, &mut mix, 0.0, false);
        assert_eq!(mix, [[0.625, -0.125]]);
    }
}
