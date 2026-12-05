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
type Source = unsafe extern "C" fn(*const c_char, *mut Handle) -> i32;
type Next = unsafe extern "C" fn(Handle, *mut Handle, *mut i64) -> i32;
type Release = unsafe extern "C" fn(Handle);
type Writer = unsafe extern "C" fn(Handle, *const c_char, i32, i32, i32, *mut Handle) -> i32;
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
                source: function!("media_source", Source),
                next: function!("media_next_timed", Next),
                release: function!("media_release", Release),
                writer: function!("media_writer", Writer),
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

type Frames = Arc<Mutex<VecDeque<TimedFrame<Frame>>>>;
fn receive_frames(api: &Api, graph: &CString, frames: &Frames) -> Result<()> {
    let mut source = ptr::null_mut();
    api.check(unsafe { (api.source)(graph.as_ptr(), &mut source) })?;
    let mut seq = 0;
    let mut first = None;
    loop {
        let mut frame = ptr::null_mut();
        let mut pts_us = 0;
        let result = unsafe { (api.next)(source, &mut frame, &mut pts_us) };
        api.check(result)?;
        if result == 0 {
            seq += 1;
            // gfxcapture returns the WGC presentation timestamp relative to its first surface.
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
    ensure!(args.len() == 9, "Invalid capture worker arguments");
    let a = args
        .iter()
        .map(|a| a.to_str().context("Invalid worker argument"))
        .collect::<Result<Vec<_>>>()?;
    let target: super::Selector = serde_json::from_str(a[0]).context("Invalid capture target")?;
    target.check()?;
    let (width, height, fps, bitrate) = (
        a[2].parse::<u32>()?,
        a[3].parse::<u32>()?,
        a[4].parse::<i32>()?,
        a[5].parse::<i32>()?,
    );
    ensure!(
        width <= 3840
            && height <= 2160
            && width >= 128
            && height >= 128
            && width % 2 == 0
            && height % 2 == 0
            && (1..=120).contains(&fps)
            && (500..=100000).contains(&bitrate),
        "Invalid capture format"
    );
    let codec = match a[1] {
        "nvenc" | "nvenc-nv12" => "h264_nvenc",
        "amf" | "amf-nv12" => "h264_amf",
        "qsv" => "h264_qsv",
        "software" => "libx264",
        _ => bail!("Unknown encoder"),
    };
    let tracks = match a[6] {
        "1" => 1usize,
        "3" => 3,
        "0" => 0,
        _ => bail!("Invalid audio mode"),
    };
    let sound = tracks > 0;
    let epoch = a[7].parse::<u128>()?;
    let capture_cursor = a[8].parse::<bool>()?;
    // A hard WGC interval at the output rate can miss the next display refresh.
    let capture_fps = fps * 2;
    // H.264 drops alpha. Retain the premultiplied RGB so translucent surfaces fade to black.
    let graph = format!(
        "gfxcapture={}:capture_cursor={capture_cursor}:max_framerate={capture_fps}:width={width}:height={height}:resize_mode=scale_aspect:premultiplied=1{}",
        target,
        if matches!(a[1], "qsv" | "software" | "nvenc-nv12" | "amf-nv12") {
            ",hwdownload,format=bgra,scale=threads=4:in_range=pc:out_range=tv:out_color_matrix=bt709,format=nv12"
        } else {
            ""
        }
    );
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
        let _ = finish_tx.send(receive_frames(api, &description, &incoming));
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
    // WGC now owns its capture item. Refuse a recycled HWND before opening any output.
    target.check()?;
    eprintln!("source_ready=1");
    let codec = CString::new(codec)?;
    let mut writer = ptr::null_mut();
    api.check(unsafe {
        (api.writer)(
            current.frame.0,
            codec.as_ptr(),
            fps,
            bitrate,
            tracks as i32,
            &mut writer,
        )
    })?;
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
    let period = Duration::from_secs_f64(1.0 / fps as f64);
    let lookahead = (period + period / 2).min(Duration::from_millis(40));
    let mut count = 0i64;
    let mut encoder_ready = false;
    let mut samples = 0i64;
    let (mut previous, mut duplicates, mut drops) = (0u64, 0u64, 0u64);
    let mut report = Instant::now() - Duration::from_secs(1);
    let mut source_error = None;
    let mut overdue_since: Option<Instant> = None;
    'encode: loop {
        let presentation = start + Duration::from_secs_f64(count as f64 / fps as f64);
        let due = presentation + lookahead;
        let wait = due.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            match audio_rx.recv_timeout(wait) {
                Ok(block) => {
                    api.write_audio(writer, block, &mut samples)?;
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
        let behind = due.elapsed() > Duration::from_secs(2)
            || (sound && count * 48_000 > (samples + 96_000) * i64::from(fps));
        if behind {
            if overdue_since.get_or_insert_with(Instant::now).elapsed()
                >= Duration::from_millis(500)
            {
                source_error = Some(anyhow::anyhow!(
                    "The encoder or storage fell more than two seconds behind. Capture stopped at its last encoded frame"
                ));
                break;
            }
        } else {
            overdue_since = None;
        }
        if let Ok(err) = finish_rx.try_recv() {
            source_error = err.err();
            break;
        }
        let deadline = cutoff.deadline();
        let frame_us = presentation.duration_since(origin).as_micros() as u64;
        if frame_us >= deadline {
            for block in &audio_rx {
                api.write_audio(writer, block, &mut samples)?;
            }
            break;
        }
        sample_frame(
            &mut frames.lock().unwrap(),
            &mut current,
            presentation,
            (period / 2)
                .min(lookahead)
                .min(Duration::from_micros(deadline - frame_us)),
        );
        let seq = current.sequence;
        if seq == previous {
            duplicates += 1;
        } else if previous > 0 {
            drops += seq.saturating_sub(previous + 1);
        }
        previous = seq;
        let written = unsafe { (api.video)(writer, current.frame.0, count) };
        if let Err(error) = api.check(written) {
            source_error = Some(error.context("Writing captured video"));
            break;
        }
        if written > 0 && !encoder_ready {
            encoder_ready = true;
            eprintln!("encoder_ready=1");
        }
        count += 1;
        for _ in 0..8 {
            match audio_rx.try_recv() {
                Ok(block) => api.write_audio(writer, block, &mut samples)?,
                Err(mpsc::TryRecvError::Disconnected) => break 'encode,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if report.elapsed() >= Duration::from_millis(250) {
            eprintln!(
                "frame={count}\nout_time_us={}\ndup_frames={duplicates}\ndrop_frames={drops}",
                (start.elapsed().as_micros() as i64).min(count * 1_000_000 / i64::from(fps))
            );
            report = Instant::now();
        }
    }
    api.check(unsafe { (api.finish)(writer) })?;
    eprintln!(
        "frame={count}\nout_time_us={}\ndup_frames={duplicates}\ndrop_frames={drops}",
        count * 1_000_000 / i64::from(fps)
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
mod tests {
    use super::*;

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
