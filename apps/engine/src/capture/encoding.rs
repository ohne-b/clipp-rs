use super::Selector;
use anyhow::{Result, bail, ensure};
use clipp_protocol::{Encoding, Settings, VideoFormat};
use serde::{Deserialize, Serialize};

/// Private worker request. Only pass recording parameters to the child,
/// leaving device names, key bindings and library paths in the controller.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WorkerConfig {
    pub target: Selector,
    pub device: String,
    pub width: u32,
    pub height: u32,
    pub fps: i32,
    pub bitrate: i32,
    pub tracks: usize,
    pub epoch: u128,
    pub capture_cursor: bool,
    pub encoding: Encoding,
}

impl WorkerConfig {
    pub fn new(settings: &Settings, target: Selector, device: &str, epoch: u128) -> Self {
        let tracks = if settings.desktop_audio.is_empty() && settings.microphone.is_empty() {
            0
        } else if settings
            .preferences
            .as_ref()
            .is_some_and(|p| p.separate_tracks)
        {
            3
        } else {
            1
        };
        Self {
            target,
            device: device.into(),
            width: settings.width,
            height: settings.height,
            fps: settings.fps as i32,
            bitrate: settings.bitrate_kbps as i32,
            tracks,
            epoch,
            capture_cursor: settings
                .recording_options
                .unwrap_or_default()
                .capture_cursor,
            encoding: settings.encoding.unwrap_or_default(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            (128..=3840).contains(&self.width)
                && self.width.is_multiple_of(2)
                && (128..=2160).contains(&self.height)
                && self.height.is_multiple_of(2)
                && (1..=120).contains(&self.fps)
                && (500..=100000).contains(&self.bitrate)
                && matches!(self.tracks, 0 | 1 | 3),
            "Invalid capture format"
        );
        self.target.check()
    }

    pub fn graph(&self) -> String {
        // A hard WGC interval at the output rate can miss the next display refresh.
        format!(
            "gfxcapture={}:capture_cursor={}:max_framerate={}:width={}:height={}:resize_mode=scale_aspect:premultiplied=1{}",
            self.target,
            self.capture_cursor,
            self.fps * 2,
            self.width,
            self.height,
            conversion(self.encoding.format, &self.device)
        )
    }
}

/// One codec per recording, including when Automatic tries another device.
pub(super) fn encoder(format: VideoFormat, device: &str) -> Result<String> {
    let codec = format.codec();
    Ok(match device.strip_suffix("-nv12").unwrap_or(device) {
        "software" => match codec {
            "h264" => "libx264",
            "hevc" => "libx265",
            _ => "libaom-av1",
        }
        .into(),
        vendor @ ("nvenc" | "amf" | "qsv") => format!("{codec}_{vendor}"),
        _ => bail!("Unknown video encoder"),
    })
}

/// The ordinary GPU path leaves textures on the adapter. Software encoders
/// and cross-device fallbacks need a host frame with the right plane layout.
fn conversion(format: VideoFormat, device: &str) -> String {
    let planar = device == "software" && format != VideoFormat::H264;
    if format.hdr() {
        // Preserve scRGB until the selected frame reaches the HDR converter.
        return ":output_fmt=rgbaf16,hwdownload,format=rgbaf16le".into();
    }
    if matches!(device, "nvenc" | "amf") {
        return String::new();
    }
    let output = if planar { "yuv420p" } else { "nv12" };
    format!(
        ",hwdownload,format=bgra,scale=threads=4:in_range=pc:out_range=tv:out_color_matrix=bt709,format={output}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_fallback_never_switches_codec_or_drops_hdr() -> Result<()> {
        for device in ["nvenc", "amf", "qsv", "software"] {
            let hdr = conversion(VideoFormat::HevcHdr, device);
            assert!(hdr.ends_with("format=rgbaf16le"));
        }
        assert_eq!(encoder(VideoFormat::Av1, "nvenc-nv12")?, "av1_nvenc");
        assert_eq!(encoder(VideoFormat::HevcHdr, "software")?, "libx265");
        assert_eq!(encoder(VideoFormat::Av1Hdr, "software")?, "libaom-av1");
        assert!(conversion(VideoFormat::H264, "nvenc").is_empty());
        Ok(())
    }
}
