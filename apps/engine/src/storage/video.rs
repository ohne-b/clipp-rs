use super::{Library, checked, files::publish_new};
use crate::media_process::{invoke, media_command, mp4_metadata};
use clipp_protocol::media::file_input;
use serde::Deserialize;
use std::{fs, path::Path, process::Command, time::Duration};

const INPUT_FORMATS: &str = "mov,matroska,webm,avi,mpegts,mpeg,flv,ogg";
pub(super) const QUICK_JOB: Duration = Duration::from_secs(30);

// The Mac bundle pins FFmpeg's color-managed scaler. A plain 10-to-8-bit
// conversion would retain PQ/HLG values in an SDR share or thumbnail.
const COLOR_MANAGED_SCALING: bool = cfg!(target_os = "macos");
const POSTER_FILTER: &str = if COLOR_MANAGED_SCALING {
    "scale=min(640\\,iw):min(480\\,ih):force_original_aspect_ratio=decrease:out_primaries=bt709:out_transfer=srgb:intent=perceptual"
} else {
    "scale=min(640\\,iw):min(480\\,ih):force_original_aspect_ratio=decrease"
};

pub(super) fn share_filter(scale: &str) -> String {
    if COLOR_MANAGED_SCALING {
        format!(
            "{scale}:out_primaries=bt709:out_transfer=bt709:out_color_matrix=bt709:intent=perceptual"
        )
    } else {
        scale.into()
    }
}

#[derive(Clone, Copy)]
pub(super) enum VideoInput<'a> {
    Path(&'a Path),
    #[cfg(unix)]
    Open(&'a fs::File),
}

impl VideoInput<'_> {
    fn attach<'a>(
        self,
        command: &'a mut Command,
        formats: &str,
    ) -> Result<&'a mut Command, String> {
        let path = match self {
            Self::Path(path) => path,
            #[cfg(unix)]
            Self::Open(file) => {
                use std::io::Seek;
                // /dev/fd keeps the regular file seekable, including MP4s with
                // a trailing index. Duplicated descriptors can share an offset.
                let mut input = checked(file.try_clone())?;
                checked(input.rewind())?;
                command.stdin(input);
                Path::new("/dev/fd/0")
            }
        };
        Ok(file_input(command, path, formats))
    }
}

impl Library {
    pub(super) fn probe(&self, path: &Path) -> Result<VideoInfo, String> {
        self.probe_input(VideoInput::Path(path))
    }

    fn inspect(&self, input: VideoInput<'_>, formats: &str) -> Result<Probe, String> {
        let mut command = media_command(&self.ffprobe);
        command.args(["-v", "error", "-show_entries",
            "format=format_name,duration:format_tags=clipp_game,clipp_mix_v1:stream=width,height,sample_aspect_ratio,codec_type,codec_name,pix_fmt,duration,channels:stream_side_data=rotation:stream_disposition=attached_pic,default:stream_tags=handler_name",
            "-of", "json"]);
        let output = invoke(input.attach(&mut command, formats)?, "FFprobe", QUICK_JOB)?;
        checked(serde_json::from_slice(&output))
    }

    pub(super) fn verify_audio(
        &self,
        path: &Path,
        codec: &str,
        duration_ms: u64,
    ) -> Result<(), String> {
        let probe = self.inspect(VideoInput::Path(path), "wav,flac,mov")?;
        if let [stream] = probe.streams.as_slice()
            && stream.codec_type == "audio"
            && stream.codec_name == codec
            && stream.channels == Some(2)
            && let Some(duration) = probe.format.duration.as_deref().and_then(seconds)
            && (duration * 1000.0 - duration_ms as f64).abs() <= 125.0
        {
            return Ok(());
        }
        Err("Could not verify the exported audio. Try adjusting the selection.".into())
    }

    pub(super) fn probe_input(&self, input: VideoInput<'_>) -> Result<VideoInfo, String> {
        let probed = self.inspect(input, INPUT_FORMATS)?;
        let video = probed
            .streams
            .iter()
            .find(|stream| {
                stream.codec_type == "video"
                    && stream
                        .disposition
                        .as_ref()
                        .is_none_or(|value| value.attached_pic == 0)
            })
            .ok_or("File has no video stream")?;
        let duration = probed
            .format
            .duration
            .as_deref()
            .and_then(seconds)
            .or_else(|| video.duration.as_deref().and_then(seconds))
            .ok_or("File has no valid video duration")?;
        let audio: Vec<_> = probed
            .streams
            .iter()
            .filter(|s| s.codec_type == "audio")
            .collect();
        let mix = clipp_protocol::mixer::RecordedMix::read(
            probed.format.tags.clipp_mix_v1.as_deref(),
            audio.len(),
            audio
                .first()
                .and_then(|s| s.tags.handler_name.as_deref())
                .unwrap_or_default(),
        );
        Ok(VideoInfo {
            mix,
            size: video.size,
            game: probed
                .format
                .tags
                .clipp_game
                .filter(|s| crate::capture::games::valid_name(s)),
            duration_ms: (duration * 1000.0).round().max(1.0) as u64,
            mov: probed
                .format
                .format_name
                .split(',')
                .any(|name| name == "mov"),
            h264: video.codec_name == "h264" && video.pix_fmt.as_deref() == Some("yuv420p"),
            audio_tracks: audio
                .into_iter()
                .map(|s| AudioInfo {
                    stereo: s.channels == Some(2),
                    default: s.disposition.as_ref().is_some_and(|d| d.default != 0),
                    name: s.tags.handler_name.clone().unwrap_or_default(),
                })
                .collect(),
            aac: probed
                .streams
                .iter()
                .filter(|stream| stream.codec_type == "audio")
                .all(|stream| stream.codec_name == "aac"),
        })
    }

    pub(super) fn normalize(
        &self,
        source: VideoInput<'_>,
        staging: &Path,
        info: &VideoInfo,
    ) -> Result<(), String> {
        let mut command = media_command(&self.ffmpeg);
        command.args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-n",
            "-filter_threads",
            "1",
            "-threads",
            "2",
        ]);
        source
            .attach(&mut command, INPUT_FORMATS)?
            .args(["-map", "0:V:0", "-map", "0:a?", "-threads", "2"]);
        if info.h264 {
            command.args(["-c:v", "copy"]);
        } else {
            command.args([
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "21",
                "-pix_fmt",
                "yuv420p",
                "-vf",
                &share_filter("scale=ceil(iw/2)*2:ceil(ih/2)*2"),
            ]);
        }
        if info.aac {
            command.args(["-c:a", "copy"]);
        } else {
            command.args(["-c:a", "aac", "-b:a", "160k"]);
        }
        let timeout = Duration::from_secs(
            (info.duration_ms / 1000)
                .saturating_mul(8)
                .clamp(60, 12 * 3600),
        );
        mp4_metadata(
            &mut command,
            info.game.as_deref(),
            info.mix.valid(info.audio_tracks.len()).then_some(&info.mix),
        );
        invoke(command.args(["-f", "mp4"]).arg(staging), "FFmpeg", timeout)?;
        Ok(())
    }

    pub(super) fn try_thumbnail(&self, id: &str, path: &Path) {
        let target = self.thumbnail_path(id);
        if target.is_file() {
            return;
        }
        let staging = target.with_extension("part");
        let _ = fs::remove_file(&staging);
        let mut command = media_command(&self.ffmpeg);
        // A poster needs one frame, not a second decoder frame in flight.
        command.args(["-nostdin", "-v", "error", "-n", "-threads", "1"]);
        let formats = if id.starts_with("Screenshot-") {
            "png_pipe"
        } else {
            INPUT_FORMATS
        };
        let result = invoke(
            file_input(&mut command, path, formats)
                .args([
                    "-map",
                    "0:V:0",
                    "-filter_threads",
                    "1",
                    "-threads",
                    "1",
                    "-frames:v",
                    "1",
                    "-vf",
                    POSTER_FILTER,
                    "-c:v",
                    "mjpeg",
                    "-q:v",
                    "3",
                    "-f",
                    "image2",
                    "-update",
                    "1",
                ])
                .arg(&staging),
            "FFmpeg",
            QUICK_JOB,
        )
        .and_then(|_| checked(publish_new(&staging, &target)));
        if let Err(error) = result {
            let _ = fs::remove_file(staging);
            eprintln!("Could not create thumbnail for {id}: {error}");
        }
    }
}

#[derive(Deserialize)]
struct Probe {
    format: Format,
    streams: Vec<Stream>,
}

#[derive(Deserialize)]
struct Format {
    #[serde(default)]
    tags: Tags,
    format_name: String,
    duration: Option<String>,
}
#[derive(Default, Deserialize)]
struct Tags {
    #[serde(alias = "CLIPP_GAME")]
    clipp_game: Option<String>,
    clipp_mix_v1: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    #[serde(flatten)]
    size: clipp_protocol::VideoSize,
    codec_type: String,
    #[serde(default)]
    codec_name: String,
    duration: Option<String>,
    pix_fmt: Option<String>,
    disposition: Option<Disposition>,
    channels: Option<u32>,
    #[serde(default)]
    tags: StreamTags,
}

#[derive(Default, Deserialize)]
struct StreamTags {
    handler_name: Option<String>,
}

#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
    default: u8,
}

pub(super) struct AudioInfo {
    pub stereo: bool,
    pub default: bool,
    pub name: String,
}

pub(super) struct VideoInfo {
    pub(super) mix: clipp_protocol::mixer::RecordedMix,
    pub(super) size: clipp_protocol::VideoSize,
    pub(super) game: Option<String>,
    pub(super) duration_ms: u64,
    pub(super) mov: bool,
    pub(super) h264: bool,
    pub(super) aac: bool,
    pub(super) audio_tracks: Vec<AudioInfo>,
}

fn seconds(value: &str) -> Option<f64> {
    let seconds: f64 = value.parse().ok()?;
    (seconds.is_finite() && seconds > 0.0 && seconds < i64::MAX as f64 / 1000.0).then_some(seconds)
}
