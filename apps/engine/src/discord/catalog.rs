use crate::capture::games::{GameKey, StoreId};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    future::Future,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    pin::Pin,
    time::Duration,
};
use tokio::time::{Instant, sleep_until};

const ENDPOINT: &str = "https://discord.com/api/v10/applications/detectable";
const LIMIT: usize = 32 << 20;
const WEEK: Duration = Duration::from_secs(7 * 86400);
const RETRY: Duration = Duration::from_secs(3600);

#[derive(Deserialize, Serialize)]
struct Sku {
    distributor: String,
    id: String,
}

#[derive(Deserialize, Serialize)]
struct Executable {
    name: String,
    os: String,
    #[serde(default)]
    is_launcher: bool,
}

// Keep only the public fields needed for matching. Disk and network input
// follow the same validation path, including the two CDN path components.
#[derive(Deserialize, Serialize)]
struct Entry {
    id: String,
    name: String,
    icon_hash: Option<String>,
    #[serde(default)]
    third_party_skus: Vec<Sku>,
    #[serde(default)]
    executables: Vec<Executable>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Game {
    pub name: String,
    pub image: Option<String>,
}

#[derive(Default)]
pub(super) struct Catalog {
    games: Vec<Game>,
    stores: HashMap<StoreId, Option<usize>>,
    files: HashMap<String, Option<usize>>,
}

fn index<K: Eq + std::hash::Hash>(map: &mut HashMap<K, Option<usize>>, key: K, id: usize) {
    // Repeated aliases for one game are fine. Never guess between games.
    let slot = map.entry(key).or_insert(Some(id));
    if *slot != Some(id) {
        *slot = None;
    }
}

fn entries(bytes: &[u8]) -> Result<Vec<Entry>> {
    let rows: Vec<&serde_json::value::RawValue> = serde_json::from_slice(bytes)?;
    let mut valid = Vec::new();
    for row in rows {
        let Ok(mut entry) = serde_json::from_str::<Entry>(row.get()) else {
            continue;
        };
        if !entry.id.bytes().all(|b| b.is_ascii_digit())
            || !matches!(entry.id.parse::<u64>(), Ok(1..))
            || !crate::capture::games::valid_name(&entry.name)
            || entry.name.len() + " with clipp-rs".len() > 128
        {
            continue;
        }
        entry.icon_hash = entry
            .icon_hash
            .filter(|hash| hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
        entry.third_party_skus.retain(|sku| {
            matches!(sku.distributor.as_str(), "steam" | "epic")
                && !sku.id.is_empty()
                && sku.id.len() <= 128
        });
        entry.executables.retain(|exe| {
            (exe.os == "win32" || (cfg!(target_os = "linux") && exe.os == "linux"))
                && !exe.is_launcher
                && exe.name.len() <= 512
        });
        if !entry.executables.is_empty() || !entry.third_party_skus.is_empty() {
            valid.push(entry);
        }
    }
    ensure!(!valid.is_empty(), "Empty Discord catalog");
    Ok(valid)
}

impl Catalog {
    fn build(entries: Vec<Entry>) -> Self {
        let mut catalog = Self::default();
        for entry in entries {
            let id = catalog.games.len();
            let image = entry.icon_hash.map(|hash| {
                format!(
                    "https://cdn.discordapp.com/app-icons/{}/{hash}.png?size=512",
                    entry.id
                )
            });
            catalog.games.push(Game {
                name: entry.name,
                image,
            });
            for sku in entry.third_party_skus {
                let key = match sku.distributor.as_str() {
                    "steam" => match sku.id.parse() {
                        Ok(n) => StoreId::Steam(n),
                        Err(_) => continue,
                    },
                    "epic" => StoreId::Epic(sku.id.to_ascii_lowercase()),
                    _ => continue,
                };
                index(&mut catalog.stores, key, id);
            }
            for exe in entry.executables {
                if let Some(name) = Path::new(&exe.name).file_name().and_then(|n| n.to_str()) {
                    index(&mut catalog.files, name.to_ascii_lowercase(), id);
                }
            }
        }
        catalog
    }

    pub fn lookup(&self, key: &GameKey) -> Option<&Game> {
        let store = key.store.as_ref().and_then(|s| self.stores.get(s));
        let id = store.or_else(|| self.files.get(&key.executable))?;
        self.games.get((*id)?)
    }
}

fn read_cache(path: &Path) -> Result<(Catalog, Duration)> {
    let file = File::open(path)?;
    let age = file.metadata()?.modified()?.elapsed().unwrap_or(WEEK);
    let mut data = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
    ensure!(data.len() <= LIMIT, "Oversized cache");
    Ok((Catalog::build(entries(&data)?), WEEK.saturating_sub(age)))
}

fn save_cache(path: &Path, rows: &[Entry]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    {
        let mut writer = BufWriter::new(file.as_file_mut());
        serde_json::to_writer(&mut writer, rows)?;
        writer.flush()?;
    }
    file.persist(path)?;
    Ok(())
}

async fn download() -> Result<Vec<u8>> {
    let mut response = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("clipp-rs/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(25))
        .build()?
        .get(ENDPOINT)
        .send()
        .await?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Catalog unavailable"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= LIMIT, "Oversized catalog");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

type Load = Pin<Box<dyn Future<Output = Result<(Catalog, Duration)>>>>;

pub(super) struct Cache {
    pub catalog: Catalog,
    path: PathBuf,
    read_disk: bool,
    due: Instant,
    pending: Option<Load>,
}

impl Cache {
    pub fn new(root: &Path) -> Self {
        Self {
            catalog: Catalog::default(),
            path: root.join("discord-games-v1.json"),
            read_disk: true,
            due: Instant::now(),
            pending: None,
        }
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    // Preserve the in-flight download across RPC frames, but cancel it when
    // the game disappears, sharing stops, or the Discord connection ends.
    pub async fn refresh(&mut self) {
        sleep_until(self.due).await;
        let load = self.pending.get_or_insert_with(|| {
            let path = self.path.clone();
            let read_disk = self.read_disk;
            Box::pin(async move {
                if read_disk {
                    return tokio::task::spawn_blocking(move || read_cache(&path)).await?;
                }
                let bytes = download().await?;
                tokio::task::spawn_blocking(move || {
                    let rows = entries(&bytes)?;
                    let _ = save_cache(&path, &rows);
                    Ok((Catalog::build(rows), WEEK))
                })
                .await?
            })
        });
        let wait = match load.await {
            Ok((catalog, delay)) => {
                self.catalog = catalog;
                delay
            }
            Err(_) if self.read_disk => Duration::ZERO,
            Err(_) => RETRY,
        };
        self.pending = None;
        self.read_disk = false;
        self.due = Instant::now() + wait;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example() -> serde_json::Value {
        json!({
            "id":"356877880938070016","name":"Rocket League",
            "icon_hash":"a74899a5190c48a3e6ce9f8d2eaff348",
            "third_party_skus":[{"distributor":"steam","id":"252950"},
                {"distributor":"epic","id":"9773AA1AA54F4F7B80E44BEF04986CEA"}],
            "executables":[{"os":"win32","name":"Binaries/Win64/RocketLeague.exe"},
                {"os":"win32","name":"start.exe","is_launcher":true},
                {"os":"darwin","name":"other.exe"}]
        })
    }

    fn key(store: Option<StoreId>, exe: &str) -> GameKey {
        GameKey {
            store,
            executable: exe.into(),
        }
    }

    fn check_rocket_league(catalog: &Catalog) {
        let steam = key(Some(StoreId::Steam(252950)), "other.exe");
        let epic = key(
            Some(StoreId::Epic("9773aa1aa54f4f7b80e44bef04986cea".into())),
            "other.exe",
        );
        let game = catalog.lookup(&steam).unwrap();
        assert_eq!(game.name, "Rocket League");
        assert_eq!(Some(game), catalog.lookup(&epic));
        assert_eq!(Some(game), catalog.lookup(&key(None, "rocketleague.exe")));
        assert!(
            game.image
                .as_ref()
                .unwrap()
                .starts_with("https://cdn.discordapp.com/app-icons/356877880938070016/")
        );
    }

    #[test]
    fn cache_round_trip_retains_ids_and_skips_launchers() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("games.json");
        let rows = entries(
            json!([example(), null, {"name":"invalid"}])
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        save_cache(&path, &rows).unwrap();
        let (catalog, wait) = read_cache(&path).unwrap();
        assert!(wait > RETRY);
        check_rocket_league(&catalog);
        assert!(catalog.lookup(&key(None, "start.exe")).is_none());
        assert!(catalog.lookup(&key(None, "other.exe")).is_none());
        assert_eq!(
            catalog.games[0].image.as_deref(),
            Some(
                "https://cdn.discordapp.com/app-icons/356877880938070016/a74899a5190c48a3e6ce9f8d2eaff348.png?size=512"
            )
        );
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - WEEK)
            .unwrap();
        let (stale, wait) = read_cache(&path).unwrap();
        assert!(wait.is_zero());
        check_rocket_league(&stale);
    }

    #[test]
    fn ambiguous_executables_need_a_unique_store_match() {
        let mut second = example();
        second["id"] = json!("2");
        second["name"] = json!("Another game");
        second["third_party_skus"] = json!([{"distributor":"steam","id":"12"}]);
        second["icon_hash"] = json!("../../not-an-icon");
        let catalog =
            Catalog::build(entries(json!([example(), second]).to_string().as_bytes()).unwrap());
        assert!(catalog.lookup(&key(None, "rocketleague.exe")).is_none());
        let matched = catalog
            .lookup(&key(Some(StoreId::Steam(12)), "rocketleague.exe"))
            .unwrap();
        assert_eq!(matched.name, "Another game");
        assert!(matched.image.is_none());
        assert!(entries(b"[]").is_err());
        assert!(entries(b"broken").is_err());
    }

    #[tokio::test]
    #[ignore = "requires Discord's public catalog, never connects to a Discord account"]
    async fn live_catalog_matches_both_stores_and_the_windows_executable() {
        let bytes = download().await.unwrap();
        let rows = entries(&bytes).unwrap();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("games.json");
        save_cache(&path, &rows).unwrap();
        println!(
            "{} games, {} downloaded bytes, {} cached bytes",
            rows.len(),
            bytes.len(),
            path.metadata().unwrap().len()
        );
        check_rocket_league(&read_cache(&path).unwrap().0);
    }
}
