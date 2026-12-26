use super::{audio, frame::Frame};
use anyhow::{Result, ensure};
use clipp_protocol::{Settings, VideoFormat};
use std::{path::Path, process::Command};

pub(in crate::capture) fn candidates(settings: &Settings) -> Vec<&str> {
    if settings.encoder != "auto" {
        return vec![&settings.encoder];
    }
    let mut encoders = Vec::new();
    if Path::new("/dev/nvidiactl").exists() {
        encoders.push("nvenc")
    }
    if render_node().is_some() {
        encoders.push("vaapi")
    }
    encoders.push("software");
    encoders
}

fn render_node() -> Option<String> {
    (128..144)
        .map(|id| format!("/dev/dri/renderD{id}"))
        .find(|node| Path::new(node).exists())
}

pub(super) fn command(
    ffmpeg: &Path,
    frame: &Frame,
    s: &Settings,
    devices: &audio::Inputs,
    name: &str,
) -> Result<(Command, Vec<audio::Track>)> {
    let encoding = s.encoding.unwrap_or_default();
    let format = encoding.format;
    ensure!(
        !format.hdr(),
        "This Linux source provides SDR video. Choose an SDR format"
    );
    let mut cmd = clipp_protocol::media::media_command(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-nostats",
        "-stats_period",
        "0.1",
        "-progress",
        "pipe:2",
    ]);
    if name == "vaapi" {
        let node =
            render_node().ok_or_else(|| anyhow::anyhow!("No VA-API render node available"))?;
        cmd.args(["-vaapi_device", &node]);
    }
    let fps = s.fps.to_string();
    // The engine supplies the raw layout and cadence. Waiting for several
    // frames to probe them can exhaust the startup deadline at low FPS.
    cmd.args([
        "-probesize",
        "32",
        "-fpsprobesize",
        "0",
        "-use_wallclock_as_timestamps",
        "1",
        "-f",
        "rawvideo",
        "-pixel_format",
        "bgr0",
        "-video_size",
        &format!("{}x{}", frame.width, frame.height),
        "-framerate",
        &fps,
        "-i",
        "pipe:0",
    ]);
    let tracks = audio::configure(&mut cmd, s, devices)?;
    let mut filter = format!(
        "scale={}:{}:force_original_aspect_ratio=decrease:force_divisible_by=2:out_color_matrix=bt709,pad={}:{}:(ow-iw)/2:(oh-ih)/2,setsar=1",
        s.width, s.height, s.width, s.height
    );
    let fast = encoding.performance;
    match name {
        "nvenc" => {
            filter.push_str(",format=nv12");
            cmd.args([
                "-c:v",
                &format!("{}_nvenc", format.codec()),
                "-preset",
                if fast { "p1" } else { "p4" },
                "-tune",
                "ll",
            ]);
        }
        "vaapi" => {
            filter.push_str(",format=nv12,hwupload");
            cmd.args(["-c:v", &format!("{}_vaapi", format.codec())]);
        }
        "software" => {
            filter.push_str(",format=yuv420p");
            if format == VideoFormat::Av1 {
                cmd.args([
                    "-c:v",
                    "libaom-av1",
                    "-usage",
                    "realtime",
                    "-cpu-used",
                    if fast { "8" } else { "7" },
                    "-lag-in-frames",
                    "0",
                ]);
            } else {
                cmd.args([
                    "-c:v",
                    if format == VideoFormat::H264 {
                        "libx264"
                    } else {
                        "libx265"
                    },
                    "-preset",
                    if fast { "ultrafast" } else { "veryfast" },
                    "-tune",
                    "zerolatency",
                    "-sc_threshold",
                    "0",
                ]);
            }
        }
        _ => anyhow::bail!("Choose Automatic, NVENC, VA-API or Software on Linux"),
    }
    cmd.args([
        "-fps_mode",
        "cfr",
        "-vf",
        &filter,
        "-b:v",
        &format!("{}k", s.bitrate_kbps),
        "-g",
        &fps,
        "-bf",
        "0",
        "-force_key_frames",
        "expr:gte(t,n_forced)",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-f",
        "hls",
        "-hls_time",
        "1",
        "-hls_list_size",
        "3",
        "-hls_flags",
        "temp_file+independent_segments",
    ]);
    // The common spool watches for completed, atomically renamed segments.
    // It owns pruning and final MP4 remuxing, including pending save recovery.
    if format == VideoFormat::H264 {
        cmd.args(["-hls_segment_filename", "p%09d.ts"]);
    } else {
        cmd.args([
            "-hls_segment_type",
            "fmp4",
            "-hls_fmp4_init_filename",
            "init.mp4",
            "-hls_segment_filename",
            "p%09d.m4s",
        ]);
    }
    cmd.arg("live.m3u8");
    Ok((cmd, tracks))
}
