use std::path::PathBuf;

// Package managers own the installation. Never run the Windows setup helper.
pub fn installed_directory() -> anyhow::Result<PathBuf> {
    anyhow::bail!("Manage this installation with your Linux package manager")
}

pub fn installation_in_progress() -> bool {
    false
}
