use serde::{Deserialize, Serialize};

/// A chroma-aligned rectangle in source pixels, after display rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub aspect: CropAspect,
}

impl Crop {
    pub fn fits(self, size: VideoSize) -> bool {
        let fits = |start: u32, length: u32, limit: u32| {
            start.is_multiple_of(2)
                && length.is_multiple_of(2)
                && length > 0
                && length <= limit
                && start <= limit - length
        };
        fits(self.x, self.width, size.width) && fits(self.y, self.height, size.height)
    }
}

/// Fixed presets keep their display ratio after rounding to even pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CropAspect {
    Free,
    Portrait,
    Square,
}

impl CropAspect {
    pub fn ratio(self) -> Option<f32> {
        match self {
            Self::Free => None,
            Self::Portrait => Some(9. / 16.),
            Self::Square => Some(1.),
        }
    }
}

/// Dimensions seen by FFmpeg filters, which run after autorotation.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(from = "Stream")]
pub struct VideoSize {
    pub width: u32,
    pub height: u32,
    pub pixel_aspect: f32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Stream {
    width: u32,
    height: u32,
    sample_aspect_ratio: Option<String>,
    side_data_list: Vec<SideData>,
}

#[derive(Deserialize)]
struct SideData {
    rotation: Option<i32>,
}

impl From<Stream> for VideoSize {
    fn from(stream: Stream) -> Self {
        let pixel_aspect = stream
            .sample_aspect_ratio
            .and_then(|s| {
                let (n, d) = s.split_once(':')?;
                let ratio = n.parse::<u32>().ok()? as f32 / d.parse::<u32>().ok()? as f32;
                (ratio.is_finite() && ratio > 0.).then_some(ratio)
            })
            .unwrap_or(1.);
        let mut size = Self {
            width: stream.width,
            height: stream.height,
            pixel_aspect,
        };
        if stream
            .side_data_list
            .iter()
            .filter_map(|s| s.rotation)
            .any(|r| r.rem_euclid(180) == 90)
        {
            std::mem::swap(&mut size.width, &mut size.height);
            size.pixel_aspect = pixel_aspect.recip();
        }
        size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rotation_swaps_dimensions_and_inverts_pixel_aspect() {
        let size: VideoSize = serde_json::from_value(json!({
            "width": 720, "height": 576, "sample_aspect_ratio": "16:15",
            "side_data_list": [{}, {"rotation": -90}]
        }))
        .unwrap();
        assert_eq!((size.width, size.height), (576, 720));
        assert!((size.pixel_aspect - 15. / 16.).abs() < 1e-6);
    }

    #[test]
    fn crop_must_be_even_nonempty_and_fully_inside_the_picture() {
        let size = VideoSize {
            width: 641,
            height: 360,
            pixel_aspect: 1.,
        };
        let fits = |x, y, width, height| {
            Crop {
                x,
                y,
                width,
                height,
                aspect: CropAspect::Free,
            }
            .fits(size)
        };
        assert!(fits(200, 40, 440, 320));
        assert!(!fits(201, 40, 440, 320));
        assert!(!fits(200, 40, 440, 319));
        assert!(!fits(200, 40, 0, 320));
        assert!(!fits(200, 42, 440, 320));
        assert!(!fits(u32::MAX - 1, 0, 2, 2));
        assert!(!fits(2, 0, u32::MAX - 1, 2));
    }
}
