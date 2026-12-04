use super::{Library, checked, files::publish_new};
use crate::media_process::{invoke, media_command};
use serde::Deserialize;
use std::{fs, path::Path, process::Command, time::Duration};

const INPUT_FORMATS: &str = "mov,matroska,webm,avi,mpegts,mpeg,flv,ogg";
pub(super) const QUICK_JOB: Duration = Duration::from_secs(30);

impl Library {
    pub(super) fn probe(&self, path: &Path) -> Result<VideoInfo, String> {
        let mut command = media_command(&self.ffprobe);
        command.args(["-v", "error", "-show_entries",
            "format=format_name,duration:format_tags=clipp_game:stream=codec_type,codec_name,pix_fmt,duration:stream_disposition=attached_pic",
            "-of", "json"]);
        let output = invoke(
            file_input(&mut command, path, INPUT_FORMATS),
            "FFprobe",
            QUICK_JOB,
        )?;
        let probed: Probe = checked(serde_json::from_slice(&output))?;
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
        Ok(VideoInfo {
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
            aac: probed
                .streams
                .iter()
                .filter(|stream| stream.codec_type == "audio")
                .all(|stream| stream.codec_name == "aac"),
        })
    }

    pub(super) fn normalize(
        &self,
        source: &Path,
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
        file_input(&mut command, source, INPUT_FORMATS)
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
                "scale=ceil(iw/2)*2:ceil(ih/2)*2",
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
        invoke(
            command
                .args(["-movflags", "+faststart", "-f", "mp4"])
                .arg(staging),
            "FFmpeg",
            timeout,
        )?;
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
        command.args(["-nostdin", "-v", "error", "-n", "-threads", "2"]);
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
                    "scale=min(640\\,iw):min(480\\,ih):force_original_aspect_ratio=decrease",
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
    clipp_game: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    codec_type: String,
    #[serde(default)]
    codec_name: String,
    duration: Option<String>,
    pix_fmt: Option<String>,
    disposition: Option<Disposition>,
}

#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
}

pub(super) struct VideoInfo {
    pub(super) game: Option<String>,
    pub(super) duration_ms: u64,
    pub(super) mov: bool,
    pub(super) h264: bool,
    pub(super) aac: bool,
}

fn seconds(value: &str) -> Option<f64> {
    let seconds: f64 = value.parse().ok()?;
    (seconds.is_finite() && seconds > 0.0 && seconds < i64::MAX as f64 / 1000.0).then_some(seconds)
}

fn file_input<'a>(command: &'a mut Command, path: &Path, formats: &str) -> &'a mut Command {
    command
        .args([
            "-max_alloc",
            "268435456",
            "-max_pixels",
            "67108864",
            "-max_streams",
            "32",
            "-probesize",
            "20000000",
            "-analyzeduration",
            "5000000",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            formats,
            "-i",
        ])
        .arg(path)
}
