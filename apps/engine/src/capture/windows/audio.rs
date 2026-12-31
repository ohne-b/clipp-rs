use crate::capture::tracks::{self, Track};
use anyhow::{Context, Result, bail};
use clipp_protocol::{
    APPLICATION_AUDIO, ApplicationAudio, Choice, DeviceAudio, Preferences, RecordingOptions,
    Settings,
};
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
pub(super) const BLOCK: usize = 480;
type Stereo = [f32; 2];
pub(super) const STEREO_BYTES: usize = size_of::<Stereo>();

fn devices(output: bool) -> Result<impl Iterator<Item = Device>> {
    let host = cpal::default_host();
    Ok(if output {
        host.output_devices()?
    } else {
        host.input_devices()?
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
    if output && super::desktop::build_number().is_ok_and(|build| build >= 20348) {
        list.push(Choice {
            id: APPLICATION_AUDIO.into(),
            label: "Specific applications".into(),
        });
    }
    for device in devices(output).into_iter().flatten() {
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
    T: SizedSample,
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
            devices(output)?.find(|d| d.name().ok().as_deref() == Some(name))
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

/// Where an endpoint's samples go before the tracks are interleaved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bus {
    System,
    Microphone,
    /// An additional output device with its own track.
    Device(usize),
}

#[derive(Default)]
struct MixerPreferences {
    talk_key: u16,
    applications: Vec<ApplicationAudio>,
    game_volume: Option<u8>,
    /// Additional output devices with their saved positions.
    devices: Vec<(usize, DeviceAudio)>,
    /// Without separate tracks, these devices join the system audio.
    split_devices: bool,
}

impl MixerPreferences {
    fn new(desktop: &str, prefs: Option<&Preferences>) -> Self {
        let process = prefs.filter(|_| desktop == APPLICATION_AUDIO);
        Self {
            talk_key: prefs.map_or(0, |p| p.talk_key),
            applications: process.map(|p| p.applications.clone()).unwrap_or_default(),
            game_volume: process.and_then(|p| p.game_volume),
            ..Default::default()
        }
    }
}

struct MixerInputs<T> {
    // Drop CPAL streams before the process mix releases the thread's COM apartment.
    devices: Vec<(T, f32, bool, Bus)>,
    apps: Option<applications::ProcessMix>,
}

impl<T> MixerInputs<T> {
    fn open(
        desktop: &str,
        microphone: &str,
        options: RecordingOptions,
        prefs: MixerPreferences,
        game: Arc<Mutex<Option<std::path::PathBuf>>>,
        origin: Instant,
        mut open_device: impl FnMut(&str, bool, u16) -> Result<T>,
    ) -> Result<Self> {
        let process_capture = desktop == APPLICATION_AUDIO;
        // CPAL accepts an existing MTA, but its default STA blocks process loopback.
        let apps =
            if process_capture && (!prefs.applications.is_empty() || prefs.game_volume.is_some()) {
                Some(
                    applications::ProcessMix::new(
                        prefs.applications.clone(),
                        game,
                        prefs.game_volume,
                        origin,
                    )
                    .context("Application audio")?,
                )
            } else {
                None
            };
        let mut devices = Vec::new();
        for (name, output, volume, mono) in [
            (desktop, true, options.system_volume, false),
            (microphone, false, options.mic_volume, options.mono_mic),
        ] {
            if name.is_empty() || (output && process_capture) {
                continue;
            }
            let device = open_device(name, output, if output { 0 } else { prefs.talk_key })
                .context("Opening WASAPI endpoint")?;
            let bus = if output { Bus::System } else { Bus::Microphone };
            devices.push((device, f32::from(volume) / 100.0, mono, bus));
        }
        for (index, extra) in prefs.devices.iter().filter(|_| !process_capture) {
            let device = open_device(&extra.name, true, 0).context("Opening WASAPI endpoint")?;
            let bus = if prefs.split_devices {
                Bus::Device(*index)
            } else {
                Bus::System
            };
            devices.push((device, f32::from(extra.volume) / 100.0, false, bus));
        }
        Ok(Self { devices, apps })
    }
}

pub(super) struct Audio {
    pub(super) game: Arc<Mutex<Option<std::path::PathBuf>>>,
    stop: Arc<OnceLock<Instant>>,
    pub failure: Arc<Mutex<Option<String>>>,
    worker: Option<thread::JoinHandle<()>>,
}

type Block = [Stereo; BLOCK];

pub(super) fn interleave(
    layout: &[Track],
    gains: &[f32],
    system: &Block,
    mic: &Block,
    processes: &[Block],
    devices: &[Block],
    bytes: &mut [u8],
) {
    for (i, frame) in bytes
        .chunks_exact_mut(STEREO_BYTES * layout.len())
        .enumerate()
    {
        let (output, sources) = frame.split_at_mut(STEREO_BYTES);
        let mut mix = if gains.is_empty() {
            [system[i][0] + mic[i][0], system[i][1] + mic[i][1]]
        } else {
            [0.; 2]
        };
        for ((dst, track), &gain) in sources
            .chunks_exact_mut(STEREO_BYTES)
            .zip(&layout[1..])
            .zip(gains)
        {
            let mut samples = match track {
                Track::Mix => unreachable!(),
                Track::System => system[i],
                Track::Microphone => mic[i],
                Track::Game => processes[0][i],
                Track::Application(index) => processes[index + 1][i],
                Track::Device(index) => devices[*index][i],
            };
            if gain == 0. {
                samples = [0.; 2];
            }
            mix[0] += samples[0] * gain;
            mix[1] += samples[1] * gain;
            write_stereo(dst, samples);
        }
        write_stereo(output, mix.map(|s| s.clamp(-1., 1.)));
    }
}

fn write_stereo(dst: &mut [u8], samples: Stereo) {
    // Multiple streams in one source can exceed unity before the mix gain.
    for (ch, sample) in dst.chunks_exact_mut(4).zip(samples) {
        ch.copy_from_slice(&sample.to_le_bytes());
    }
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
        let (inputs, gains) = tracks::isolated_inputs(settings);
        let options = inputs.recording_options.unwrap_or_default();
        let mut prefs = MixerPreferences::new(&inputs.desktop_audio, inputs.preferences.as_ref());
        let layout = tracks::layout(settings);
        let tracks = layout.len();
        prefs.devices = inputs
            .output_devices()
            .map(|(index, device)| (index, device.clone()))
            .collect();
        prefs.split_devices = layout.iter().any(|t| matches!(t, Track::Device(_)));
        let mut extras = if prefs.split_devices {
            let saved = settings.preferences.as_ref().map_or(0, |p| p.devices.len());
            vec![[[0.; 2]; BLOCK]; saved]
        } else {
            vec![]
        };
        // Slot zero stays reserved for the game even while no game is recognized.
        let mut processes = if layout
            .iter()
            .any(|t| matches!(t, Track::Game | Track::Application(_)))
        {
            vec![[[0.; 2]; BLOCK]; 1 + prefs.applications.len()]
        } else {
            vec![]
        };
        let denoise = !settings.microphone.is_empty()
            && settings.encoding.unwrap_or_default().suppress_mic_noise;
        let game = Arc::new(Mutex::new(initial_game));
        let tracked_game = game.clone();
        let desktop = settings.desktop_audio.clone();
        let microphone = settings.microphone.clone();
        let worker = thread::spawn(move || {
            if desktop == "default" && !prefs.devices.is_empty() {
                // The default endpoint is already the system audio. Opening it
                // again by name would record the same sound twice.
                let current = cpal::default_host()
                    .default_output_device()
                    .and_then(|device| device.name().ok());
                prefs
                    .devices
                    .retain(|(_, device)| Some(&device.name) != current.as_ref());
            }
            let inputs = MixerInputs::open(
                &desktop,
                &microphone,
                options,
                prefs,
                tracked_game,
                origin,
                |name, output, key| Input::open(name, output, key, origin, error.clone()),
            );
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
            let mut filter = denoise.then(denoise::MicFilter::new);
            let mut next = origin + Duration::from_millis(80);
            let mut sample_index = 0;
            let mut bytes = vec![0u8; BLOCK * STEREO_BYTES * tracks];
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
                processes.fill([[0.; 2]; BLOCK]);
                if let Some(apps) = &mut inputs.apps
                    && let Err(e) = apps.mix(
                        sample_index,
                        &mut system,
                        &mut processes,
                        options.system_volume,
                    )
                {
                    *error.lock().unwrap() = Some(format!("Application audio: {e:#}"));
                    break;
                }
                extras.fill([[0.; 2]; BLOCK]);
                for (input, gain, mono, bus) in &mut inputs.devices {
                    input.queue.extend(input.receiver.try_iter());
                    while input.queue.len() > 128 {
                        input.queue.pop_front();
                    }
                    if *bus == Bus::Microphone
                        && let Some(filter) = &mut filter
                    {
                        filter.render(&mut input.queue, sample_index, &mut mic, *gain, *mono);
                        continue;
                    }
                    let block = match *bus {
                        Bus::System => &mut system,
                        Bus::Microphone => &mut mic,
                        Bus::Device(index) => &mut extras[index],
                    };
                    mix_packets(&mut input.queue, sample_index, block, *gain, *mono);
                }
                interleave(
                    &layout, &gains, &system, &mic, &processes, &extras, &mut bytes,
                );
                if pipe
                    .write_all(&bytes[..count * STEREO_BYTES * tracks])
                    .is_err()
                {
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
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::core::HRESULT;

    fn probe_mta() -> HRESULT {
        let result = wasapi::initialize_mta();
        if result.is_ok() {
            unsafe { wasapi::deinitialize() };
        }
        result
    }

    #[test]
    fn device_mixing_keeps_mic_controls_and_ignores_saved_applications() -> Result<()> {
        let saved = Preferences {
            applications: vec![ApplicationAudio {
                executable: "synthetic.exe".into(),
                volume: 25,
            }],
            game_volume: Some(70),
            talk_key: 0xA3,
            ..Default::default()
        };
        let prefs = MixerPreferences::new("output", Some(&saved));
        assert!(prefs.applications.is_empty() && prefs.game_volume.is_none());
        let inputs = MixerInputs::open(
            "output",
            "mic",
            RecordingOptions {
                system_volume: 75,
                mic_volume: 50,
                mono_mic: true,
                ..Default::default()
            },
            prefs,
            Arc::default(),
            Instant::now(),
            |name, output, key| {
                assert_eq!(name, if output { "output" } else { "mic" });
                Ok(key)
            },
        )?;
        assert!(inputs.apps.is_none());
        assert_eq!(
            inputs.devices,
            [
                (0, 0.75, false, Bus::System),
                (0xA3, 0.5, true, Bus::Microphone)
            ]
        );
        Ok(())
    }

    #[test]
    fn additional_devices_join_the_system_mix_or_keep_their_own_tracks() -> Result<()> {
        use clipp_protocol::AudioTracks;
        let mut settings = Settings {
            desktop_audio: "System".into(),
            microphone: "mic".into(),
            recording_options: Some(RecordingOptions {
                system_volume: 50,
                ..Default::default()
            }),
            preferences: Some(Preferences {
                devices: [("Game", 80), ("System", 100), ("Chat", 0)]
                    .map(|(name, volume)| DeviceAudio {
                        name: name.into(),
                        volume,
                    })
                    .into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let open = |settings: &Settings| {
            let (inputs, gains) = tracks::isolated_inputs(settings);
            let layout = tracks::layout(settings);
            let mut prefs =
                MixerPreferences::new(&inputs.desktop_audio, inputs.preferences.as_ref());
            prefs.devices = inputs
                .output_devices()
                .map(|(index, device)| (index, device.clone()))
                .collect();
            prefs.split_devices = layout.iter().any(|t| matches!(t, Track::Device(_)));
            let mut opened = vec![];
            let inputs = MixerInputs::open(
                &inputs.desktop_audio,
                &inputs.microphone,
                inputs.recording_options.unwrap_or_default(),
                prefs,
                Arc::default(),
                Instant::now(),
                |name, output, key| {
                    assert_eq!((output, key), (name != "mic", 0));
                    opened.push(name.to_owned());
                    Ok(())
                },
            )?;
            let routes: Vec<_> = inputs.devices.iter().map(|d| (d.1, d.3)).collect();
            anyhow::Ok((opened, routes, layout, gains))
        };

        // One mix: each device keeps its level and the selected system device is opened once.
        let (opened, routes, layout, gains) = open(&settings)?;
        assert_eq!(opened, ["System", "mic", "Game", "Chat"]);
        assert_eq!(
            routes,
            [
                (0.5, Bus::System),
                (1., Bus::Microphone),
                (0.8, Bus::System),
                (0., Bus::System)
            ]
        );
        assert_eq!(layout, [Track::Mix]);
        assert!(gains.is_empty());

        // Separate tracks stay at unity until the mix. A zero level is never recorded.
        settings.preferences.as_mut().unwrap().audio_tracks = AudioTracks::Separate;
        let (_, routes, layout, gains) = open(&settings)?;
        assert_eq!(
            routes,
            [
                (1., Bus::System),
                (1., Bus::Microphone),
                (1., Bus::Device(0)),
                (0., Bus::Device(2))
            ]
        );
        assert_eq!(
            layout,
            [
                Track::Mix,
                Track::System,
                Track::Microphone,
                Track::Device(0),
                Track::Device(2)
            ]
        );
        assert_eq!(gains, [0.5, 1., 0.8, 0.]);
        assert_eq!(
            tracks::audio(&settings).names,
            [
                "Recording mix",
                "System and applications",
                "Microphone",
                "Game",
                "Chat"
            ]
        );

        let tone = |level: f32| [[level; 2]; BLOCK];
        let mut devices = vec![tone(0.); 3];
        devices[0] = tone(0.5);
        devices[2] = tone(0.75);
        let mut bytes = vec![0; BLOCK * STEREO_BYTES * layout.len()];
        interleave(
            &layout,
            &gains,
            &tone(0.25),
            &tone(0.),
            &[],
            &devices,
            &mut bytes,
        );
        let first: Vec<_> = bytes[..STEREO_BYTES * layout.len()]
            .chunks_exact(STEREO_BYTES)
            .map(|frame| f32::from_le_bytes(frame[..4].try_into().unwrap()))
            .collect();
        assert_eq!(first, [0.25 * 0.5 + 0.5 * 0.8, 0.25, 0., 0.5, 0.]);

        // Application capture replaces every output device.
        settings.desktop_audio = APPLICATION_AUDIO.into();
        let (opened, _, layout, _) = open(&settings)?;
        assert_eq!(opened, ["mic"]);
        assert_eq!(layout, [Track::Mix, Track::System, Track::Microphone]);

        // Devices alone are enough to record sound.
        settings.desktop_audio.clear();
        settings.microphone.clear();
        let (opened, _, layout, _) = open(&settings)?;
        assert_eq!(opened, ["Game", "System", "Chat"]);
        assert_eq!(layout.len(), 6);
        assert_eq!(
            tracks::recorded(&settings).unwrap().levels(),
            [100, 0, 0, 80, 100, 0]
        );
        Ok(())
    }

    #[test]
    fn process_audio_owns_the_mta_before_and_through_microphone_use() {
        // Model CPAL's STA request and its acceptance of an existing MTA without
        // touching a device. Only a successful STA request owns a COM reference.
        struct Microphone(HRESULT);
        impl Drop for Microphone {
            fn drop(&mut self) {
                if self.0.is_ok() {
                    unsafe { wasapi::deinitialize() };
                } else {
                    assert_eq!(probe_mta(), S_FALSE);
                }
            }
        }

        let app = Preferences {
            applications: vec![clipp_protocol::ApplicationAudio {
                executable: "synthetic.exe".into(),
                volume: 100,
            }],
            ..Default::default()
        };
        let game = Preferences {
            game_volume: Some(50),
            ..Default::default()
        };
        for (desktop, mic, prefs, process_audio) in [
            ("", "mic", app.clone(), false),
            (APPLICATION_AUDIO, "mic", Preferences::default(), false),
            (APPLICATION_AUDIO, "", app.clone(), true),
            (APPLICATION_AUDIO, "mic", app, true),
            (APPLICATION_AUDIO, "mic", game, true),
        ] {
            thread::spawn(move || {
                let inputs = MixerInputs::open(
                    desktop,
                    mic,
                    RecordingOptions::default(),
                    MixerPreferences::new(desktop, Some(&prefs)),
                    Arc::default(),
                    Instant::now(),
                    |name, output, _| {
                        assert_eq!((name, output), ("mic", false));
                        Ok(Microphone(wasapi::initialize_sta()))
                    },
                )
                .unwrap();
                assert_eq!(inputs.apps.is_some(), process_audio);
                assert_eq!(inputs.devices.len(), usize::from(!mic.is_empty()));
                let expected_sta = if process_audio {
                    RPC_E_CHANGED_MODE
                } else {
                    S_OK
                };
                let expected_mta = if process_audio {
                    S_FALSE
                } else {
                    RPC_E_CHANGED_MODE
                };
                if let Some((device, ..)) = inputs.devices.first() {
                    assert_eq!(device.0, expected_sta);
                }
                assert_eq!(probe_mta(), expected_mta);
                drop(inputs);
                assert_eq!(probe_mta(), S_OK);
            })
            .join()
            .unwrap();
        }
    }

    #[test]
    fn mixer_startup_errors_preserve_the_callers_apartment() {
        thread::spawn(|| {
            let open = || {
                MixerInputs::<()>::open(
                    APPLICATION_AUDIO,
                    "mic",
                    RecordingOptions::default(),
                    MixerPreferences {
                        game_volume: Some(100),
                        ..Default::default()
                    },
                    Arc::default(),
                    Instant::now(),
                    |_, _, _| bail!("synthetic endpoint failure"),
                )
                .err()
                .expect("mixer should fail to start")
            };

            assert_eq!(wasapi::initialize_sta(), S_OK);
            let error = open();
            let com_error = error.downcast_ref::<windows::core::Error>().unwrap();
            assert_eq!(com_error.code(), RPC_E_CHANGED_MODE);
            assert!(super::super::source_failure(&format!("{error:#}")));
            assert_eq!(probe_mta(), RPC_E_CHANGED_MODE);
            unsafe { wasapi::deinitialize() };

            assert_eq!(wasapi::initialize_mta(), S_OK);
            let error = open();
            assert_eq!(error.root_cause().to_string(), "synthetic endpoint failure");
            assert!(super::super::source_failure(&format!("{error:#}")));
            assert_eq!(probe_mta(), S_FALSE);
            unsafe { wasapi::deinitialize() };
            assert_eq!(probe_mta(), S_OK);
        })
        .join()
        .unwrap();
    }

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
