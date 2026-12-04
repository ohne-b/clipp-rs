use super::manifest::{
    self, MANIFEST_LIMIT, RELEASES, SIGNATURE_LIMIT, SignedManifest, asset, version,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, StatusCode, header::LOCATION};
use semver::Version;
use serde::Deserialize;
use std::{io::Write, time::Duration};

const API: &str = "https://api.github.com/repos/ohne-b/clipp-rs/releases";
const PAGE_LIMIT: u64 = 2 * 1024 * 1024;
const PAGES: usize = 10;

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("clipp-rs/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(15))
        .build()?)
}

fn cdn_redirect(location: &str) -> bool {
    if location.len() > 16 * 1024
        || !location
            .bytes()
            .all(|c| c.is_ascii_graphic() && c != b'\\' && c != b'#')
    {
        return false;
    }
    let path = location.split('?').next().unwrap_or_default();
    [
        "release-assets.githubusercontent.com",
        "objects.githubusercontent.com",
    ]
    .iter()
    .any(|host| {
        path.strip_prefix(&format!("https://{host}/github-production-release-asset/"))
            .is_some_and(|tail| {
                tail.split('/').all(|segment| {
                    !segment.is_empty()
                        && segment
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
                })
            })
    })
}

// Initial URLs are built exclusively from the constants above and validated release tags.
async fn get(client: &Client, url: &str) -> Result<reqwest::Response> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    for _ in 0..3 {
        if !response.status().is_redirection() {
            return Ok(response);
        }
        ensure!(url.starts_with(RELEASES), "Unexpected GitHub API redirect");
        let next = response
            .headers()
            .get(LOCATION)
            .context("Missing release redirect")?
            .to_str()?;
        ensure!(
            cdn_redirect(next),
            "Release redirected outside GitHub release assets"
        );
        response = client
            .get(next)
            .send()
            .await
            .map_err(reqwest::Error::without_url)?;
    }
    ensure!(
        !response.status().is_redirection(),
        "Too many release redirects"
    );
    Ok(response)
}

async fn read(
    mut response: reqwest::Response,
    limit: u64,
    mut write: impl FnMut(&[u8]) -> Result<()>,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<()> {
    ensure!(
        response.status() == StatusCode::OK,
        "GitHub returned HTTP {}",
        response.status()
    );
    let length = response.content_length();
    ensure!(
        length.is_none_or(|n| n <= limit),
        "Release asset exceeds its size limit"
    );
    let mut received = 0;
    while let Some(bytes) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        received += bytes.len() as u64;
        ensure!(received <= limit, "Release asset exceeds its size limit");
        write(&bytes)?;
        progress(received, length);
    }
    ensure!(
        length.is_none_or(|n| n == received),
        "Incomplete release download"
    );
    Ok(())
}

async fn bytes(response: reqwest::Response, limit: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    read(
        response,
        limit,
        |chunk| {
            data.extend_from_slice(chunk);
            Ok(())
        },
        |_, _| {},
    )
    .await?;
    Ok(data)
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

impl Entry {
    fn candidate(&self, prereleases: bool) -> Option<Version> {
        let v = version(self.tag_name.strip_prefix('v')?).ok()?;
        (!self.draft
            && (prereleases || (!self.prerelease && v.pre.is_empty()))
            && self.assets.iter().any(|a| a.name == "latest.json"))
        .then_some(v)
    }
}

async fn latest(client: &Client, prereleases: bool) -> Result<Option<Version>> {
    if !prereleases {
        let response = get(client, &format!("{API}/latest")).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let entry: Entry = serde_json::from_slice(&bytes(response, PAGE_LIMIT).await?)?;
        return Ok(Some(entry.candidate(false).context(
            "Latest stable release has invalid or missing update metadata",
        )?));
    }
    let mut best = None;
    for page in 1..=PAGES {
        let data = bytes(
            get(client, &format!("{API}?per_page=100&page={page}")).await?,
            PAGE_LIMIT,
        )
        .await?;
        let entries: Vec<Entry> = serde_json::from_slice(&data)?;
        ensure!(entries.len() <= 100, "Too many releases on one page");
        best = best.max(
            entries
                .iter()
                .filter_map(|entry| entry.candidate(true))
                .max(),
        );
        if entries.len() < 100 {
            return Ok(best);
        }
    }
    bail!("Release history exceeds the update check limit")
}

pub async fn discover(prereleases: bool) -> Result<Option<(Version, SignedManifest)>> {
    let client = client()?;
    let Some(tag) = latest(&client, prereleases).await? else {
        return Ok(None);
    };
    let json = bytes(
        get(&client, &asset(&tag, "latest.json")).await?,
        MANIFEST_LIMIT as u64,
    )
    .await?;
    let sig = bytes(
        get(&client, &asset(&tag, "latest.json.minisig")).await?,
        SIGNATURE_LIMIT as u64,
    )
    .await?;
    let manifest = SignedManifest {
        json,
        signature: String::from_utf8(sig)?,
    };
    let release = manifest.authenticate(&manifest::public_key()?, &tag)?;
    Ok(release
        .eligible(&version(manifest::CURRENT)?, prereleases)
        .then_some((tag, manifest)))
}

pub async fn setup_response(release: &manifest::Release) -> Result<reqwest::Response> {
    get(&client()?, &release.setup_url).await
}

pub async fn write_setup(
    response: reqwest::Response,
    file: &mut std::fs::File,
    mut available: impl FnMut() -> Result<u64>,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<()> {
    let reserve = crate::capture::FREE_SPACE_RESERVE;
    ensure!(
        available()?.saturating_sub(response.content_length().unwrap_or(0)) > reserve,
        "The update needs more space to keep recording safely"
    );
    read(
        response,
        manifest::SETUP_LIMIT,
        |chunk| {
            ensure!(
                available()?.saturating_sub(chunk.len() as u64) > reserve,
                "Update stopped to preserve recording space"
            );
            file.write_all(chunk)?;
            Ok(())
        },
        progress,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirects_stay_on_github_asset_storage() {
        let good = "https://release-assets.githubusercontent.com/github-production-release-asset/123/abc-42?token=xx%2F";
        assert!(cdn_redirect(good));
        for bad in [
            good.replace("https:", "http:"),
            good.replace(".com/", ".com.example/"),
            good.replace(".com/", ".com:80/"),
            good.replace(".com/", ".com@example.com/"),
            good.replace("123/", "%2e%2e/"),
            good.replace("123/", "../"),
            good.replace("123/", "a\\b/"),
        ] {
            assert!(!cdn_redirect(&bad));
        }
    }
}
