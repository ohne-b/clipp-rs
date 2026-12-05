use super::{
    Library, checked,
    files::{delete_managed, publish_new, unique_suffix, valid_media_name},
    ingest::epoch_millis,
};
use clipp_protocol::Clip;
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(crate) fn stage(root: &Path) -> PathBuf {
    root.join("media")
        .join(format!("Screenshot-{}.part", unique_suffix()))
}

impl Library {
    pub(crate) fn save_screenshot(
        &self,
        staging: &Path,
        game: Option<String>,
    ) -> Result<(), String> {
        let clip = self.journal_screenshot(staging, game)?;
        checked(publish_new(staging, &clip.path))?;
        self.try_thumbnail(&clip.id, &clip.path);
        checked(
            self.db
                .execute("UPDATE clips SET ready=1 WHERE id=?1", [&clip.id]),
        )?;
        Ok(())
    }

    fn journal_screenshot(&self, staging: &Path, game: Option<String>) -> Result<Clip, String> {
        let id = staging
            .file_stem()
            .and_then(|id| id.to_str())
            .ok_or("Invalid screenshot filename")?;
        let filename = format!("{id}.png");
        if !valid_media_name(id, &filename) {
            return Err("Invalid screenshot filename".into());
        }
        let mut file = checked(File::options().read(true).write(true).open(staging))?;
        let metadata = checked(file.metadata())?;
        let mut signature = [0; 8];
        let mut end_chunk = [0; 12];
        if file.read_exact(&mut signature).is_err()
            || signature != *b"\x89PNG\r\n\x1a\n"
            || file.seek(SeekFrom::End(-12)).is_err()
            || file.read_exact(&mut end_chunk).is_err()
            || end_chunk != *b"\0\0\0\0IEND\xae\x42\x60\x82"
        {
            return Err("No complete screenshot PNG was captured".into());
        }
        checked(file.sync_all())?;
        drop(file);
        let clip = Clip {
            favorite: false,
            id: id.into(),
            title: "Screenshot".into(),
            path: staging.with_extension("png"),
            thumbnail: None,
            kind: "screenshot".into(),
            duration_ms: 0,
            created_ms: epoch_millis(metadata.created().unwrap_or_else(|_| SystemTime::now())),
            bytes: metadata.len(),
            trashed: false,
            bookmarks_ms: Vec::new(),
            game,
            game_icon: None,
        };
        self.insert(&clip, &filename, false, None)?;
        Ok(clip)
    }

    pub(super) fn recover_screenshot_staging(&self) -> Result<(), String> {
        // Only startup scans before any capture worker can write a new stage.
        let media = self.managed_dir("media")?;
        for entry in checked(fs::read_dir(media))? {
            let entry = checked(entry)?;
            let name = entry.file_name();
            if checked(entry.file_type())?.is_file()
                && let Some(name) = name.to_str()
                && let Some(id) = name
                    .strip_suffix(".part")
                    .or_else(|| name.strip_suffix(".part.tmp"))
                    .or_else(|| name.strip_suffix(".capture"))
                    .or_else(|| name.strip_suffix(".capture.tmp"))
                && id.starts_with("Screenshot-")
                && valid_media_name(id, &format!("{id}.png"))
            {
                let result = if !name.ends_with(".part") {
                    checked(delete_managed(&entry.path()))
                } else if !self.has_clip(id)? {
                    // The PNG encoder atomically renames a complete frame to .part.
                    self.journal_screenshot(&entry.path(), None).map(|_| ())
                } else {
                    Ok(())
                };
                if let Err(error) = result {
                    eprintln!("Could not recover staged screenshot {id}: {error}");
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_process::{invoke, media_command};
    use std::time::Duration;

    #[test]
    fn screenshot_lifecycle_preserves_recordings_and_original_bytes() {
        let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/media");
        let ffmpeg = media.join("ffmpeg.exe");
        if !ffmpeg.is_file() {
            eprintln!("Screenshot lifecycle test requires target/media/ffmpeg.exe");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let open =
            || Library::open(root.to_owned(), ffmpeg.clone(), media.join("ffprobe.exe")).unwrap();
        let library = open();
        let video = root.join("media/Clip-a.mp4");
        fs::write(&video, b"existing replay").unwrap();
        library
            .db
            .execute(
                "INSERT INTO clips (id,title,filename,kind,duration_ms,created_ms,bytes,ready)
             VALUES ('Clip-a','Replay clip','Clip-a.mp4','clip',1000,1,15,1)",
                [],
            )
            .unwrap();
        let staging = stage(root);
        invoke(
            media_command(&ffmpeg)
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc=s=641x359",
                    "-frames:v",
                    "1",
                    "-threads",
                    "1",
                    "-c:v",
                    "png",
                    "-f",
                    "image2",
                    "-update",
                    "1",
                ])
                .arg(&staging),
            "FFmpeg",
            Duration::from_secs(5),
        )
        .unwrap();
        let original = fs::read(&staging).unwrap();
        library
            .save_screenshot(&staging, Some("Test Game".into()))
            .unwrap();
        let browse = |library: &Library, trashed, kind, game: &str| {
            let games = if game.is_empty() {
                vec![]
            } else {
                vec![game.to_owned()]
            };
            library
                .browse(trashed, 0, 24, "", (kind, &games), (false, false))
                .unwrap()
        };
        assert_eq!(browse(&library, false, "", "").clips[0].id, "Clip-a");
        let screenshot = browse(&library, false, "screenshot", "Test Game")
            .clips
            .remove(0);
        assert!(
            screenshot
                .thumbnail
                .as_ref()
                .is_some_and(|path| path.is_file())
        );
        assert_eq!(&original[16..24], &[0, 0, 2, 129, 0, 0, 1, 103]);
        let export = root.join("original.png");
        library.export(&screenshot.id, &export).unwrap();
        assert_eq!(fs::read(&export).unwrap(), original);
        assert!(library.export(&screenshot.id, &export).is_err());
        assert!(
            library
                .export(&screenshot.id, &root.join("wrong.mp4"))
                .is_err()
        );
        library.trash(&screenshot.id).unwrap();
        assert_eq!(browse(&library, false, "screenshot", "").total, 0);
        assert_eq!(
            browse(&library, true, "all_media", "").clips[0].id,
            screenshot.id
        );
        drop(library);

        let library = open();
        library.recover().unwrap();
        library.restore(&screenshot.id).unwrap();
        assert_eq!(browse(&library, false, "screenshot", "").total, 1);
        assert!(library.purge(&screenshot.id).is_err());
        library.trash(&screenshot.id).unwrap();
        library.purge(&screenshot.id).unwrap();
        assert!(!screenshot.path.exists());
        assert!(!screenshot.thumbnail.unwrap().exists());
        assert_eq!(fs::read(export).unwrap(), original);
        assert_eq!(fs::read(video).unwrap(), b"existing replay");
        assert_eq!(library.list(false, 0, 10).unwrap().len(), 1);
        let unindexed = stage(root);
        let unverified = stage(root).with_extension("capture");
        let incomplete = unverified.with_added_extension("tmp");
        fs::write(&unverified, &original).unwrap();
        fs::write(&incomplete, &original).unwrap();
        let id = unindexed.file_stem().unwrap().to_str().unwrap();
        fs::write(&unindexed, &original).unwrap();
        assert!(library.detail(id).is_err());
        drop(library);

        let library = open();
        library.recover().unwrap();
        let recovered = library.detail(id).unwrap();
        assert!(!unverified.exists() && !incomplete.exists());
        assert!(
            library
                .detail(unverified.file_stem().unwrap().to_str().unwrap())
                .is_err()
        );
        assert_eq!(fs::read(recovered.path).unwrap(), original);
        assert!(recovered.thumbnail.unwrap().is_file());
        assert!(!unindexed.exists());
    }

    #[test]
    fn startup_recovers_journaled_screenshots_and_clears_orphan_parts() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Library::open(dir.path().to_owned(), PathBuf::new(), PathBuf::new()).unwrap();
        let library = open();
        let path = dir.path().join("media/Screenshot-a.png");
        fs::write(path.with_extension("part"), b"complete staged image").unwrap();
        let orphan = dir.path().join("media/Screenshot-b.part.tmp");
        fs::write(&orphan, b"partial image").unwrap();
        library
            .db
            .execute(
                "INSERT INTO clips (id,title,filename,kind,duration_ms,created_ms,bytes,ready)
             VALUES ('Screenshot-a','Screenshot','Screenshot-a.png','screenshot',0,1,21,0)",
                [],
            )
            .unwrap();
        drop(library);

        let library = open();
        library.recover().unwrap();
        assert!(!orphan.exists());
        assert_eq!(library.detail("Screenshot-a").unwrap().path, path);
        assert_eq!(fs::read(path).unwrap(), b"complete staged image");
    }
}
