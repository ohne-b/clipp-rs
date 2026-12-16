use super::{
    Library, checked,
    files::{publish_new, recording_name, valid_media_name},
};
use std::fs;

impl Library {
    pub fn recover(&self) -> Result<(), String> {
        self.clean_share_cache();
        let media = self.root.join("media");
        let purges = {
            let mut query = checked(self.db.prepare("SELECT id FROM clips WHERE trashed=2"))?;
            let rows = checked(query.query_map([], |row| row.get::<_, String>(0)))?;
            checked(rows.collect::<rusqlite::Result<Vec<_>>>())?
        };
        for id in purges {
            if let Err(error) = self.purge(&id) {
                eprintln!("Could not finish permanent deletion for {id}: {error}");
            }
        }
        let pending = {
            let mut query = checked(
                self.db
                    .prepare("SELECT id, filename FROM clips WHERE ready=0"),
            )?;
            let rows = checked(query.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }))?;
            checked(rows.collect::<rusqlite::Result<Vec<_>>>())?
        };
        for (id, filename) in pending {
            if !valid_media_name(&id, &filename) {
                return Err("An unfinished library item has an invalid media filename".into());
            }
            let path = media.join(filename);
            let staging = path.with_extension("part");
            if !checked(path.try_exists())?
                && checked(staging.try_exists())?
                && let Err(error) = publish_new(&staging, &path)
            {
                eprintln!("Could not publish recovered library item {id}: {error}");
                continue;
            }
            if path.is_file() {
                self.try_thumbnail(&id, &path);
                checked(
                    self.db
                        .execute("UPDATE clips SET ready=1 WHERE id=?1", [&id]),
                )?;
            } else {
                checked(
                    self.db
                        .execute("DELETE FROM clips WHERE id=?1 AND ready=0", [&id]),
                )?;
            }
        }
        for file in checked(fs::read_dir(media))? {
            let file = checked(file)?;
            if !checked(file.file_type())?.is_file() {
                continue;
            }
            let name = file.file_name();
            let name = name.to_string_lossy();
            if (name.starts_with("Import-") || name.starts_with("Edit-"))
                && let Some(id) = name.strip_suffix(".part")
                && valid_media_name(id, &format!("{id}.mp4"))
                && !self.has_clip(id)?
                && let Err(error) = fs::remove_file(file.path())
            {
                eprintln!("Could not clean up {name}: {error}");
            }
            if let Some((id, kind)) = recording_name(&name)
                && !self.has_clip(id)?
                && let Err(error) = self.ingest_recording(&file.path(), kind)
            {
                eprintln!("Could not recover {name}: {error}");
            }
        }
        Ok(())
    }
}
