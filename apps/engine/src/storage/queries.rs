use super::{Library, checked, files::valid_media_name};
use clipp_protocol::Clip;
use rusqlite::{OptionalExtension, Row, params};
use serde::Deserialize;
use std::{fs::File, io::Read, path::Path};

const COLUMNS: &str = "id, title, filename, kind, duration_ms, created_ms, bytes, trashed, game";
pub(super) const MAX_RETURNED_BOOKMARKS: usize = 4096;

impl Library {
    pub fn list(&self, trashed: bool, offset: u32, limit: u32) -> Result<Vec<Clip>, String> {
        let mut query = checked(self.db.prepare(&format!(
            "SELECT {COLUMNS} FROM clips WHERE ready=1 AND trashed BETWEEN ?1 AND ?2 AND kind!='screenshot'
             ORDER BY created_ms DESC, id DESC LIMIT ?3 OFFSET ?4"
        )))?;
        let highest_state = if trashed { 2 } else { 0 };
        let rows = checked(
            query.query_map(params![trashed, highest_state, limit, offset], |row| {
                self.clip(row, false)
            }),
        )?;
        checked(rows.collect())
    }

    pub fn browse(
        &self,
        trashed: bool,
        offset: u32,
        limit: u32,
        query: &str,
        (kind, game): (&str, &str),
        oldest: bool,
    ) -> Result<clipp_protocol::Page, String> {
        if !(1..=64).contains(&limit)
            || query.len() > 256
            || game.len() > 256
            || !matches!(
                kind,
                "" | "session" | "clip" | "import" | "screenshot" | "all_media"
            )
        {
            return Err("Invalid library query".into());
        }
        // The original Browse and List responses contain videos understood by v1 dashboards.
        let filter = "ready=1 AND trashed BETWEEN ?1 AND ?2
                      AND (?3='all_media' OR kind=?3 OR (?3='' AND kind!='screenshot'))
                      AND (?4='' OR instr(lower(title),lower(?4))>0)";
        let filter = format!("{filter} AND (?5='' OR game=?5)");
        let end = if trashed { 2 } else { 0 };
        let tx = checked(self.db.unchecked_transaction())?;
        let total: i64 = checked(tx.query_row(
            &format!("SELECT COUNT(*) FROM clips WHERE {filter}"),
            params![trashed, end, kind, query, game],
            |row| row.get(0),
        ))?;
        let order = if oldest { "ASC" } else { "DESC" };
        let clips = {
            let mut rows=checked(tx.prepare(&format!("SELECT {COLUMNS} FROM clips WHERE {filter} ORDER BY created_ms {order},id {order} LIMIT ?6 OFFSET ?7")))?;
            let found = checked(rows.query_map(
                params![trashed, end, kind, query, game, limit, offset],
                |row| self.clip(row, false),
            ))?;
            checked(found.collect())?
        };
        let games = self.game_names(trashed, "")?;
        checked(tx.commit())?;
        Ok(clipp_protocol::Page {
            clips,
            total: total as u64,
            games,
        })
    }

    pub fn game_names(&self, trashed: bool, after: &str) -> Result<Vec<String>, String> {
        if after.len() > 256 {
            return Err("Invalid game filter".into());
        }
        let mut query = checked(self.db.prepare(
            "SELECT DISTINCT game FROM clips WHERE ready=1 AND trashed BETWEEN ?1 AND ?2
             AND game > ?3 ORDER BY game LIMIT ?4",
        ))?;
        let rows = checked(query.query_map(
            params![
                trashed,
                if trashed { 2 } else { 0 },
                after,
                clipp_protocol::GAME_PAGE_SIZE as i64
            ],
            |row| row.get(0),
        ))?;
        checked(rows.collect())
    }
    pub fn detail(&self, id: &str) -> Result<Clip, String> {
        checked(
            self.db
                .query_row(
                    &format!("SELECT {COLUMNS} FROM clips WHERE id=?1 AND ready=1 AND trashed<2"),
                    [id],
                    |row| self.clip(row, true),
                )
                .optional(),
        )?
        .ok_or_else(|| "Clip was not found".into())
    }

    fn clip(&self, row: &Row<'_>, with_bookmarks: bool) -> rusqlite::Result<Clip> {
        let id: String = row.get(0)?;
        let filename: String = row.get(2)?;
        if !valid_media_name(&id, &filename) {
            return Err(rusqlite::Error::InvalidPath(filename.into()));
        }
        let thumbnail = self.thumbnail_path(&id);
        let path = self.root.join("media").join(filename);
        let kind: String = row.get(3)?;
        let duration_ms = get_u64(row, 4)?;
        let bookmarks_ms = if with_bookmarks && kind == "session" {
            read_bookmarks(&path, duration_ms)
        } else {
            Vec::new()
        };
        let game: Option<String> = row.get(8)?;
        let game_icon = game
            .as_ref()
            .map(|name| crate::capture::games::icon_path(&self.root, name))
            .filter(|p| p.is_file());
        let game: Option<String> = row.get(8)?;
        let game_icon = game
            .as_ref()
            .map(|name| crate::capture::games::icon_path(&self.root, name))
            .filter(|p| p.is_file());
        Ok(Clip {
            id,
            title: row.get(1)?,
            path,
            thumbnail: thumbnail.is_file().then_some(thumbnail),
            kind,
            duration_ms,
            created_ms: get_u64(row, 5)?,
            bytes: get_u64(row, 6)?,
            trashed: row.get::<_, i64>(7)? != 0,
            bookmarks_ms,
            game,
            game_icon,
        })
    }
}

#[derive(Deserialize)]
struct Bookmarks {
    timestamps_ms: Vec<u64>,
}

fn read_bookmarks(video: &Path, duration_ms: u64) -> Vec<u64> {
    fn read(path: &Path) -> Option<Bookmarks> {
        const LIMIT: usize = MAX_RETURNED_BOOKMARKS * 21 + 1024;
        let mut bytes = Vec::new();
        File::open(path)
            .ok()?
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > LIMIT {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }
    read(&video.with_extension("bookmarks.json"))
        .into_iter()
        .flat_map(|data| data.timestamps_ms)
        .filter(|&time| time <= duration_ms)
        .take(MAX_RETURNED_BOOKMARKS)
        .collect()
}

fn get_u64(row: &Row<'_>, column: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(column)?;
    value
        .try_into()
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
}
