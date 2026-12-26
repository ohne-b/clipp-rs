use super::{Packet, RATE, Stereo, mix_packets};
use crate::capture::games::{process_path, same_path};
use anyhow::{Context, Result, ensure};
use clipp_protocol::ApplicationAudio;
use std::{
    collections::{HashMap, VecDeque},
    ffi::OsString,
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    time::{Duration, Instant},
};
use wasapi::{AudioCaptureClient, AudioClient, Direction, SampleType, StreamMode, WaveFormat};
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    System::{
        Diagnostics::ToolHelp::*,
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            WaitForSingleObject,
        },
    },
};

struct Source {
    _client: AudioClient,
    capture: AudioCaptureClient,
    process: OwnedHandle,
    gain: f32,
    packets: VecDeque<Packet>,
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            wasapi::deinitialize();
        }
    }
}

pub(in crate::capture) fn active_applications() -> Result<Vec<clipp_protocol::Choice>> {
    let _apartment = if wasapi::initialize_mta().is_ok() {
        Some(Apartment)
    } else {
        None
    };
    let devices = wasapi::DeviceEnumerator::new()?.get_device_collection(Direction::Render)?;
    let mut paths = std::collections::BTreeSet::new();
    for device in (&devices).into_iter().flatten() {
        let Ok(sessions) = device
            .get_iaudiosessionmanager()
            .and_then(|m| m.get_audiosessionenumerator())
        else {
            continue;
        };
        for session in (&sessions).into_iter().flatten() {
            if session.get_state().ok() != Some(wasapi::SessionState::Active) {
                continue;
            }
            let Ok(pid) = session.get_process_id() else {
                continue;
            };
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !handle.is_null() {
                let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
                if let Some(path) = process_path(handle.as_raw_handle()) {
                    paths.insert(path);
                }
            }
            if paths.len() >= 64 {
                break;
            }
        }
        if paths.len() >= 64 {
            break;
        }
    }
    let mut list = paths
        .into_iter()
        .map(|p| clipp_protocol::Choice {
            label: p.file_stem().unwrap_or_default().to_string_lossy().into(),
            id: p.to_string_lossy().into(),
        })
        .collect::<Vec<_>>();
    list.sort_by_key(|c| c.label.to_lowercase());
    Ok(list)
}

pub(super) struct ProcessMix {
    game: std::sync::Arc<std::sync::Mutex<Option<std::path::PathBuf>>>,
    game_volume: Option<u8>,
    apps: Vec<ApplicationAudio>,
    sources: HashMap<u32, Source>,
    refresh: Instant,
    epoch: u64,
    origin: Instant,
    scratch: Vec<u8>,
    apartment: Option<Apartment>,
}
impl ProcessMix {
    pub fn new(
        apps: Vec<ApplicationAudio>,
        game: std::sync::Arc<std::sync::Mutex<Option<std::path::PathBuf>>>,
        game_volume: Option<u8>,
        origin: Instant,
    ) -> Self {
        Self {
            apps,
            game,
            game_volume,
            sources: HashMap::new(),
            refresh: Instant::now(),
            epoch: 0,
            origin,
            scratch: Vec::new(),
            apartment: None,
        }
    }

    fn discover(&mut self) -> Result<()> {
        let game = self.game_volume.and_then(|volume| {
            self.game
                .lock()
                .unwrap()
                .clone()
                .map(|executable| ApplicationAudio { executable, volume })
        });
        let apps: Vec<_> = game.iter().chain(&self.apps).collect();
        if apps.is_empty() {
            self.sources.clear();
            return Ok(());
        }
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        ensure!(
            handle != INVALID_HANDLE_VALUE,
            "Cannot list running audio applications"
        );
        let snapshot = unsafe { OwnedHandle::from_raw_handle(handle) };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut parents = HashMap::new();
        let mut matches = Vec::new();
        let mut ok = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
        while ok != 0 {
            let pid = entry.th32ProcessID;
            parents.insert(pid, entry.th32ParentProcessID);
            let name = OsString::from_wide(
                &entry.szExeFile[..entry
                    .szExeFile
                    .iter()
                    .position(|v| *v == 0)
                    .unwrap_or(entry.szExeFile.len())],
            );
            if apps.iter().any(|a| {
                a.executable
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&name))
            }) {
                let handle = unsafe {
                    OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                        0,
                        pid,
                    )
                };
                if !handle.is_null() {
                    let proc = unsafe { OwnedHandle::from_raw_handle(handle) };
                    if let Some(path) = process_path(proc.as_raw_handle())
                        && let Some(app) = apps.iter().find(|a| same_path(&a.executable, &path))
                    {
                        matches.push((pid, proc, app.volume));
                    }
                }
            }
            ok = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
        }
        let selected: std::collections::HashSet<_> = matches.iter().map(|(pid, ..)| *pid).collect();
        let mut roots = std::collections::HashSet::new();
        for (pid, process, volume) in matches {
            // A parent's WASAPI loopback already contains all its children.
            let mut parent = pid;
            let nested = (0..128).any(|_| {
                parent = parents.get(&parent).copied().unwrap_or(0);
                selected.contains(&parent)
            });
            if nested || roots.len() >= 32 {
                continue;
            }
            roots.insert(pid);
            if let Some(source) = self.sources.get_mut(&pid)
                && unsafe { WaitForSingleObject(source.process.as_raw_handle(), 0) } == WAIT_TIMEOUT
            {
                source.gain = f32::from(volume) / 100.;
                continue;
            }
            if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
                continue;
            }
            let mut client = AudioClient::new_application_loopback_client(pid, true)
                .context("Opening application loopback")?;
            client.initialize_client(
                &WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 2, None),
                Direction::Capture,
                StreamMode::PollingShared {
                    autoconvert: true,
                    buffer_duration_hns: 400000,
                },
                None,
            )?;
            let capture = client.get_audiocaptureclient()?;
            client.start_stream()?;
            self.sources.insert(
                pid,
                Source {
                    _client: client,
                    capture,
                    process,
                    gain: f32::from(volume) / 100.,
                    packets: VecDeque::new(),
                },
            );
        }
        self.sources.retain(|pid, _| roots.contains(pid));
        Ok(())
    }

    pub fn mix(&mut self, start: u64, output: &mut [Stereo], level: u8) -> Result<()> {
        if self.apps.is_empty() && self.game_volume.is_none() {
            return Ok(());
        }
        if self.apartment.is_none() {
            wasapi::initialize_mta().ok()?;
            self.apartment = Some(Apartment);
            let (mut freq, mut tick) = (0, 0);
            ensure!(
                unsafe { QueryPerformanceFrequency(&mut freq) } != 0
                    && unsafe { QueryPerformanceCounter(&mut tick) } != 0,
                "Audio clock unavailable"
            );
            self.epoch = ((tick as u128 * 10_000_000 / freq as u128) as u64)
                .saturating_sub((self.origin.elapsed().as_nanos() / 100) as u64);
        }
        if Instant::now() >= self.refresh {
            self.discover()?;
            self.refresh = Instant::now() + Duration::from_secs(2);
        }
        for source in self.sources.values_mut() {
            if unsafe { WaitForSingleObject(source.process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
                continue;
            }
            for _ in 0..32 {
                let frames = source.capture.get_next_packet_size()?.unwrap_or(0) as usize;
                if frames == 0 {
                    break;
                }
                ensure!(frames <= RATE as usize, "Oversized WASAPI packet");
                self.scratch.resize(frames * 8, 0);
                let (n, info) = source.capture.read_from_device(&mut self.scratch)?;
                let position = if info.flags.timestamp_error || info.timestamp < self.epoch {
                    (self.origin.elapsed().as_secs_f64() * f64::from(RATE)) as u64
                } else {
                    (info.timestamp - self.epoch) * u64::from(RATE) / 10_000_000
                };
                if !info.flags.silent && n > 0 {
                    let samples = self.scratch[..n as usize * 8]
                        .chunks_exact(8)
                        .map(|p| {
                            [
                                f32::from_le_bytes(p[..4].try_into().unwrap()),
                                f32::from_le_bytes(p[4..].try_into().unwrap()),
                            ]
                        })
                        .collect();
                    if source.packets.len() >= 64 {
                        source.packets.pop_front();
                    }
                    source.packets.push_back(Packet {
                        start: position,
                        samples,
                    });
                }
            }
            mix_packets(
                &mut source.packets,
                start,
                output,
                source.gain * f32::from(level) / 100.,
                false,
            );
        }
        Ok(())
    }
}
