use super::{Detector, Game, GameKey, PathBuf, Selector};

impl Detector {
    pub(super) fn sample_source(&self, selector: Selector) -> Option<PathBuf> {
        selector.executable()
    }

    pub fn presence_key(&self, selector: Option<Selector>) -> Option<&GameKey> {
        let (source, _, exe) = self.sample.as_ref()?;
        (*source == selector?)
            .then(|| self.game(exe.as_deref()))
            .flatten()
            .map(|g| &g.key)
    }

    pub fn status_game(&mut self, selector: Option<Selector>) -> Option<(PathBuf, Game)> {
        let exe = self.sample(selector?)?;
        let game = self.game(Some(&exe))?.clone();
        Some((exe, game))
    }
}
