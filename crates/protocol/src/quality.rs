use serde::{Deserialize, Serialize};

/// Keep codec, bit depth and transfer function together so H.264 cannot be
/// paired with an unsupported HDR mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFormat {
    #[default]
    H264,
    Hevc,
    Av1,
    HevcHdr,
    Av1Hdr,
}

impl VideoFormat {
    pub fn hdr(self) -> bool {
        matches!(self, Self::HevcHdr | Self::Av1Hdr)
    }

    pub fn codec(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc | Self::HevcHdr => "hevc",
            Self::Av1 | Self::Av1Hdr => "av1",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioBitrate {
    Kbps160,
    #[default]
    Kbps256,
    Kbps320,
}

impl AudioBitrate {
    pub fn kbps(self) -> u32 {
        match self {
            Self::Kbps160 => 160,
            Self::Kbps256 => 256,
            Self::Kbps320 => 320,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Encoding {
    pub format: VideoFormat,
    pub performance: bool,
    pub audio: AudioBitrate,
    pub suppress_mic_noise: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn existing_bitrates_survive_and_new_installs_use_quality_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"bitrate_kbps":12000}"#).unwrap();
        assert_eq!(settings.bitrate_kbps, 12000);
        assert_eq!(Settings::default().bitrate_kbps, 20000);
        let encoding = settings.encoding.unwrap_or_default();
        assert_eq!(encoding.format, VideoFormat::H264);
        assert_eq!(encoding.audio.kbps(), 256);
        assert!(!encoding.performance && !encoding.suppress_mic_noise);
        assert!(serde_json::from_str::<Encoding>(r#"{"format":"h264_hdr"}"#).is_err());
        assert!(serde_json::from_str::<Encoding>(r#"{"audio":"kbps999"}"#).is_err());
    }
}
