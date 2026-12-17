use super::{
    Library, checked,
    files::{copy_new, open_import_source, publish_new, recording_name, unique_suffix},
};
use clipp_protocol::Clip;
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

impl Library {
    pub fn import(&self, path: &Path) -> Result<bool, String> {
        let source = checked(fs::canonicalize(path))?;
        if !checked(fs::metadata(&source))?.is_file() {
            return Err("Choose a local video file".into());
        }
        let mut locked_source = checked(open_import_source(&source))?;
        let mut digest = Sha256::new();
        checked(io::copy(&mut locked_source, &mut digest))?;
        let digest: [u8; 32] = digest.finalize().into();
        let duplicate: Option<(bool, i64)> = checked(
            self.db
                .query_row(
                    "SELECT ready, trashed FROM clips WHERE source_sha256=?1",
                    [&digest[..]],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional(),
        )?;
        match duplicate {
            Some((true, 0)) => return Ok(false),
            Some((_, 1)) => {
                return Err("This video is already in Trash. Restore it to re-add it.".into());
            }
            Some((_, 2)) => return Err("This video is pending permanent deletion.".into()),
            Some(_) => return Err("This import is pending library recovery.".into()),
            None => (),
        }
        let input = self.probe(&source)?;
        let id = format!("Import-{}", unique_suffix());
        let filename = format!("{id}.mp4");
        let target = self.root.join("media").join(&filename);
        let staging = target.with_extension("part");
        let title = path
            .file_stem()
            .unwrap_or(OsStr::new("Imported video"))
            .to_string_lossy();
        let result = (|| {
            let mp4 = source
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"));
            if mp4 && input.mov && input.h264 && input.aac {
                checked(copy_new(&source, &staging))?;
            } else {
                self.normalize(&source, &staging, &input)?;
                checked(
                    File::options()
                        .write(true)
                        .open(&staging)
                        .and_then(|file| file.sync_all()),
                )?;
            }
            let output = self.probe(&staging)?;
            if input.duration_ms.abs_diff(output.duration_ms) > (input.duration_ms / 20).max(1000) {
                return Err("Imported video duration does not match the source".into());
            }
            let clip = Clip {
                favorite: false,
                id,
                title: title.into_owned(),
                path: target,
                thumbnail: None,
                game: input.game,
                game_icon: None,
                kind: "import".into(),
                duration_ms: output.duration_ms,
                created_ms: epoch_millis(SystemTime::now()),
                bytes: checked(fs::metadata(&staging))?.len(),
                trashed: false,
                bookmarks_ms: Vec::new(),
            };
            self.publish_video(&clip, &filename, &staging, Some(&digest))?;
            Ok(true)
        })();
        drop(locked_source);
        if result.is_err() {
            let _ = fs::remove_file(staging);
        }
        result
    }

    pub(super) fn publish_video(
        &self,
        clip: &Clip,
        filename: &str,
        staging: &Path,
        digest: Option<&[u8]>,
    ) -> Result<(), String> {
        self.insert(clip, filename, false, digest)?;
        if let Err(error) = publish_new(staging, &clip.path) {
            checked(
                self.db
                    .execute("DELETE FROM clips WHERE id=?1 AND ready=0", [&clip.id]),
            )?;
            return Err(error.to_string());
        }
        self.try_thumbnail(&clip.id, &clip.path);
        checked(
            self.db
                .execute("UPDATE clips SET ready=1 WHERE id=?1", [&clip.id]),
        )?;
        Ok(())
    }

    pub fn ingest_recording(&self, path: &Path, kind: &str) -> Result<(), String> {
        let path = checked(fs::canonicalize(path))?;
        let media = checked(fs::canonicalize(self.root.join("media")))?;
        if path.parent() != Some(media.as_path()) {
            return Err("Recording is outside the library media directory".into());
        }
        let filename = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        let Some((id, genre)) = recording_name(filename) else {
            return Err("Recording filename is invalid".into());
        };
        if kind != genre {
            return Err("Recording filename and kind disagree".into());
        }
        let path = self.root.join("media").join(filename);
        if self.has_clip(id)? {
            self.try_thumbnail(id, &path);
            return Ok(());
        }
        let metadata = checked(fs::metadata(&path))?;
        if !metadata.is_file() {
            return Err("Recording is not a regular file".into());
        }
        let probe = self.probe(&path)?;
        let title = if kind == "session" {
            "Session"
        } else {
            "Replay clip"
        };
        let clip = Clip {
            favorite: false,
            id: id.into(),
            title: title.into(),
            path,
            thumbnail: None,
            game: probe.game,
            game_icon: None,
            kind: kind.into(),
            duration_ms: probe.duration_ms,
            created_ms: epoch_millis(
                metadata
                    .created()
                    .or_else(|_| metadata.modified())
                    .unwrap_or_else(|_| SystemTime::now()),
            ),
            bytes: metadata.len(),
            trashed: false,
            bookmarks_ms: Vec::new(),
        };
        self.try_thumbnail(&clip.id, &clip.path);
        self.insert(&clip, filename, true, None)?;
        Ok(())
    }

    pub fn export(&self, id: &str, destination: &Path) -> Result<(), String> {
        let clip = self.detail(id)?;
        let target = checked(std::path::absolute(destination))?;
        let parent = target.parent().ok_or("Choose a destination file")?;
        let extension = if clip.kind == "screenshot" {
            "png"
        } else {
            "mp4"
        };
        if !target
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            return Err(format!("Choose a .{extension} destination file"));
        }
        let staging = parent.join(format!(".clipp-export-{}.part", unique_suffix()));
        checked(copy_new(&clip.path, &staging))?;
        let result = checked(publish_new(&staging, &target));
        if result.is_err() {
            let _ = fs::remove_file(staging);
        }
        result
    }
}

pub(super) fn epoch_millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
