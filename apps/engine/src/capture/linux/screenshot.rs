use super::{Encoder, Selector, frame::Frame, input::Input};
use anyhow::{Result, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) struct Screenshot {
    selector: Selector,
    frame: Option<Arc<Frame>>,
}

impl Screenshot {
    pub fn executable(&self) -> Option<PathBuf> {
        self.selector.executable()
    }
}

pub(in crate::capture) fn prepare(
    selector: Selector,
    active: Option<&Encoder>,
) -> Result<Screenshot> {
    Ok(Screenshot {
        selector,
        frame: active.map(|encoder| encoder.input.snapshot()),
    })
}

pub(crate) fn take(_ffmpeg: &Path, shot: Screenshot, path: &Path) -> Result<(), String> {
    save(shot, path).map_err(|e| format!("{e:#}"))
}

fn write_png(frame: &Frame, output: impl Write) -> Result<()> {
    let mut encoder = png::Encoder::new(output, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header()?;
    let mut stream = writer.stream_writer()?;
    // Reuse a single RGB row. PipeWire can pad the end of each BGRx row.
    let mut rgb = vec![0; frame.width as usize * 3];
    frame.with_pixels(|plane, stride| {
        for row in plane.chunks_exact(stride) {
            for (dst, src) in rgb.chunks_exact_mut(3).zip(row.chunks_exact(4)) {
                dst.copy_from_slice(&[src[2], src[1], src[0]]);
            }
            stream.write_all(&rgb)?;
        }
        Ok(())
    })?;
    stream.finish()?;
    writer.finish()?;
    Ok(())
}

fn save(shot: Screenshot, path: &Path) -> Result<()> {
    let source = shot.selector;
    let frame = match shot.frame {
        Some(frame) => frame,
        None => Input::open(source, false)?.snapshot(),
    };
    let pending = path.with_extension("capture");
    let file = fs::File::create_new(&pending)?;
    let result = (|| -> Result<()> {
        write_png(&frame, &file)?;
        file.sync_all()?;
        source.check()?;
        ensure!(
            !path.try_exists()?,
            "Screenshot staging file already exists"
        );
        crate::storage::publish_new(&pending, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use gst_video::{VideoFormat, VideoFrameFlags, VideoInfo, VideoMeta};

    #[test]
    fn packed_and_padded_frames_keep_the_same_video_and_screenshot_pixels() -> Result<()> {
        gst::init()?;
        let bgrx = [3, 2, 1, 0, 6, 5, 4, 200, 9, 8, 7, 30, 12, 11, 10, 255];
        let packed = Frame::x11(2, 2, bgrx.to_vec())?;
        let mut bytes = vec![255; 24];
        bytes[..8].copy_from_slice(&bgrx[..8]);
        bytes[12..20].copy_from_slice(&bgrx[8..]);
        let mut buffer = gst::Buffer::from_mut_slice(bytes);
        let format = VideoFormat::Bgrx;
        VideoMeta::add_full(
            buffer.make_mut(),
            VideoFrameFlags::empty(),
            format,
            2,
            2,
            &[0],
            &[12],
        )?;
        let caps = VideoInfo::builder(format, 2, 2).build()?.to_caps()?;
        let padded =
            Frame::from_sample(gst::Sample::builder().buffer(&buffer).caps(&caps).build())?;

        for frame in [packed, padded] {
            let mut video = Vec::new();
            frame.write(&mut video)?;
            assert_eq!(video, bgrx);
            let mut png = Vec::new();
            write_png(&frame, &mut png)?;
            let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info()?;
            let mut pixels = [0; 12];
            let info = reader.next_frame(&mut pixels)?;
            assert_eq!(
                (info.width, info.height, info.color_type),
                (2, 2, png::ColorType::Rgb)
            );
            assert_eq!(pixels, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        }
        Ok(())
    }
}
