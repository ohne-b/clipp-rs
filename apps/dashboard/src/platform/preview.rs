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
    Media::MediaFoundation::MFVideoNormalizedRect,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
};
use windows::core::Interface;

const WIDTH: u32 = 480;
const HEIGHT: u32 = 270;

#[derive(Clone, Copy)]
pub struct PreviewPosition {
    pub progress: f32,
    pub muted: bool,
}

pub struct Preview {
    playback: MediaPlayback,
    bitmap: IWICBitmap,
}

impl Preview {
    pub fn open(path: &Path, media: &mut Option<MediaFoundation>) -> Result<Self> {
        let bitmap = unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            factory.CreateBitmap(
                WIDTH,
                HEIGHT,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapCacheOnLoad,
            )?
        };
        Ok(Self {
            playback: MediaPlayback::open(path, media, None, true)?,
            bitmap,
        })
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        unsafe { self.playback.engine.SetMuted(muted)? };
        Ok(())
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
            let mut source = MFVideoNormalizedRect {
                left: 0.,
                top: 0.,
                right: 1.,
                bottom: 1.,
            };
            let (mut width, mut height) = (0, 0);
            engine.GetVideoAspectRatio(Some(&mut width), Some(&mut height))?;
            if width > 0 && height > 0 {
                let ratio = (width as f32 / height as f32) / (WIDTH as f32 / HEIGHT as f32);
                if ratio > 1. {
                    source.left = (1. - 1. / ratio) / 2.;
                    source.right = 1. - source.left;
                } else {
                    source.top = (1. - ratio) / 2.;
                    source.bottom = 1. - source.top;
                }
            }
            let dest = RECT {
                left: 0,
                top: 0,
                right: WIDTH as i32,
                bottom: HEIGHT as i32,
            };
            engine.TransferVideoFrame(&self.bitmap, Some(&source), &dest, None)?;
            let mut frame = SharedPixelBuffer::<Rgba8Pixel>::new(WIDTH, HEIGHT);
            self.bitmap
                .CopyPixels(std::ptr::null(), WIDTH * 4, frame.make_mut_bytes())?;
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
                Image::from_rgba8(frame),
                progress,
                engine.HasAudio().as_bool(),
            )))
        }
    }
}
