use super::player::{MediaFoundation, MediaPlayback};
use anyhow::Result;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::Path;
use windows::Win32::{
    Foundation::{RECT, S_FALSE},
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmap, IWICImagingFactory,
        WICBitmapCacheOnLoad,
    },
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
};
use windows::core::Interface;

// Match the library poster's bounding box and retain the video's display aspect.
fn preview_size(width: u32, height: u32, aspect_width: u32, aspect_height: u32) -> (u32, u32) {
    let aspect = if aspect_width > 0 && aspect_height > 0 {
        f64::from(aspect_width) / f64::from(aspect_height)
    } else {
        f64::from(width.max(1)) / f64::from(height.max(1))
    };
    let w = f64::from(width.clamp(1, 640));
    let h = f64::from(height.clamp(1, 480));
    (
        w.min(h * aspect).round().max(1.) as u32,
        h.min(w / aspect).round().max(1.) as u32,
    )
}

#[derive(Clone, Copy)]
pub struct PreviewPosition {
    pub progress: f32,
    pub muted: bool,
}

pub struct Preview {
    playback: MediaPlayback,
    bitmap: Option<IWICBitmap>,
    buffers: [Option<SharedPixelBuffer<Rgba8Pixel>>; 2],
}

impl Preview {
    pub fn open(path: &Path, media: &mut Option<MediaFoundation>, muted: bool) -> Result<Self> {
        Ok(Self {
            playback: MediaPlayback::open(path, media, None, muted, 100)?,
            bitmap: None,
            buffers: [None, None],
        })
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        unsafe { self.playback.engine.SetMuted(muted)? };
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn muted(&self) -> bool {
        unsafe { self.playback.engine.GetMuted().as_bool() }
    }

    pub fn frame(&mut self) -> Result<Option<(Image, f32, bool)>> {
        if !self.playback.ready()? {
            return Ok(None);
        }
        let engine = &self.playback.engine;
        unsafe {
            // The projected method discards S_FALSE, which means there is no frame to copy yet.
            let mut stamp = 0;
            let tick = (engine.vtable().base__.OnVideoStreamTick)(engine.as_raw(), &mut stamp);
            if tick == S_FALSE {
                return Ok(None);
            }
            tick.ok()?;
            let bitmap = match &self.bitmap {
                Some(bitmap) => bitmap,
                None => {
                    let (mut w, mut h, mut ax, mut ay) = (0, 0, 0, 0);
                    engine.GetNativeVideoSize(Some(&mut w), Some(&mut h))?;
                    engine.GetVideoAspectRatio(Some(&mut ax), Some(&mut ay))?;
                    let (w, h) = preview_size(w, h, ax, ay);
                    let factory: IWICImagingFactory =
                        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                    self.bitmap.insert(factory.CreateBitmap(
                        w,
                        h,
                        &GUID_WICPixelFormat32bppBGRA,
                        WICBitmapCacheOnLoad,
                    )?)
                }
            };
            let (mut width, mut height) = (0, 0);
            bitmap.GetSize(&mut width, &mut height)?;
            let dest = RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };
            engine.TransferVideoFrame(bitmap, None, &dest, None)?;
            // The currently displayed image owns one buffer. Write into the
            // previous one, relying on copy-on-write if a snapshot retained it.
            self.buffers.swap(0, 1);
            let frame =
                self.buffers[0].get_or_insert_with(|| SharedPixelBuffer::new(width, height));
            bitmap.CopyPixels(std::ptr::null(), width * 4, frame.make_mut_bytes())?;
            for pixel in frame.make_mut_slice() {
                std::mem::swap(&mut pixel.r, &mut pixel.b);
                pixel.a = 255;
            }

            let duration = engine.GetDuration();
            let progress = if duration.is_finite() && duration > 0. {
                (engine.GetCurrentTime() / duration).clamp(0., 1.) as f32
            } else {
                0.
            };
            Ok(Some((
                Image::from_rgba8(frame.clone()),
                progress,
                engine.HasAudio().as_bool(),
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::preview_size;

    #[test]
    fn preview_keeps_poster_framing_inside_the_thumbnail_budget() {
        assert_eq!(preview_size(3840, 2160, 16, 9), (640, 360));
        assert_eq!(preview_size(1080, 1920, 9, 16), (270, 480));
        assert_eq!(preview_size(320, 240, 0, 0), (320, 240));
        assert_eq!(preview_size(720, 576, 16, 9), (640, 360));
    }
}
