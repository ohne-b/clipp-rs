use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use std::io::Read;

pub const RELEASES: &str = "https://github.com/ohne-b/clipp-rs/releases";
pub const MANIFEST_LIMIT: usize = 64 * 1024;
const SIGNATURE_LIMIT: usize = 4096;
pub const SETUP_LIMIT: u64 = 512 * 1024 * 1024;
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub fn public_key() -> Result<PublicKey> {
    parse_key(env!("CLIPP_UPDATE_PUBLIC_KEY"))
}

pub(super) fn parse_key(text: &str) -> Result<PublicKey> {
    let bytes = STANDARD.decode(text)?;
    ensure!(
        bytes.len() == 42 && bytes.starts_with(b"Ed"),
        "This build has no valid clipp-rs update verification key"
    );
    PublicKey::from_base64(text).context("This build has no valid clipp-rs update verification key")
}

pub fn version(value: &str) -> Result<Version> {
    ensure!(value.len() <= 64, "Release tag is too long");
    let v = Version::parse(value)?;
    ensure!(
        v.build.is_empty() && [v.major, v.minor, v.patch].into_iter().all(|n| n <= 65535),
        "Unsupported release version"
    );
    if !v.pre.is_empty() {
        let valid = v.pre.as_str().split_once('.').is_some_and(|(stage, n)| {
            matches!(stage, "alpha" | "beta" | "rc") && n.parse::<u16>().is_ok_and(|n| n < 20000)
        });
        ensure!(valid, "Unsupported prerelease tag");
    }
    Ok(v)
}

#[cfg(windows)]
pub fn setup_name(v: &Version) -> String {
    format!("clipp-rs-{v}-windows-x64-setup.exe")
}

pub fn asset(v: &Version, name: &str) -> String {
    format!("{RELEASES}/download/v{v}/{name}")
}

// Only consume installation fields. Notes, dates and other platforms are
// publisher metadata and can evolve independently of this client.
#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "schemaVersion")]
    schema: u32,
    version: String,
    #[cfg(windows)]
    platforms: Platforms,
    #[cfg(target_os = "linux")]
    platforms: std::collections::BTreeMap<String, Artifact>,
}

#[cfg(windows)]
#[derive(Deserialize)]
struct Platforms {
    #[serde(rename = "windows-x86_64-nsis")]
    windows: Artifact,
}

#[derive(Deserialize)]
struct Artifact {
    url: String,
    signature: String,
}

pub struct Release {
    pub version: Version,
    pub setup_url: String,
    setup_signature: Signature,
}

fn signature(text: &str) -> Result<Signature> {
    ensure!(
        text.len() <= SIGNATURE_LIMIT
            && text.lines().count() == 4
            && text.starts_with("untrusted comment: "),
        "Malformed release signature"
    );
    Signature::decode(text).context("Invalid Minisign encoding")
}

pub fn parse(json: &[u8], expected: &Version) -> Result<Release> {
    ensure!(
        json.len() <= MANIFEST_LIMIT,
        "Release metadata exceeds 64 KiB"
    );
    let manifest: Manifest = serde_json::from_slice(json)?;
    let v = version(&manifest.version)?;
    ensure!(
        manifest.schema == 2 && v == *expected,
        "Metadata does not match the selected release"
    );
    #[cfg(windows)]
    let (artifact, filename, purpose) = (manifest.platforms.windows, setup_name(&v), "desktop");
    #[cfg(target_os = "linux")]
    let (artifact, filename, purpose) = {
        let package = clipp_protocol::installation::Package::running()?;
        let mut platforms = manifest.platforms;
        let artifact = platforms
            .remove(package.platform())
            .context("Missing Linux release artifact")?;
        (
            artifact,
            format!("clipp-rs-{v}-linux-x64.{}", package.extension()),
            package.platform(),
        )
    };
    ensure!(artifact.url == asset(&v, &filename), "Unexpected setup URL");
    ensure!(
        artifact.signature.len() <= SIGNATURE_LIMIT * 2,
        "Setup signature is too large"
    );
    let decoded = STANDARD.decode(artifact.signature)?;
    let setup_signature = signature(std::str::from_utf8(&decoded)?)?;
    ensure!(
        setup_signature.trusted_comment() == format!("{purpose}:{v}"),
        "Setup signature has the wrong release or purpose"
    );
    Ok(Release {
        version: v,
        setup_url: artifact.url,
        setup_signature,
    })
}

impl Release {
    pub fn eligible(&self, current: &Version, prereleases: bool) -> bool {
        self.version > *current && (prereleases || self.version.pre.is_empty())
    }

    pub fn verify_setup(
        &self,
        reader: impl Read,
        key: &PublicKey,
        mut cancelled: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        let mut reader = reader.take(SETUP_LIMIT + 1);
        let mut verifier = key.verify_stream(&self.setup_signature)?;
        let mut total = 0;
        let mut buf = vec![0; 128 * 1024];
        loop {
            cancelled()?;
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            ensure!(total <= SETUP_LIMIT, "Setup exceeds 512 MiB");
            verifier.update(&buf[..n]);
        }
        ensure!(total > 0, "Empty setup");
        verifier
            .finalize()
            .context("Setup signature verification failed")
    }
}
