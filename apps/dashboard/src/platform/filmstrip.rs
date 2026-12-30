//! Decode small local previews on demand. A new zoom or clip cancels outstanding seeks.
use clipp_protocol::media::{file_input, media_command, media_dir, read_limited, run_media};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

pub const CELLS: usize = 12;
const WIDTH: u32 = 160;
const HEIGHT: u32 = 90;
const SCALE: &str = "scale=160:90:force_original_aspect_ratio=increase,crop=160:90";

pub struct Info {
    pub size: clipp_protocol::VideoSize,
    pub mix: clipp_protocol::mixer::RecordedMix,
    pub frame_us: f64,
    pub audio: Vec<(u32, String)>,
    #[cfg(windows)]
    pub streams: u32,
}

type Pixels = slint::SharedPixelBuffer<slint::Rgb8Pixel>;

pub enum Sample {
    Info(Result<Info, String>),
    Draft(usize, Pixels),
    Frame(usize, Pixels),
}

pub struct Filmstrip {
    stop: Arc<AtomicBool>,
    pub samples: mpsc::Receiver<Sample>,
}

impl Drop for Filmstrip {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Filmstrip {
    pub fn start(path: PathBuf, start: u64, span: u64, probe: bool) -> anyhow::Result<Self> {
        let media = media_dir()?;
        let (send, samples) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        std::thread::Builder::new()
            .name("filmstrip".into())
            .spawn(move || {
                let stopped = || cancelled.load(Ordering::Acquire);
                // A zoom replaces the previous strip before its FFmpeg child
                // has necessarily exited. Wait off the UI thread for teardown.
                static DECODER: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _guard = DECODER.lock().unwrap_or_else(|e| e.into_inner());
                if stopped() {
                    return;
                }
                if probe {
                    let info = inspect(&media, &path, stopped);
                    if info.is_err() {
                        let _ = send.send(Sample::Info(info));
                        return;
                    }
                    if send.send(Sample::Info(info)).is_err() {
                        return;
                    }
                }
                // Populate a newly opened strip from cheap keyframes while
                // the accurate midpoint samples are still decoding. Zoomed
                // views already have overlapping frames to use as placeholders.
                let mut filled = 0;
                for draft in [true, false] {
                    if stopped() {
                        return;
                    }
                    if draft && (!probe || !(8_000_000..=120_000_000).contains(&span)) {
                        continue;
                    }
                    if !draft && !(1..=30_000_000).contains(&span) {
                        break;
                    }
                    let mut cmd =
                        media_command(&media.join(clipp_protocol::media::executable("ffmpeg")));
                    cmd.args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-filter_threads",
                        "1",
                        "-threads",
                        "2",
                        "-ss",
                        &format!("{start}us"),
                        "-t",
                        &format!("{span}us"),
                        "-skip_frame",
                        if draft { "nokey" } else { "default" },
                    ]);
                    file_input(&mut cmd, &path, "mov").args([
                        "-map",
                        "0:V:0",
                        "-frames:v",
                        &CELLS.to_string(),
                        "-threads",
                        "1",
                        "-vf",
                        &format!(
                            "fps={}/{span}:start_time=0:round=near:eof_action=pass,{SCALE}",
                            CELLS * 1_000_000
                        ),
                        "-pix_fmt",
                        "rgb24",
                        "-f",
                        "rawvideo",
                        "pipe:1",
                    ]);
                    let _ = run_media(
                        &mut cmd,
                        "Filmstrip",
                        Duration::from_secs(8),
                        stopped,
                        |mut out| {
                            use std::io::Read;
                            for index in 0..CELLS {
                                let mut pixels = Pixels::new(WIDTH, HEIGHT);
                                out.read_exact(pixels.make_mut_bytes())?;
                                let sample = if draft {
                                    Sample::Draft(index, pixels)
                                } else {
                                    filled += 1;
                                    Sample::Frame(index, pixels)
                                };
                                if send.send(sample).is_err() {
                                    break;
                                }
                            }
                            Ok(Vec::new())
                        },
                    );
                }
                // Long sessions and any missing samples use bounded input seeks.
                for index in filled..CELLS {
                    if stopped() {
                        break;
                    }
                    let us = start + span * (index as u64 * 2 + 1) / (CELLS as u64 * 2);
                    let mut cmd =
                        media_command(&media.join(clipp_protocol::media::executable("ffmpeg")));
                    cmd.args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-filter_threads",
                        "1",
                        "-threads",
                        "1",
                        "-ss",
                        &format!("{us}us"),
                    ]);
                    file_input(&mut cmd, &path, "mov").args([
                        "-map",
                        "0:V:0",
                        "-frames:v",
                        "1",
                        "-threads",
                        "1",
                        "-vf",
                        SCALE,
                        "-pix_fmt",
                        "rgb24",
                        "-f",
                        "rawvideo",
                        "pipe:1",
                    ]);
                    let mut pixels = Pixels::new(WIDTH, HEIGHT);
                    if run_media(
                        &mut cmd,
                        "Filmstrip",
                        Duration::from_secs(8),
                        stopped,
                        |out| read_single_frame(out, &mut pixels),
                    )
                    .is_ok()
                        && send.send(Sample::Frame(index, pixels)).is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self { stop, samples })
    }
}

fn read_single_frame(mut out: impl std::io::Read, pixels: &mut Pixels) -> std::io::Result<Vec<u8>> {
    out.read_exact(pixels.make_mut_bytes())?;
    // A single-frame seek must end here. Reject excess output without buffering it.
    read_limited(out, 0)
}

#[test]
fn single_frame_requires_exact_rgb_data() {
    let mut pixels = Pixels::new(1, 1);
    assert!(read_single_frame(&[1, 2][..], &mut pixels).is_err());
    assert!(read_single_frame(&[1, 2, 3, 4][..], &mut pixels).is_err());
    assert!(read_single_frame(&[1, 2, 3][..], &mut pixels).is_ok());
    assert_eq!(pixels.as_bytes(), &[1, 2, 3]);
}

fn inspect(media: &Path, path: &Path, stopped: impl Fn() -> bool) -> Result<Info, String> {
    let mut cmd = media_command(&media.join(clipp_protocol::media::executable("ffprobe")));
    cmd.args(["-v","error","-of","json","-show_entries",
        "format_tags=clipp_mix_v1:stream=index,width,height,sample_aspect_ratio,codec_type,avg_frame_rate,r_frame_rate:stream_side_data=rotation:stream_tags=handler_name,title:stream_disposition=attached_pic"]);
    let bytes = run_media(
        file_input(&mut cmd, path, "mov"),
        "Clip details",
        Duration::from_secs(15),
        stopped,
        |out| read_limited(out, 64 * 1024),
    )?;
    let data: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let streams = data["streams"].as_array().ok_or("Missing video streams")?;
    let video = streams
        .iter()
        .find(|stream| {
            stream["codec_type"] == "video" && stream["disposition"]["attached_pic"] != 1
        })
        .ok_or("Missing video track")?;
    let frame_us = ["avg_frame_rate", "r_frame_rate"]
        .iter()
        .find_map(|&key| {
            let (n, d) = video[key].as_str()?.split_once('/')?;
            let fps = n.parse::<f64>().ok()? / d.parse::<f64>().ok()?;
            (0.1..=1000.).contains(&fps).then_some(1_000_000. / fps)
        })
        .ok_or("The video has no usable frame rate")?;
    let mut audio = Vec::new();
    for stream in streams.iter().filter(|s| s["codec_type"] == "audio") {
        let index = stream["index"]
            .as_u64()
            .ok_or("Missing audio stream index")? as u32;
        let name = ["title", "handler_name"]
            .iter()
            .filter_map(|&key| stream["tags"][key].as_str())
            .find(|name| *name != "SoundHandler" && clipp_protocol::mixer::valid_track_name(name))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Audio track {}", audio.len() + 1));
        audio.push((index, name));
    }
    let first = streams
        .iter()
        .find(|s| s["codec_type"] == "audio")
        .and_then(|s| s["tags"]["handler_name"].as_str())
        .unwrap_or_default();
    Ok(Info {
        size: serde_json::from_value(video.clone()).map_err(|e| e.to_string())?,
        mix: clipp_protocol::mixer::RecordedMix::read(
            data["format"]["tags"]["clipp_mix_v1"].as_str(),
            audio.len(),
            first,
        ),
        frame_us,
        audio,
        #[cfg(windows)]
        streams: streams.len() as u32,
    })
}
