# Contributing

Keep recording work in the engine and interface work in the dashboard. For a
change that crosses both, start with the [architecture](architecture.md).

## Development

Use Windows 11 x64, Rust 1.97.1 for MSVC, Visual Studio C++ Build Tools, and the
Windows SDK. Run commands from the repository root.

Build both executables and use a separate recorder scope for source builds.

```powershell
./scripts/fetch-media.ps1
cargo build --locked --workspace
$env:CLIPP_SCOPE = "source"
./target/debug/clipp-dashboard.exe
Remove-Item Env:CLIPP_SCOPE
```

This scope stores its library in %LOCALAPPDATA%/clipp-rs-tests/source. The
dashboard starts its sibling recorder. Choose **Quit** from its tray
menu when you finish.

Build and launch the packaged release with PowerShell.

```powershell
.\scripts\package-windows.ps1
.\dist\clipp-rs\clipp-dashboard.exe
```

Setup uses Node.js, NSIS 3.13 and WiX 3.14.1. The first build fetches Cargo
dependencies and caches the pinned FFmpeg, NSIS and WiX tools. Use `-Offline`
once they are cached.
The build writes a setup EXE and a portable ZIP to `dist`.
Use the release build for playback, recording and performance tests.
[Media tool versions and source](media-tools.md)

## Validation

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
./scripts/test-deployment.ps1 -ArtifactDirectory dist
```

Mark a PR ready when you want CI to run. Ready PRs check formatting and run
Rust tests for the dashboard or the workspace, depending on the changed files.
Draft pushes skip the Windows job. Validation on `main` and manual runs also
check workspace lints, build the release package and exercise the installer.
To test packaging before a merge, dispatch Validation on the PR branch.

Run the PowerShell checks from a 64-bit shell after packaging. The deployment
check verifies the portable package and setup, then exercises a unique per-user
installer identity with the cached NSIS and WiX tools.
Use synthetic media and disposable recorder scopes for interactive checks. Keep
machine-local runners and raw captures outside Git. Remove generated clips,
test scopes and one-off build caches when the run finishes.

## Pull requests and merges

Fetch canonical `ohne-b/clipp-rs` and start a descriptive `feat/` or `fix/`
branch from its current `main`. On a fork, use `upstream/main` for the base.
Submit all changes through pull requests against `main`. Keep commits focused
and use conventional subjects for each commit and the PR, for example
`fix(player): restore the paused frame after resize`.

Before final validation and an authorized merge, fetch canonical main again.
If it advanced, merge it into the topic branch and rerun the affected checks.
Preserve other contributors' changes and published history. For maintainer
commits use the public GitHub identity and verified noreply address.

Open a draft while implementation is in progress. Fill in the
[PR template](../.github/pull_request_template.md) with the incorporated main
and tested head SHAs, commands, results, CI links, and outstanding limitations.
For a UI change, show the full window. For a capture change, include a playable
sample or the measurements that reproduce the issue.

A release request includes merging the changes needed to prepare that release.
Use a merge commit with the conventional PR
title and number, for example `fix(player): restore the paused frame after resize (#123)`.
Publish releases through the separate manual release workflow. Preserve
existing settings, libraries and unfinished saves. Keep
personal recordings, machine paths and credentials out of review attachments.
The original Medal distribution is a read-only reference. [Reference notes](reference/README.md)

For version bumps, signing and publication, see the [release guide](releases.md).
