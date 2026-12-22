# Releasing Clipp-RS for Windows

[Signing setup](#signing-and-github-configuration) · [Publish](#publish-the-tested-installer) · [Test the tools](#test-the-release-tools)

## Prepare a version

1. Write user-visible changes under **Unreleased** in the [changelog](../CHANGELOG.md).
   Use a prefix like `feat:` or `fix:` and end each PR-backed item with its
   linked number in parentheses. Markdown lists, paragraphs and subheadings
   are supported. Leave the comparison and issue links to the workflow.
2. For a stable release, include changes since the last stable version, even
   those already in prerelease notes. Remove duplicates and keep PR links.
3. On `main`, run [Prepare release](../.github/workflows/prepare-release.yml)
   with a bare version. Review the dated changelog, Cargo files and Windows
   resources in the draft PR. Mark it ready for PR checks.
4. For installer checks before merge, run [Validation](../.github/workflows/validation.yml)
   on the release branch. Merge when authorized with
   `chore(release): prepare VERSION (#NUMBER)`.
5. Require successful Validation on the resulting `main` commit. Start a manual
   run if automatic validation skipped it. This tests the workspace, portable
   files, setup and isolated installs, then uploads the installer and build record.

Use an increasing `MAJOR.MINOR.PATCH` with 16-bit components. For prereleases,
append one of the suffixes below with `N` from 0 to 19999.

| Suffix | Fourth Windows component | Compare with |
| --- | --- | --- |
| `-alpha.N` | `N` | Previous release |
| `-beta.N` | `20000 + N` | Previous release |
| `-rc.N` | `40000 + N` | Previous release |
| Stable (no suffix) | `65535` | Previous stable release |

## Publish the tested installer

Use a clean checkout of the validated `main` commit on the Windows account
with the signing identity. The GitHub CLI needs read access to repository
contents and Actions artifacts. Choose a fresh proof filename.

```powershell
$version = node scripts/release.mjs version
$proof = ".\target\publish-$version.json"
.\scripts\sign-release.ps1 -Version $version -ProofFile $proof
Get-Content -Raw -LiteralPath $proof
```

The script downloads the immutable Validation artifact, checks archive size
and digest, installer hash and public key, then rechecks `main` and the run
attempt before signing. The public proof binds the signed manifest to the
repository, commit, run, attempt, artifact ID, archive digest and setup hash.

> [!IMPORTANT]
> Running [Publish release](../.github/workflows/publish-release.yml) authorizes
> publication once `prod` permits it. Select `main`, enter the version and
> paste the full one-line JSON into **proof**. If `main` advances or Validation
> runs again, use the latest successful run on current `main` and sign again.

The workflow independently verifies the artifact and proof. It downloads the
draft again and checks names, hashes, notes, draft identity, validation attempt,
current `main` and reserved tag target. Only stable releases advance Latest.
The portable ZIP stays in `dist`.

| Public asset | Purpose |
| --- | --- |
| `clipp-rs-<version>-windows-x64-setup.exe` | Windows installer |
| `latest.json` | Schema 2 update metadata. Its `windows-x86_64-nsis` entry contains the tagged setup URL and the complete setup signature in base64. |
| `SHA256SUMS` | SHA-256 of the installer and latest.json |

A failed publication can leave a draft and, after tag reservation, an unpublished draft with a tag. Inspect its ID, tag target, asset digests and failed workflow step before deciding how to recover. Each fresh publication requires an unused tag and release name. A newer commit or superseded validation requires a new successful validation on current `main`.

## Signing and GitHub configuration

The public trust anchor is the single base64 Minisign public key line in [assets/update-key.pub](../assets/update-key.pub). A nonblank `CLIPP_UPDATE_PUBLIC_KEY` overrides that line when building the engine and verifying releases. Use the same key for the validation and publishing jobs. Staging compares the public key returned by `clipp-engine.exe --update-public-key` with the build-time record. Existing installations verify signatures with the key embedded in their engine.

| Setting | Where to configure it | Use |
| --- | --- | --- |
| `PUBLISHER_TOKEN` | Repository Actions secret | Push the version branch and open a draft PR. Grant contents and pull requests write access for this repository. A dedicated token lets the PR trigger normal validation. |
| `RELEASE_TOKEN` | Protected `prod` environment secret | Owner-scoped token for this repository with contents write and Actions read. Creates the draft and tag, checks the artifact run and publishes the verified release. |
| `CLIPP_UPDATE_PUBLIC_KEY` | Optional repository Actions variable | Build-time trust override. Leave unset for the Windows signing identity, or set it to the same checked-in project public key. |

Restrict `prod` to authorized releases from `main` and limit who can publish releases or modify `v*` tags. Checkout and artifact actions use pinned revisions. The production signing key stays on the Windows account. Validation uses a disposable key for its signing tests, and publication uses the public key and proof.

### Local Windows signing

The local identity uses `%LOCALAPPDATA%\clipp-rs-signing`, outside the checkout and recorder library. Its Minisign secret key is password-encrypted. Windows CurrentUser DPAPI protects that password. Signing needs access to the provisioned Windows profile and its DPAPI keys. The desktop app and CI do not read this local store.

The first `get-minisign.ps1` call downloads and verifies the pinned Minisign 0.12 archive. With the archive cached, check the identity without creating a release:

```powershell
$tool = & .\scripts\get-minisign.ps1 -Offline
.\scripts\local-signing-key.ps1 -Action Verify -Minisign $tool
```

<details>
<summary>Sign and verify a local build</summary>

Start with a clean checkout and fresh directories. Signing checks the commit,
resource version, compiled key, build record and setup hash against staging.

```powershell
.\scripts\package-windows.ps1 -Offline
.\scripts\test-deployment.ps1 -ArtifactDirectory dist
$commit = git rev-parse HEAD
$version = node scripts/release.mjs version
node scripts/release.mjs stage target/local-validated $commit
.\scripts\sign-release.ps1 -Local -Offline -ArtifactDirectory target/local-validated -OutputDirectory target/local-release -Version $version -Commit $commit
$expected = (Get-Content target/local-validated/build.json -Raw | ConvertFrom-Json).sha256
.\scripts\verify-release.ps1 -Offline -Directory target/local-release -Version $version -ExpectedSetupHash $expected
```

The standalone local signing command produces the three files in `target/local-release`. To authorize publication of a hosted build, use the `-ProofFile` command above.

</details>

## Test the release tools

```powershell
.\scripts\get-minisign.ps1
node --test scripts/tests/release.test.mjs
```

The tests use temporary Cargo and Minisign fixtures. They run the local signing command against a simulated GitHub artifact download and feed its proof into the hosted verifier. Cases cover version preparation, Windows version ordering, dirty checkouts, wrong archive digests, changed commits, superseded artifacts, altered installers and manifests, unexpected assets and wrong keys. Once the pinned archive is cached, the tests run offline.
