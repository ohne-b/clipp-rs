use super::{
    Library, checked,
    files::{delete_managed, publish_new, unique_suffix, valid_media_name},
    ingest::epoch_millis,
};
use clipp_protocol::Clip;
use std::{
    fs::{self, File},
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
        let id = staging
            .file_stem()
            .and_then(|id| id.to_str())
            .ok_or("Invalid screenshot filename")?;
        let filename = format!("{id}.png");
        if !valid_media_name(id, &filename) {
            return Err("Invalid screenshot filename".into());
        }
        let file = checked(File::options().write(true).open(staging))?;
        let metadata = checked(file.metadata())?;
        if metadata.len() == 0 {
            return Err("No screenshot frame was captured".into());
        }
        checked(file.sync_all())?;
        drop(file);
        let clip = Clip {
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
        checked(publish_new(staging, &clip.path))?;
        self.try_thumbnail(id, &clip.path);
        checked(
            self.db
                .execute("UPDATE clips SET ready=1 WHERE id=?1", [id]),
        )?;
        Ok(())
    }

    pub(super) fn clean_screenshot_staging(&self) -> Result<(), String> {
        // Only startup can remove an orphan while no capture worker holds the staging directory.
        let media = self.managed_dir("media")?;
        for entry in checked(fs::read_dir(media))? {
            let entry = checked(entry)?;
            let name = entry.file_name();
            if let Some(name) = name.to_str()
                && let Some(id) = name
                    .strip_suffix(".part")
                    .or_else(|| name.strip_suffix(".part.tmp"))
                && id.starts_with("Screenshot-")
                && valid_media_name(id, &format!("{id}.png"))
                && (name.ends_with(".tmp") || !self.has_clip(id)?)
                && let Err(error) = delete_managed(&entry.path())
            {
                eprintln!("Could not clear unfinished screenshot {id}: {error}");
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
        let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/media");
        let ffmpeg = media.join("ffmpeg.exe");
        if !ffmpeg.is_file() {
            eprintln!("Screenshot lifecycle test requires tools/media/ffmpeg.exe");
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
        let browse = |library: &Library, trashed, kind, game| {
            library
                .browse(trashed, 0, 24, "", (kind, game), false)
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
    }

    #[test]
    fn startup_recovers_journaled_screenshots_and_clears_orphan_parts() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Library::open(dir.path().to_owned(), PathBuf::new(), PathBuf::new()).unwrap();
        let library = open();
        let path = dir.path().join("media/Screenshot-a.png");
        fs::write(path.with_extension("part"), b"complete staged image").unwrap();
        let orphan = dir.path().join("media/Screenshot-b.part");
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
