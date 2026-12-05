use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
pub fn artwork_path(root: &Path, name: &str) -> PathBuf {
    root.join("game-icons")
        .join(format!("{:x}-128.png", Sha256::digest(name.as_bytes())))
}

pub fn icon_path(root: &Path, name: &str) -> PathBuf {
    let artwork = artwork_path(root, name);
    if artwork.is_file() {
        return artwork;
    }

    root.join("game-icons")
        .join(format!("{:x}.png", Sha256::digest(name.as_bytes())))
}
