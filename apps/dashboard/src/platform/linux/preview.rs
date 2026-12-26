use super::player::{PlaybackRuntime, Player};
use anyhow::Result;
use slint::Image;
use std::path::Path;

pub struct Preview(Player);

impl Preview {
    pub fn open(path: &Path, media: &mut Option<PlaybackRuntime>, muted: bool) -> Result<Self> {
        Player::load(None, path, media, muted, 100).map(Self)
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.0.set_muted(muted)
    }

    pub fn muted(&self) -> bool {
        self.0.muted()
    }

    pub fn frame(&mut self) -> Result<Option<(Image, f32, bool)>> {
        let Some(image) = self.0.frame()? else {
            if !self.0.playing() {
                self.0.play_from(0.)?;
            }
            return Ok(None);
        };
        let progress = self.0.position() / self.0.duration().max(0.001);
        Ok(Some((
            image,
            progress.clamp(0., 1.) as f32,
            self.0.has_audio(),
        )))
    }
}
