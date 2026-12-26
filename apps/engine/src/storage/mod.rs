mod edit;
mod files;
mod ingest;
mod queries;
mod recovery;
pub(crate) mod screenshot;
pub(crate) mod settings;
#[cfg(test)]
mod tests;
mod video;
pub(crate) use files::publish_new;

use anyhow::Context;
use clipp_protocol::Clip;
use files::{delete_managed, valid_media_name};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) fn data_root() -> anyhow::Result<PathBuf> {
    let scope = clipp_protocol::scope()?;
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Missing LocalAppData")?);
    #[cfg(target_os = "linux")]
    let base = ["XDG_DATA_HOME", "HOME"]
        .into_iter()
        .find_map(|var| {
            let path = PathBuf::from(std::env::var_os(var)?);
            if !path.is_absolute() {
                return None;
            }
            Some(if var == "HOME" {
                path.join(".local/share")
            } else {
                path
            })
        })
        .context("Set XDG_DATA_HOME or HOME to an absolute path")?;
    Ok(if scope == "app" {
        base.join("clipp-rs")
    } else {
        base.join("clipp-rs-tests").join(scope)
    })
}

pub struct Library {
    root: PathBuf,
    db: Connection,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl Library {
    pub fn open(root: PathBuf, ffmpeg: PathBuf, ffprobe: PathBuf) -> Result<Self, String> {
        let root = checked(std::path::absolute(root))?;
        checked(fs::create_dir_all(root.join("media")))?;
        checked(fs::create_dir_all(root.join("thumbnails")))?;
        let db = checked(Connection::open(root.join("library.sqlite3")))?;
        checked(db.busy_timeout(Duration::from_secs(3)))?;
        checked(db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS clips (
                 id TEXT PRIMARY KEY, title TEXT NOT NULL, filename TEXT NOT NULL UNIQUE,
                 kind TEXT NOT NULL, duration_ms INTEGER NOT NULL, created_ms INTEGER NOT NULL,
                 bytes INTEGER NOT NULL, ready INTEGER NOT NULL, trashed INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS favorites (clip_id TEXT PRIMARY KEY);
             CREATE TRIGGER IF NOT EXISTS forget_favorite AFTER DELETE ON clips BEGIN
                DELETE FROM favorites WHERE clip_id=old.id;
             END;
             CREATE INDEX IF NOT EXISTS clips_listing
             ON clips (trashed, ready, created_ms DESC, id DESC);",
        ))?;
        for (name, definition) in [
            ("source_sha256", "BLOB"),
            ("game", "TEXT"),
            ("trashed_ms", "INTEGER"),
        ] {
            let exists: bool = checked(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('clips') WHERE name=?1)",
                [name],
                |row| row.get(0),
            ))?;
            if !exists {
                checked(db.execute(
                    &format!("ALTER TABLE clips ADD COLUMN {name} {definition}"),
                    [],
                ))?;
            }
        }
        checked(db.execute("CREATE INDEX IF NOT EXISTS clips_game ON clips (trashed, game, created_ms, id) WHERE ready=1 AND game IS NOT NULL", []))?;
        checked(db.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS clips_import_digest ON clips (source_sha256)
             WHERE source_sha256 IS NOT NULL",
            [],
        ))?;
        // Old libraries only recorded the Trash flag. Give these items a full interval.
        checked(db.execute(
            "UPDATE clips SET trashed_ms=?1 WHERE trashed=1 AND ready=1 AND trashed_ms IS NULL",
            [now_ms()],
        ))?;
        let library = Self {
            root,
            db,
            ffmpeg,
            ffprobe,
        };
        if let Err(error) = library.recover_screenshot_staging() {
            eprintln!("Could not check unfinished screenshots: {error}");
        }
        library.register_bookmark_filter()?;
        Ok(library)
    }

    pub fn open_catalog(root: PathBuf) -> Result<Self, String> {
        let root = checked(std::path::absolute(root))?;
        let db = checked(Connection::open_with_flags(
            root.join("library.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_WRITE,
        ))?;
        checked(db.busy_timeout(Duration::from_secs(3)))?;
        let library = Self {
            root,
            db,
            ffmpeg: PathBuf::new(),
            ffprobe: PathBuf::new(),
        };
        library.register_bookmark_filter()?;
        Ok(library)
    }

    pub fn used_bytes(&self) -> Result<u64, String> {
        checked(self.db.query_row(
            "SELECT COALESCE(SUM(bytes),0) FROM clips WHERE ready=1",
            [],
            |r| r.get::<_, i64>(0),
        ))
        .map(|n| n.max(0) as u64)
    }

    pub fn enforce_budget(&self, gib: u32, newest: &str) -> Result<u64, String> {
        let mut used = self.used_bytes()?;
        while gib > 0 && used > u64::from(gib) * (1 << 30) {
            let item: Option<(String, i64)> = checked(
                self.db
                    .query_row(
                        "SELECT id,bytes FROM clips
                 WHERE ready=1 AND id!=?1 AND kind IN ('clip','session','screenshot')
                   AND NOT EXISTS (SELECT 1 FROM favorites WHERE clip_id=clips.id)
                 ORDER BY trashed DESC,created_ms,id LIMIT 1",
                        [newest],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional(),
            )?;
            let Some((id, size)) = item else {
                break;
            };
            // A favorite may have been set since the eviction candidate was selected.
            if checked(self.db.execute(
                "UPDATE clips SET trashed=2 WHERE id=?1 AND NOT EXISTS
                 (SELECT 1 FROM favorites WHERE clip_id=?1)",
                [&id],
            ))? == 0
            {
                continue;
            }
            self.purge(&id)?;
            used = used.saturating_sub(size.max(0) as u64);
        }
        Ok(used)
    }

    pub fn favorite(&self, id: &str, enabled: bool) -> Result<(), String> {
        let tx = checked(rusqlite::Transaction::new_unchecked(
            &self.db,
            rusqlite::TransactionBehavior::Immediate,
        ))?;
        let exists: bool = checked(tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM clips WHERE id=?1 AND ready=1 AND trashed<2)",
            [id],
            |r| r.get(0),
        ))?;
        if !exists {
            return Err("Clip was not found".into());
        }
        let sql = if enabled {
            "INSERT OR IGNORE INTO favorites(clip_id) VALUES (?1)"
        } else {
            "DELETE FROM favorites WHERE clip_id=?1"
        };
        checked(tx.execute(sql, [id]))?;
        checked(tx.commit())
    }

    pub fn expire_trash(&self, days: u32) -> Result<bool, String> {
        self.expire_trash_at(days, now_ms())
    }

    fn expire_trash_at(&self, days: u32, now_ms: i64) -> Result<bool, String> {
        if days == 0 {
            return Ok(false);
        }
        let Some(cutoff) = now_ms.checked_sub(i64::from(days) * 86_400_000) else {
            return Ok(false);
        };
        let ids = {
            let mut query =
                checked(self.db.prepare(
                    "SELECT id FROM clips WHERE ready=1 AND trashed=1 AND trashed_ms <= ?1",
                ))?;
            let rows = checked(query.query_map([cutoff], |row| row.get::<_, String>(0)))?;
            checked(rows.collect::<rusqlite::Result<Vec<_>>>())?
        };
        if ids.is_empty() {
            return Ok(false);
        }
        self.trash_batch(clipp_protocol::TrashAction::Delete(ids))?;
        Ok(true)
    }

    pub fn trash_batch(&self, action: clipp_protocol::TrashAction) -> Result<String, String> {
        use clipp_protocol::TrashAction;
        type Operation = fn(&Library, &str) -> Result<(), String>;
        let (ids, operation, success): (_, Operation, _) = match action {
            TrashAction::Move(ids) => (ids, Self::trash, "Moved to Trash"),
            TrashAction::Restore(ids) => (ids, Self::restore, "Restored from Trash"),
            TrashAction::Delete(ids) => (ids, Self::purge, "Deleted from Trash"),
            TrashAction::Empty => {
                let mut query = checked(
                    self.db
                        .prepare("SELECT id FROM clips WHERE ready=1 AND trashed=1"),
                )?;
                let rows = checked(query.query_map([], |row| row.get::<_, String>(0)))?;
                let ids = checked(rows.collect::<rusqlite::Result<Vec<_>>>())?;
                (ids, Self::purge, "Deleted from Trash")
            }
        };
        let mut failures = 0;
        let mut first_error = None;
        for id in &ids {
            if let Err(error) = operation(self, id) {
                failures += 1;
                first_error.get_or_insert(error);
            }
        }
        if let Some(error) = first_error {
            return Err(format!("{failures} of {} failed. {error}", ids.len()));
        }
        Ok(success.into())
    }

    pub fn trash(&self, id: &str) -> Result<(), String> {
        self.set_trashed(id, true)
    }

    pub fn restore(&self, id: &str) -> Result<(), String> {
        self.set_trashed(id, false)
    }

    pub fn purge(&self, id: &str) -> Result<(), String> {
        let filename: String = checked(
            self.db
                .query_row(
                    "SELECT filename FROM clips WHERE id=?1 AND ready=1 AND trashed IN(1,2)",
                    [id],
                    |row| row.get(0),
                )
                .optional(),
        )?
        .ok_or("Only items in Trash can be permanently deleted")?;
        if !valid_media_name(id, &filename) {
            return Err("Clip has an invalid media filename".into());
        }
        let media = self.managed_dir("media")?.join(filename);
        let thumb = self.managed_dir("thumbnails")?.join(format!("{id}.jpg"));
        checked(
            self.db
                .execute("UPDATE clips SET trashed=2 WHERE id=?1", [id]),
        )?;
        checked(delete_managed(&media))?;
        checked(delete_managed(&thumb))?;
        if id.starts_with("Session-") || id.starts_with("Edit-") {
            checked(delete_managed(&media.with_extension("bookmarks.json")))?;
        }
        checked(
            self.db
                .execute("DELETE FROM clips WHERE id=?1 AND trashed=2", [id]),
        )?;
        Ok(())
    }

    fn managed_dir(&self, dir: &str) -> Result<PathBuf, String> {
        let parent = self.root.parent().ok_or("Invalid library directory")?;
        let name = self.root.file_name().ok_or("Invalid library directory")?;
        let expected = checked(fs::canonicalize(parent))?.join(name).join(dir);
        if checked(fs::canonicalize(self.root.join(dir)))? != expected {
            return Err("Library media directories must remain in the data folder".into());
        }
        Ok(expected)
    }

    fn set_trashed(&self, id: &str, trashed: bool) -> Result<(), String> {
        let updated = checked(self.db.execute(
            "UPDATE clips SET trashed=?2,
             trashed_ms=CASE WHEN ?2 THEN COALESCE(trashed_ms,?3) END
             WHERE id=?1 AND ready=1 AND trashed<2",
            params![id, trashed, now_ms()],
        ))?;
        if updated == 0 {
            return Err("Clip was not found".into());
        }
        Ok(())
    }

    fn insert(
        &self,
        clip: &Clip,
        filename: &str,
        ready: bool,
        digest: Option<&[u8]>,
    ) -> Result<(), String> {
        checked(self.db.execute(
            "INSERT INTO clips (id, title, filename, kind, duration_ms, created_ms, bytes, ready, source_sha256, game)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                clip.id,
                clip.title,
                filename,
                clip.kind,
                checked(i64::try_from(clip.duration_ms))?,
                checked(i64::try_from(clip.created_ms))?,
                checked(i64::try_from(clip.bytes))?,
                ready,
                digest,
                clip.game,
            ],
        ))?;
        Ok(())
    }

    fn finish_publish(&self, id: &str, path: &Path) -> Result<(), String> {
        self.try_thumbnail(id, path);
        checked(
            self.db
                .execute("UPDATE clips SET ready=1 WHERE id=?1", [id]),
        )?;
        Ok(())
    }

    fn has_clip(&self, id: &str) -> Result<bool, String> {
        checked(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM clips WHERE id=?1)",
            [id],
            |row| row.get(0),
        ))
    }

    fn thumbnail_path(&self, id: &str) -> PathBuf {
        self.root.join("thumbnails").join(format!("{id}.jpg"))
    }
}

fn now_ms() -> i64 {
    ingest::epoch_millis(std::time::SystemTime::now()) as i64
}

fn checked<T, E: std::fmt::Display>(result: Result<T, E>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}
