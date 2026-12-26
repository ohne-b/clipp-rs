use anyhow::{Context, Result, ensure};
use gst_video::{VideoFrameExt, VideoFrameRef, VideoInfo};
use std::io::Write;

pub(super) struct Frame {
    pub width: u32,
    pub height: u32,
    pixels: Pixels,
}

enum Pixels {
    X11(Vec<u8>),
    PipeWire(gst::Sample, VideoInfo),
}

impl Frame {
    pub fn x11(width: u16, height: u16, bytes: Vec<u8>) -> Result<Self> {
        ensure!(
            width != 0 && height != 0 && bytes.len() == width as usize * height as usize * 4,
            "Unsupported X11 pixel layout"
        );
        Ok(Self {
            width: width.into(),
            height: height.into(),
            pixels: Pixels::X11(bytes),
        })
    }

    pub fn from_sample(sample: gst::Sample) -> Result<Self> {
        let info = VideoInfo::from_caps(sample.caps().context("Missing PipeWire video format")?)?;
        ensure!(
            info.format() == gst_video::VideoFormat::Bgrx,
            "Unsupported PipeWire pixel layout"
        );
        Ok(Self {
            width: info.width(),
            height: info.height(),
            pixels: Pixels::PipeWire(sample, info),
        })
    }

    // Keep the mapping alive only while the caller reads the BGRx plane.
    pub fn with_pixels(&self, read: impl FnOnce(&[u8], usize) -> Result<()>) -> Result<()> {
        let width = self.width as usize * 4;
        match &self.pixels {
            Pixels::X11(data) => read(data, width),
            Pixels::PipeWire(sample, info) => {
                let buffer = sample.buffer().context("Missing PipeWire frame")?;
                let frame = VideoFrameRef::from_buffer_ref_readable(buffer, info)?;
                let plane = frame.plane_data(0)?;
                let stride = usize::try_from(frame.plane_stride()[0])?;
                let len = stride
                    .checked_mul(self.height as usize)
                    .context("Invalid PipeWire frame size")?;
                ensure!(
                    stride >= width && width > 0 && plane.len() >= len,
                    "Truncated PipeWire frame"
                );
                read(&plane[..len], stride)
            }
        }
    }

    pub fn write(&self, mut dest: impl Write) -> Result<()> {
        let width = self.width as usize * 4;
        self.with_pixels(|plane, stride| {
            if stride == width {
                dest.write_all(plane)?;
            } else {
                for row in plane.chunks_exact(stride) {
                    dest.write_all(&row[..width])?;
                }
            }
            Ok(())
        })
    }
}
