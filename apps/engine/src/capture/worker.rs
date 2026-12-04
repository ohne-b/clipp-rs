use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{CStr, CString, OsString, c_char, c_void},
    io::Read,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

type Handle = *mut c_void;
type Source = unsafe extern "C" fn(*const c_char, *mut Handle) -> i32;
type Next = unsafe extern "C" fn(Handle, *mut Handle) -> i32;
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
                next: function!("media_next", Next),
                release: function!("media_release", Release),
                writer: function!("media_writer", Writer),
                video: function!("media_video", Video),
                audio: function!("media_audio", Audio),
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
    fn write_audio(&self, writer: Handle, block: [u8; 4096], samples: &mut i64) -> Result<()> {
        let pcm: [i16; 2048] =
            std::array::from_fn(|i| i16::from_le_bytes([block[2 * i], block[2 * i + 1]]));
        self.check(unsafe { (self.audio)(writer, pcm.as_ptr(), *samples) })?;
        *samples += 1024;
        Ok(())
    }
}

// AVFrame holds a reference to an immutable capture texture. Only the reader can replace it.
struct Frame(Handle);
unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            (API.get().unwrap().release)(self.0);
        }
    }
}

type Latest = Arc<Mutex<Option<(u64, Arc<Frame>)>>>;
fn receive_frames(api: &Api, graph: &CString, latest: &Latest) -> Result<()> {
    let mut source = ptr::null_mut();
    api.check(unsafe { (api.source)(graph.as_ptr(), &mut source) })?;
    let mut seq = 0;
    loop {
        let mut frame = ptr::null_mut();
        let result = unsafe { (api.next)(source, &mut frame) };
        api.check(result)?;
        if result == 0 {
            seq += 1;
            *latest.lock().unwrap() = Some((seq, Arc::new(Frame(frame))));
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

pub fn worker(args: &[OsString]) -> Result<()> {
    ensure!(args.len() == 8, "Invalid capture worker arguments");
    let a = args
        .iter()
        .map(|a| a.to_str().context("Invalid worker argument"))
        .collect::<Result<Vec<_>>>()?;
    let (kind, id) = a[0].split_once('=').context("Invalid capture target")?;
    ensure!(
        matches!(kind, "hwnd" | "hmonitor") && id.parse::<usize>()? > 0,
        "Invalid capture target"
    );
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
        "nvenc" => "h264_nvenc",
        "amf" => "h264_amf",
        "qsv" => "h264_qsv",
        "software" => "libx264",
        _ => bail!("Unknown encoder"),
    };
    let sound = match a[6] {
        "1" => true,
        "0" => false,
        _ => bail!("Invalid audio mode"),
    };
    let epoch = a[7].parse::<u128>()?;
    let graph = format!(
        "gfxcapture={}:max_framerate={fps}:width={width}:height={height}:resize_mode=scale_aspect{}",
        a[0],
        if matches!(a[1], "qsv" | "software") {
            ",hwdownload,format=bgra,format=nv12"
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
    let latest: Latest = Arc::new(Mutex::new(None));
    let (finish_tx, finish_rx) = mpsc::sync_channel(1);
    let read_latest = latest.clone();
    let description = CString::new(graph)?;
    thread::spawn(move || {
        let _ = finish_tx.send(receive_frames(api, &description, &read_latest));
    });
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let (audio_tx, audio_rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        if sound {
            loop {
                let mut pcm = [0u8; 4096];
                if input.read_exact(&mut pcm).is_err() || audio_tx.send(pcm).is_err() {
                    break;
                }
            }
        } else {
            let _ = input.read(&mut [0u8; 1]);
        }
        done.store(true, Ordering::Release);
    });
    let first = loop {
        if let Ok(result) = finish_rx.try_recv() {
            result?;
            bail!("Capture source ended");
        }
        if let Some((_, frame)) = latest.lock().unwrap().as_ref() {
            break frame.clone();
        }
        ensure!(
            origin.elapsed() < Duration::from_secs(5),
            "No frames from selected capture target"
        );
        thread::sleep(Duration::from_millis(5));
    };
    let codec = CString::new(codec)?;
    let mut writer = ptr::null_mut();
    api.check(unsafe {
        (api.writer)(
            first.0,
            codec.as_ptr(),
            fps,
            bitrate,
            i32::from(sound),
            &mut writer,
        )
    })?;
    drop(first);
    let mut count = 0i64;
    let mut samples = 0i64;
    let (mut previous, mut duplicates, mut drops) = (0u64, 0u64, 0u64);
    let mut report = Instant::now() - Duration::from_secs(1);
    let mut source_error = None;
    let mut overdue_since: Option<Instant> = None;
    while !stop.load(Ordering::Acquire) {
        let due = origin + Duration::from_secs_f64(count as f64 / fps as f64);
        let wait = due.saturating_duration_since(Instant::now());
        if sound && !wait.is_zero() {
            if let Ok(block) = audio_rx.recv_timeout(wait) {
                api.write_audio(writer, block, &mut samples)?;
                continue;
            }
        } else {
            thread::sleep(wait);
        }
        let behind = due.elapsed() > Duration::from_secs(2)
            || (sound && count / fps as i64 - samples / 48_000 > 2);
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
        let (seq, frame) = latest.lock().unwrap().as_ref().unwrap().clone();
        if seq == previous {
            duplicates += 1;
        } else if previous > 0 {
            drops += seq.saturating_sub(previous + 1);
        }
        previous = seq;
        api.check(unsafe { (api.video)(writer, frame.0, count) })?;
        count += 1;
        if sound {
            for block in audio_rx.try_iter().take(8) {
                api.write_audio(writer, block, &mut samples)?;
            }
        }
        if report.elapsed() >= Duration::from_millis(250) {
            eprintln!(
                "frame={count}\nout_time_us={}\ndup_frames={duplicates}\ndrop_frames={drops}",
                count * 1_000_000 / i64::from(fps)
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
    Ok(())
}
