# Contributing

Keep recording work in the engine and interface work in the dashboard. For a
change that crosses both, start with the [architecture](architecture.md).

## Development

Use Windows 11 x64, Rust 1.97.1 for MSVC, Visual Studio C++ Build Tools, and the
Windows SDK. Run commands from the repository root.

Run `py -3 scripts/dev-dashboard.py` from a checkout with the current launcher.
It builds the native debug app from committed local `main`, including merges
you have yet to push. You can switch the working checkout while it runs.
Dashboard-only changes reopen the window on the same recorder and keep any
recording active. A build failure leaves the last working window open. Close
the window to stop watching.

To start the current launcher while the original checkout is on another branch,
create a dedicated launcher worktree from the original repository root.

```powershell
git worktree add --detach target/dev-main-launcher refs/heads/main
py -3 target/dev-main-launcher/scripts/dev-dashboard.py
```

For an existing launcher worktree, use
`git -C target/dev-main-launcher switch --detach refs/heads/main` before launch.

The recorder uses `%LOCALAPPDATA%\clipp-rs-tests\dev-dashboard`. Recorder,
shared protocol, and media changes build in the background. The watcher applies
them automatically after the recorder finishes its session and pending work,
then checks that the new recorder responds before refreshing the open
dashboard. Closing the dashboard during a handoff leaves the new recorder
running with the same settings and library. Display replay refills after the
restart. Select any window capture source again.

Build and launch the packaged release with PowerShell.

```powershell
.\scripts\build-release.ps1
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
py -3 -m unittest discover -s scripts/tests -p test_dev_dashboard.py
py -3 scripts/verify-package.py dist/clipp-rs dist/clipp-rs-windows-x64.zip
py -3 scripts/verify-installer.py --out target/installer-ci
```

The verification scripts need Python 3.11 or later. Use the private desktop test
for dashboard changes. It imports three local videos into a separate library.
Live capture and physical hotkey tests need an available interactive desktop.
Install Python's Tcl/Tk component for the animated capture window.
[Commands, fixtures and measured results](verification.md)

## Changes and review

Fetch canonical `ohne-b/clipp-rs` and start a descriptive `feat/` or `fix/`
branch from its current `main`. On a fork, use `upstream/main` for the base.
Submit all changes through pull requests against `main`. Keep commits focused
and use conventional subjects for each commit and the PR, for example
`fix(player): restore the paused frame after resize`.

Before final validation and an authorized merge, fetch canonical main again.
If it advanced, merge it into the topic branch and rerun the affected checks.
Preserve other contributors' changes and published history. For maintainer
commits use the public GitHub identity and verified noreply address.

Open a draft while implementation, checks or review are pending. Fill in the
[PR template](../.github/pull_request_template.md) with the incorporated main
and tested head SHAs, commands, results, CI links, and outstanding limitations.
For a UI change, show the full window. For a capture change, include a playable
sample or the measurements that reproduce the issue.

Every PR, including documentation changes, needs a separate human or read-only
reviewer who did not author the changes. Supply the acceptance criteria,
revision and test evidence. Record findings, resolutions and any recheck of
substantive fixes. Required GitHub approvals still apply.

Merge only with authorization. Use a merge commit with the conventional PR
title and number, for example `fix(player): restore the paused frame after resize (#123)`.
Publish releases through the separate manual release workflow. Preserve
existing settings, libraries and unfinished saves. Keep
personal recordings, machine paths and credentials out of review attachments.
The original Medal distribution is a read-only reference. [Reference notes](reference/README.md)

For version bumps, signing and publication, see the [release guide](releases.md).
