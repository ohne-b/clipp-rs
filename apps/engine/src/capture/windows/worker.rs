use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::VecDeque,
    ffi::{CStr, CString, OsString, c_char, c_void},
    io::Read,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr,
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

type Handle = *mut c_void;
type Source = unsafe extern "C" fn(*const c_char, i32, *mut Handle) -> i32;
type Next = unsafe extern "C" fn(Handle, *mut Handle, *mut i64) -> i32;
type Release = unsafe extern "C" fn(Handle);
// Keep in sync with WriterOptions in media.c. Use a new export name if the
// layout changes so a stale local adapter fails at load time.
#[repr(C)]
struct WriterOptions {
    fps: i32,
    video_kbps: i32,
    tracks: i32,
    audio_kbps: i32,
    performance: i32,
    hdr: i32,
    width: i32,
    height: i32,
}
type Writer = unsafe extern "C" fn(Handle, *const c_char, *const WriterOptions, *mut Handle) -> i32;
type Video = unsafe extern "C" fn(Handle, Handle, i64) -> i32;
type Audio = unsafe extern "C" fn(Handle, *const i16, i64) -> i32;
type Finish = unsafe extern "C" fn(Handle) -> i32;
type Error = unsafe extern "C" fn(i32, *mut c_char, usize);
struct Api {
    source: Source,
    next: Next,
    release: Release,
    writer: Writer,
    video: Video,
    audio: Audio,
    finish: Finish,
    error: Error,
}
static API: OnceLock<Api> = OnceLock::new();
impl Api {
    fn open(dir: &Path) -> Result<Self> {
        let mut path: Vec<_> = dir
            .join("clipp-media.dll")
            .as_os_str()
            .encode_wide()
            .collect();
        path.push(0);
        unsafe {
            let module = LoadLibraryExW(
                path.as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            ensure!(
                !module.is_null(),
                "Opening media adapter: {}",
                std::io::Error::last_os_error()
            );
            macro_rules! function {
                ($name:literal,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(module, concat!($name, "\0").as_ptr())
                            .context(concat!("Missing media export ", $name))?,
                    )
                };
            }
            Ok(Self {
                source: function!("media_source_v2", Source),
                next: function!("media_next_timed", Next),
                release: function!("media_release", Release),
                writer: function!("media_writer_v3", Writer),
                video: function!("media_video_written", Video),
                audio: function!("media_audio_tracks", Audio),
                finish: function!("media_finish", Finish),
                error: function!("media_error", Error),
            })
        }
    }
    fn check(&self, result: i32) -> Result<()> {
        if result < 0 {
            let mut s = [0i8; 128];
            unsafe {
                (self.error)(result, s.as_mut_ptr(), s.len());
                bail!("{}", CStr::from_ptr(s.as_ptr()).to_string_lossy());
            }
        }
        Ok(())
    }
    fn write_audio(&self, writer: Handle, block: Vec<u8>, samples: &mut i64) -> Result<()> {
        let mut pcm = [0i16; 1024 * 2 * 3];
        ensure!(
            matches!(block.len(), 4096 | 12288),
            "Invalid AAC input size"
        );
        for (out, bytes) in pcm.iter_mut().zip(block.chunks_exact(2)) {
            *out = i16::from_le_bytes([bytes[0], bytes[1]]);
        }
        self.check(unsafe { (self.audio)(writer, pcm.as_ptr(), *samples) })?;
        *samples += 1024;
        Ok(())
    }
}

// AVFrame holds a reference to an immutable capture texture. Only the reader can replace it.
struct Frame(Handle);
unsafe impl Send for Frame {}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            (API.get().unwrap().release)(self.0);
        }
    }
}

struct TimedFrame<T> {
    at: Instant,
    sequence: u64,
    frame: T,
}

fn sample_frame<T>(
    frames: &mut VecDeque<TimedFrame<T>>,
    current: &mut TimedFrame<T>,
    at: Instant,
    max_early: Duration,
) {
    while let Some(next) = frames.pop_front_if(|next| next.at <= at) {
        *current = next;
    }
    if let Some(next) = frames.pop_front_if(|next| {
        let early = next.at.duration_since(at);
        early <= max_early && early < at.saturating_duration_since(current.at)
    }) {
        *current = next;
    }
}

struct VideoClock {
    start: Instant,
    fps: i64,
    lookahead: Duration,
    early: Duration,
}

impl VideoClock {
    fn new(start: Instant, fps: i64) -> Self {
        let period = Duration::from_secs_f64(1.0 / fps as f64);
        let lookahead = (period + period / 2).min(Duration::from_millis(40));
        Self {
            start,
            fps,
            lookahead,
            early: (period / 2).min(lookahead),
        }
    }

    fn presentation(&self, index: i64) -> Instant {
        self.start + Duration::from_secs_f64(index as f64 / self.fps as f64)
    }

    // Stop publishes a cutoff relative to the process origin before closing
    // the pipe. Only an unexpected disconnect should end video immediately.
    fn stop_time(&self, origin: Instant, deadline: u64, input_closed: bool) -> Duration {
        match (deadline, input_closed) {
            (u64::MAX, false) => Duration::MAX,
            (u64::MAX, true) => Duration::ZERO,
            _ => Duration::from_micros(deadline).saturating_sub(self.start.duration_since(origin)),
        }
    }

    fn catch_up(
        &self,
        mut index: i64,
        now: Instant,
        stop: Duration,
        queued: Option<Instant>,
    ) -> i64 {
        // Bound catch-up so sustained overload still trips the lag check.
        for _ in 0..2 {
            // The first frame forces a keyframe. The last gives fMP4 its full
            // duration across the cut between one-second replay segments.
            let offset = index % self.fps;
            if offset == 0 || offset == self.fps - 1 {
                break;
            }
            // Skip only repeats. A late wakeup may still have the image we need.
            if queued.is_some_and(|at| at <= self.presentation(index) + self.early) {
                break;
            }
            let next = self.presentation(index + 1);
            if next + self.lookahead > now || next.duration_since(self.start) >= stop {
                break;
            }
            index += 1;
        }
        index
    }
}

fn sustained_lag(since: &mut Option<Instant>, now: Instant, behind: bool) -> bool {
    if !behind {
        *since = None;
        return false;
    }
    now.duration_since(*since.get_or_insert(now)) >= Duration::from_millis(500)
}

type Frames = Arc<Mutex<VecDeque<TimedFrame<Frame>>>>;
fn receive_frames(api: &Api, graph: &CString, adapter: i32, frames: &Frames) -> Result<()> {
    let mut source = ptr::null_mut();
    api.check(unsafe { (api.source)(graph.as_ptr(), adapter, &mut source) })?;
    let mut seq = 0;
    let mut first = None;
    loop {
        let mut frame = ptr::null_mut();
        let mut pts_us = 0;
        let result = unsafe { (api.next)(source, &mut frame, &mut pts_us) };
        api.check(result)?;
        if result == 0 {
            seq += 1;
            // Anchor both capture clocks to the first delivered frame.
            let (origin, first_pts) = *first.get_or_insert_with(|| (Instant::now(), pts_us));
            let at = origin + Duration::from_micros(pts_us.saturating_sub(first_pts).max(0) as u64);
            let mut queue = frames.lock().unwrap();
            if queue.len() == 5 {
                queue.pop_front();
            }
            queue.push_back(TimedFrame {
                at,
                sequence: seq,
                frame: Frame(frame),
            });
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

fn forward_audio(
    mut input: impl Read,
    skip_frames: u64,
    tracks: usize,
    tx: mpsc::SyncSender<Vec<u8>>,
) -> std::io::Result<()> {
    std::io::copy(
        &mut input.by_ref().take(skip_frames * 4 * tracks as u64),
        &mut std::io::sink(),
    )?;
    loop {
        let mut pcm = vec![0; 4096 * tracks];
        let mut filled = 0;
        while filled < pcm.len() {
            let read = input.read(&mut pcm[filled..])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        if filled == 0 || tx.send(pcm).is_err() || filled < 4096 * tracks {
            return Ok(());
        }
    }
}

pub fn worker(args: &[OsString]) -> Result<()> {
    let [request] = args else {
        bail!("Invalid capture worker arguments")
    };
    let config: super::encoding::WorkerConfig =
        serde_json::from_str(request.to_str().context("Invalid worker request")?)?;
    config.validate()?;
    let desktop = super::desktop::select(config.target)?;
    let adapter = desktop.map_or(-1, |d| d.adapter as i32);
    let graph = config.graph(desktop);
    let super::encoding::WorkerConfig {
        target,
        device,
        fps,
        bitrate,
        tracks,
        epoch,
        encoding,
        ..
    } = config;
    let codec = super::encoding::encoder(encoding.format, &device)?;
    let sound = tracks > 0;
    let api = Api::open(&crate::media_process::media_dir()?.canonicalize()?)?;
    API.set(api)
        .map_err(|_| anyhow::anyhow!("Capture worker is already initialized"))?;
    let api = API.get().unwrap();
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_micros()
        .saturating_sub(epoch);
    ensure!(elapsed < 8_000_000, "Expired capture worker start");
    let origin = Instant::now() - Duration::from_micros(elapsed as u64);
    let cutoff = super::process::StopClock::open(Path::new("."), false)?;
    let frames: Frames = Arc::new(Mutex::new(VecDeque::with_capacity(5)));
    let (finish_tx, finish_rx) = mpsc::sync_channel(1);
    let incoming = frames.clone();
    let description = CString::new(graph)?;
    thread::spawn(move || {
        let _ = finish_tx.send(receive_frames(api, &description, adapter, &incoming));
    });
    let mut current = loop {
        if let Ok(result) = finish_rx.try_recv() {
            result?;
            bail!("Capture source ended");
        }
        if let Some(first) = frames.lock().unwrap().pop_front() {
            break first;
        }
        ensure!(
            origin.elapsed() < Duration::from_secs(5),
            "No frames from selected capture target"
        );
        thread::sleep(Duration::from_millis(5));
    };
    // Refuse a recycled HWND or remapped DXGI output before writing any frames.
    super::desktop::check(target, desktop)?;
    eprintln!("source_ready=1");
    let codec = CString::new(codec)?;
    let (width, height) = desktop.map_or((0, 0), |_| (config.width as i32, config.height as i32));
    let options = WriterOptions {
        fps,
        video_kbps: bitrate,
        tracks: tracks as i32,
        audio_kbps: encoding.audio.kbps() as i32,
        performance: encoding.performance.into(),
        hdr: encoding.format.hdr().into(),
        width,
        height,
    };
    let mut writer = ptr::null_mut();
    api.check(unsafe { (api.writer)(current.frame.0, codec.as_ptr(), &options, &mut writer) })?;
    let start = Instant::now();
    let skip_frames = (start.duration_since(origin).as_secs_f64() * 48_000.0).round() as u64;
    let (audio_tx, audio_rx) = mpsc::sync_channel(8);
    let input_thread = thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        if sound {
            forward_audio(input, skip_frames, tracks, audio_tx)
        } else {
            let result = input.read(&mut [0u8; 1]).map(|_| ());
            drop(audio_tx);
            result
        }
    });
    let fps = i64::from(fps);
    let clock = VideoClock::new(start, fps);
    // The presentation clock can advance faster than the submitted frame count.
    let mut next = 0i64;
    let mut count = 0u64;
    let mut encoder_ready = false;
    let mut samples = 0i64;
    let (mut previous, mut duplicates, mut drops) = (0u64, 0u64, 0u64);
    let mut report = Instant::now() - Duration::from_secs(1);
    let mut source_error = None;
    let (mut video_lag, mut audio_lag) = (None, None);
    let mut input_closed = false;
    loop {
        let scheduled = clock.presentation(next);
        let due = scheduled + clock.lookahead;
        let wait = due.saturating_duration_since(Instant::now());
        if !input_closed && !wait.is_zero() {
            match audio_rx.recv_timeout(wait) {
                Ok(block) => {
                    api.write_audio(writer, block, &mut samples)?;
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => input_closed = true,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
        if let Ok(err) = finish_rx.try_recv() {
            source_error = err.err();
            break;
        }
        let now = Instant::now();
        let stop = clock.stop_time(origin, cutoff.deadline(), input_closed);
        if scheduled.duration_since(start) >= stop {
            for block in &audio_rx {
                api.write_audio(writer, block, &mut samples)?;
            }
            break;
        }
        let mut pending = frames.lock().unwrap();
        let index = clock.catch_up(next, now, stop, pending.front().map(|f| f.at));
        let presentation = clock.presentation(index);
        sample_frame(
            &mut pending,
            &mut current,
            presentation,
            clock.early.min(stop - presentation.duration_since(start)),
        );
        drop(pending);
        let late = now.saturating_duration_since(presentation + clock.lookahead);
        if sustained_lag(&mut video_lag, now, late > Duration::from_secs(2)) {
            source_error = Some(anyhow::anyhow!(
                "Video fell more than two seconds behind. Set Encoding priority to Performance or lower the frame rate"
            ));
            break;
        }
        let audio_behind = sound && index * 48_000 > (samples + 96_000) * fps;
        if sustained_lag(&mut audio_lag, now, audio_behind) {
            source_error = Some(anyhow::anyhow!(
                "Audio fell more than two seconds behind video. Check your recording audio sources"
            ));
            break;
        }
        let seq = current.sequence;
        if seq == previous {
            duplicates += 1;
        } else if previous > 0 {
            drops += seq.saturating_sub(previous + 1);
        }
        previous = seq;
        let written = unsafe { (api.video)(writer, current.frame.0, index) };
        if let Err(error) = api.check(written) {
            source_error = Some(error.context("Writing captured video"));
            break;
        }
        if written > 0 && !encoder_ready {
            encoder_ready = true;
            eprintln!("encoder_ready=1");
        }
        next = index + 1;
        count += 1;
        for _ in 0..8 {
            match audio_rx.try_recv() {
                Ok(block) => api.write_audio(writer, block, &mut samples)?,
                Err(mpsc::TryRecvError::Disconnected) => {
                    input_closed = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if report.elapsed() >= Duration::from_millis(250) {
            eprintln!(
                "frame={count}\nout_time_us={}\ndup_frames={duplicates}\ndrop_frames={drops}",
                (start.elapsed().as_micros() as i64).min(next * 1_000_000 / fps)
            );
            report = Instant::now();
        }
    }
    api.check(unsafe { (api.finish)(writer) })?;
    eprintln!(
        "frame={count}\nout_time_us={}\ndup_frames={duplicates}\ndrop_frames={drops}",
        next * 1_000_000 / fps
    );
    if let Some(e) = source_error {
        return Err(e);
    }
    input_thread
        .join()
        .map_err(|_| anyhow::anyhow!("Capture input stopped unexpectedly"))??;
    Ok(())
}

#[cfg(test)]
mod hdr_test;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_stall_recovers_at_normal_encoding_speed() {
        let clock = VideoClock::new(Instant::now(), 60);
        let due = |index| clock.presentation(index) + clock.lookahead;
        let mut next = 30;
        let mut lag = None;
        // After a 2.35 s pause, writing every overdue repeat would leave us
        // 2.35 s behind indefinitely and stop capture after another 500 ms.
        let resume = next + 141;
        for tick in resume..resume + 90 {
            let now = due(tick);
            let index = clock.catch_up(next, now, Duration::MAX, None);
            assert!((next..=next + 2).contains(&index));
            let late = now.duration_since(due(index));
            assert!(!sustained_lag(&mut lag, now, late > Duration::from_secs(2)));
            next = index + 1;
        }
        assert_eq!(next, resume + 90);
    }

    #[test]
    fn catch_up_preserves_both_edges_of_each_replay_segment() {
        let start = Instant::now();
        let now = start + Duration::from_secs(3);
        for fps in 1..=120 {
            let clock = VideoClock::new(start, fps);
            let catch_up = |index| clock.catch_up(index, now, Duration::MAX, None);
            assert_eq!(catch_up(fps), fps);
            assert_eq!(catch_up(fps - 1), fps - 1);
            if fps >= 4 {
                assert_eq!(catch_up(fps - 3), fps - 1);
            }
        }
    }

    #[test]
    fn catch_up_skips_only_due_repeats_before_stop() {
        let start = Instant::now();
        let clock = VideoClock::new(start, 25);
        let now = start + Duration::from_secs(1);
        let queued = |index| Some(clock.presentation(index));
        assert_eq!(clock.catch_up(5, now, Duration::MAX, queued(5)), 5);
        assert_eq!(clock.catch_up(5, now, Duration::MAX, queued(6)), 6);
        assert_eq!(clock.catch_up(5, now, Duration::MAX, queued(9)), 7);
        let due = clock.presentation(6) + clock.lookahead;
        assert_eq!(clock.catch_up(5, due, Duration::MAX, None), 6);
        assert_eq!(clock.catch_up(5, now, Duration::from_millis(240), None), 5);
        assert_eq!(clock.catch_up(5, now, Duration::from_millis(280), None), 6);
    }

    #[test]
    fn closing_the_audio_pipe_does_not_cut_short_video_catch_up() {
        let origin = Instant::now();
        let clock = VideoClock::new(origin + Duration::from_millis(250), 60);
        assert_eq!(clock.stop_time(origin, u64::MAX, false), Duration::MAX);
        assert_eq!(clock.stop_time(origin, u64::MAX, true), Duration::ZERO);
        for closed in [false, true] {
            assert_eq!(
                clock.stop_time(origin, 6_250_000, closed),
                Duration::from_secs(6)
            );
        }
    }

    #[test]
    fn recovery_resets_the_lag_grace_period() {
        let start = Instant::now();
        let mut lag = None;
        for (ms, behind, expired) in [
            (0, true, false),
            (490, false, false),
            (500, true, false),
            (999, true, false),
            (1000, true, true),
        ] {
            assert_eq!(
                sustained_lag(&mut lag, start + Duration::from_millis(ms), behind),
                expired
            );
        }
    }

    #[test]
    fn late_wakeups_sample_each_deadline_and_hold_still_frames() {
        let start = Instant::now();
        let mut frames = VecDeque::from([0, 17, 33, 50, 150].map(|ms| TimedFrame {
            at: start + Duration::from_millis(ms),
            sequence: ms,
            frame: (),
        }));
        let mut current = frames.pop_front().unwrap();
        for (tick, expected) in [(7, 0), (20, 17), (31, 33), (45, 50), (100, 50), (150, 150)] {
            sample_frame(
                &mut frames,
                &mut current,
                start + Duration::from_millis(tick),
                Duration::from_millis(8),
            );
            assert_eq!(current.sequence, expected);
        }
    }

    #[test]
    fn audio_starts_at_video_origin_and_keeps_the_final_partial_block() {
        let (tx, rx) = mpsc::sync_channel(3);
        let mut data = vec![1; 12];
        data.extend(vec![2; 4096]);
        data.extend([3; 4]);
        forward_audio(&data[..], 3, 1, tx).unwrap();
        assert_eq!(rx.recv().unwrap(), [2; 4096]);
        let last = rx.recv().unwrap();
        assert_eq!(&last[..4], &[3; 4]);
        assert!(last[4..].iter().all(|v| *v == 0));
        assert!(rx.recv().is_err());
    }
}
