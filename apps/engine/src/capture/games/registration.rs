use super::{local_drive, normalized_path, same_path, valid_name};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) static REVISION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn register(root: &Path, path: &Path, name: &str) -> Result<()> {
    let path = normalized_path(path);
    let path = path.as_path();
    ensure!(valid_name(name), "Enter a game name of up to 256 bytes");
    ensure!(
        local_drive(path)
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
            && path.is_file(),
        "Choose an existing executable on a local drive"
    );
    let dest = root.join("custom-games.json");
    let canonical = std::fs::canonicalize(path)?;
    let mut games: BTreeMap<String, String> = match File::open(&dest) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(65537).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 65536, "Custom game list is too large");
            serde_json::from_slice(&bytes).context("Could not read the custom game list")?
        }
        Err(e) if e.kind() == ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(e.into()),
    };
    games.retain(|p, _| !same_path(Path::new(p), path) && !same_path(Path::new(p), &canonical));
    games.insert(
        canonical
            .to_str()
            .context("Unsupported executable filename")?
            .into(),
        name.into(),
    );
    let bytes = serde_json::to_vec_pretty(&games)?;
    ensure!(bytes.len() <= 65536, "Custom game list is full");
    let mut temp = tempfile::NamedTempFile::new_in(root)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(dest)?;
    REVISION.fetch_add(1, Ordering::Release);
    Ok(())
}
