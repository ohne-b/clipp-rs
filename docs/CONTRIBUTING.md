# Contributing

Keep recording work in the engine and interface work in the dashboard. For a
change that crosses both, start with the [architecture](architecture.md).

## Development

Use Windows 11 x64, Rust 1.97.1 for MSVC, Visual Studio C++ Build Tools, and the
Windows SDK. Run commands from the repository root.

For dashboard development, run `python scripts/dev-dashboard.py`. It builds the
native debug app and watches the dashboard, shared protocol and assets. After a
successful edit it closes and reopens the dashboard on the same recorder. A
compile error leaves the last working window open. Close the window to stop
watching. Its library lives in `%LOCALAPPDATA%\clipp-rs-tests\dev-dashboard`.
Use tray Quit to stop the development recorder before rebuilding it.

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
py -3 scripts/verify-package.py dist/clipp-rs dist/clipp-rs-windows-x64.zip
py -3 scripts/verify-installer.py --out target/installer-ci
```

The verification scripts need Python 3.11 or later. Use the private desktop test
for dashboard changes. It imports three local videos into a separate library.
Live capture and physical hotkey tests need an available interactive desktop.
Install Python's Tcl/Tk component for the animated capture window.
[Commands, fixtures and measured results](verification.md)

## Changes and review

Keep related changes in one pull request, with a Conventional Commit for each
change that can be reviewed on its own. Include the Windows checks you ran.
For a UI change, show the full window. For a capture change, include a playable
sample or the measurements that reproduce the issue.

Use a separate read-only reviewer for changes to recording, storage and process
lifetime. Preserve existing settings, libraries and unfinished saves. Keep
personal recordings, machine paths and credentials out of review attachments.
The original Medal distribution is a read-only reference. [Reference notes](reference/README.md)

For version bumps, signing and publication, see the [release guide](releases.md).
