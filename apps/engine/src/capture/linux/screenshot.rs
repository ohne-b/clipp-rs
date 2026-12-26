use super::{Encoder, Selector, frame::Frame, input::Input};
use anyhow::{Result, ensure};
use std::{
    fs,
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

fn save(shot: Screenshot, path: &Path) -> Result<()> {
    let source = shot.selector;
    let frame = match shot.frame {
        Some(frame) => frame,
        None => Input::open(source, false)?.snapshot(),
    };
    let mut pixels = Vec::with_capacity(frame.width as usize * frame.height as usize * 4);
    frame.write(&mut pixels)?;
    // Compact the native BGRx pixels in place.
    for i in 0..pixels.len() / 4 {
        let [b, g, r] = [pixels[i * 4], pixels[i * 4 + 1], pixels[i * 4 + 2]];
        pixels[i * 3..i * 3 + 3].copy_from_slice(&[r, g, b]);
    }
    pixels.truncate(pixels.len() / 4 * 3);
    let pending = path.with_extension("capture");
    let file = fs::File::create_new(&pending)?;
    let result = (|| -> Result<()> {
        let mut encoder = png::Encoder::new(&file, frame.width, frame.height);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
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
