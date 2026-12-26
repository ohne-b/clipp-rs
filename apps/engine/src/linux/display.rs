//! An opaque ScreenCast restore token identifies a display across sessions.
//! The token may be single-use, so replace it after each successful grant.
use anyhow::Result;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
    sync::Mutex,
};

const TOKEN: &str = "display-token";

// One recorder owns the settings directory. The controller and a one-shot
// screenshot worker can both be waiting for the desktop at the same time.
static REVISION: Mutex<u64> = Mutex::new(0);

pub fn remembered(root: &Path) -> bool {
    root.join(TOKEN).is_file()
}

pub struct Restore<'a> {
    root: &'a Path,
    revision: u64,
    pub token: Option<String>,
}

impl<'a> Restore<'a> {
    pub fn begin(root: &'a Path) -> Self {
        let mut revision = REVISION.lock().unwrap();
        *revision += 1;
        Self {
            root,
            revision: *revision,
            token: fs::read_to_string(root.join(TOKEN)).ok(),
        }
    }

    pub fn complete(self, token: Option<&str>) -> Result<()> {
        // Hold the lock only for local I/O, never across the portal dialog.
        let current = REVISION.lock().unwrap();
        if self.revision == *current {
            save(self.root, token)?;
        }
        Ok(())
    }
}

pub fn forget(root: &Path) -> Result<()> {
    let mut revision = REVISION.lock().unwrap();
    *revision += 1;
    save(root, None)
}

fn save(root: &Path, token: Option<&str>) -> Result<()> {
    let path = root.join(TOKEN);
    if let Some(value) = token {
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(value.as_bytes())?;
        file.persist(path)?;
    } else if let Err(error) = fs::remove_file(path)
        && error.kind() != ErrorKind::NotFound
    {
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replace_or_forget_only_the_granted_display() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        Restore::begin(root).complete(Some("first"))?;
        let old = Restore::begin(root);
        assert_eq!(old.token.as_deref(), Some("first"));
        Restore::begin(root).complete(Some("second"))?;
        old.complete(Some("stale"))?;
        let pending = Restore::begin(root);
        assert_eq!(pending.token.as_deref(), Some("second"));
        forget(root)?;
        forget(root)?;
        pending.complete(Some("late"))?;
        assert!(!remembered(root));
        Restore::begin(root).complete(Some("third"))?;
        assert!(remembered(root));
        Restore::begin(root).complete(None)?;
        assert!(!remembered(root));
        Ok(())
    }
}
