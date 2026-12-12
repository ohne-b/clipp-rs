# Releasing clipp-rs for Windows

The download for Windows 11 x64 is one versioned setup EXE containing the dashboard, engine and media tools. The portable ZIP stays in `dist`. A GitHub release also carries four files for update verification.

## Before the first release

Configure the [repository and environment secrets](#signing-and-github-configuration) and verify the local signing identity before preparing a version. The first stable release can use **0.1.0**. Leave the changelog under **Unreleased** until preparation. The workflow previews the generated release notes in its run summary.

## Prepare a version

1. Write concise, user-visible bullets under **Unreleased** in the [changelog](../CHANGELOG.md). Use a conventional prefix such as `feat:` or `fix:` and end each PR-backed item with its linked number in parentheses. Changes made during the initial repository bootstrap have no PR number. Leave the comparison and issue-report links to the release generator.
2. Before preparing a stable release, collect the user-visible changes since the previous stable release under **Unreleased**, including changes already announced in an alpha, beta or RC. Preserve the relevant PR links and remove duplicate bullets. From canonical `main`, run **Actions → Prepare release → Run workflow** and enter a bare version. The workflow moves those bullets under a dated, linked version heading, synchronizes Cargo, its lockfile and the Windows version resources, and opens a draft pull request.
3. Review the draft and mark it ready to start PR checks. For full installer checks before merging, dispatch **Validation** on the release branch. An authorized merge uses the conventional title `chore(release): prepare VERSION (#NUMBER)`. **Validation** must pass on the resulting `main` commit before publication. It builds with `scripts/package-windows.ps1`, tests the workspace, verifies the portable payload, runs the setup's silent verification and isolated installation transactions, and uploads the tested installer with its build record. Use the manual Validation dispatch if automatic validation skipped a documentation-only revision.

Valid versions are `MAJOR.MINOR.PATCH` with an optional `-alpha.N`, `-beta.N` or `-rc.N`. Each of the three components fits in 16 bits and `N` ranges from 0 to 19999. The fourth Windows version component is `N` for alpha, `20000 + N` for beta, `40000 + N` for RC and `65535` for stable. The initial release can use the existing workspace version when the changelog has no published entries. Subsequent versions must increase. Stable notes compare with the previous stable release. Prerelease notes compare with the previous release of either kind.

## Publish the tested installer

After Validation succeeds, open a clean checkout of that exact `main` commit on the Windows account that holds the clipp-rs signing identity. Authenticate the GitHub CLI with read access to repository contents and Actions artifacts. In PowerShell, create a public signing proof:

```powershell
$version = node scripts/release.mjs version
$proof = ".\target\publish-$version.json"
.\scripts\sign-release.ps1 -Version $version -ProofFile $proof
Get-Content -Raw -LiteralPath $proof
```

The command downloads the selected Validation archive by its immutable artifact ID. It checks GitHub's archive digest and size, verifies the installer against its tested hash and the checkout's public key, then rechecks canonical `main` and the validation attempt before unlocking the local signing identity. Use a fresh output filename each time.

Open **Actions → Publish release → Run workflow**, choose **main**, enter the version and paste the complete one-line JSON into **proof**. This dispatch authorizes publication once the `prod` environment permits the job. The proof contains public signatures and the signed manifest. A separate Minisign signature binds the manifest to the repository, commit, run, attempt, immutable artifact ID, archive digest and tested setup SHA-256.

The job downloads its own copy of the validated artifact and verifies the proof, manifest and installer before creating a draft. It downloads the draft again and checks the exact asset names and digests, notes, draft identity, latest validation attempt, current `main` and the reserved tag's commit before publication. A stable release becomes GitHub **Latest**. A prerelease gets the prerelease flag and leaves the stable download selected. If `main` advances or Validation is rerun, generate a fresh proof.

| Public asset | Purpose |
| --- | --- |
| `clipp-rs-<version>-windows-x64-setup.exe` | Windows installer |
| `<setup>.minisig` | Detached Minisign signature of the installer, with trusted comment `desktop:<version>` |
| `latest.json` | Schema 2 update metadata. Its `windows-x86_64-nsis` entry contains the tagged setup URL and the complete setup signature in base64. |
| `latest.json.minisig` | Detached signature of the exact manifest bytes, with trusted comment `manifest:<version>` |
| `SHA256SUMS` | SHA-256 of each of the four files above |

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

To sign a locally built release from a **clean Git checkout**, use new staging and output directories. Run the normal Windows validation against the build first. The signing command checks the current Git commit, resource version, compiled key, build-time record and local setup hash against the staged artifact before it uses the encrypted key.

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

The standalone local signing command produces the five files in `target/local-release`. To authorize publication of a hosted build, use the `-ProofFile` command above.

## Test the release tools

```powershell
.\scripts\get-minisign.ps1
node --test scripts/tests/release.test.mjs
```

The tests use temporary Cargo and Minisign fixtures. They run the local signing command against a simulated GitHub artifact download and feed its proof into the hosted verifier. Cases cover version preparation, Windows version ordering, dirty checkouts, wrong archive digests, changed commits, superseded artifacts, altered installers and manifests, unexpected assets and wrong keys. Once the pinned archive is cached, the tests run offline.
