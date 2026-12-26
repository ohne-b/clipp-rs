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
            bytes.len() == width as usize * height as usize * 4,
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

    pub fn write(&self, mut dest: impl Write) -> Result<()> {
        match &self.pixels {
            Pixels::X11(data) => dest.write_all(data)?,
            Pixels::PipeWire(sample, info) => {
                let buffer = sample.buffer().context("Missing PipeWire frame")?;
                let frame = VideoFrameRef::from_buffer_ref_readable(buffer, info)?;
                let plane = frame.plane_data(0)?;
                let stride = usize::try_from(frame.plane_stride()[0])?;
                let width = self.width as usize * 4;
                ensure!(
                    stride >= width && plane.len() >= stride * self.height as usize,
                    "Truncated PipeWire frame"
                );
                if stride == width {
                    dest.write_all(&plane[..stride * self.height as usize])?;
                } else {
                    for row in plane.chunks_exact(stride).take(self.height as usize) {
                        dest.write_all(&row[..width])?;
                    }
                }
            }
        }
        Ok(())
    }
}
