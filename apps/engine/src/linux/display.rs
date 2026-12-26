//! An opaque ScreenCast restore token identifies a display across sessions.
//! The token may be single-use, so replace it after each successful grant.
use anyhow::Result;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

const TOKEN: &str = "display-token";

pub fn remembered(root: &Path) -> bool {
    root.join(TOKEN).is_file()
}

pub fn read(root: &Path) -> Option<String> {
    fs::read_to_string(root.join(TOKEN)).ok()
}

pub fn save(root: &Path, token: Option<&str>) -> Result<()> {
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
        save(root, Some("first"))?;
        save(root, Some("second"))?;
        assert_eq!(read(root).as_deref(), Some("second"));
        save(root, None)?;
        save(root, None)?;
        assert!(!remembered(root));
        Ok(())
    }
}
