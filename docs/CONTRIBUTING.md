# Contributing

## Pull requests and merges

1. Start from the latest [`main`](https://github.com/ohne-b/clipp-rs) (`upstream/main` on a fork).
   We prefer descriptive `feat/` or `fix/` branches, such as `fix/paused-frame`.
2. Address **one problem per PR**. Keep commits focused and discuss large
   features or refactors before starting.
3. Use **Conventional Commits** for every commit and PR title. Start with a
   type such as `feat`, `fix` or `docs`. The scope is optional.
   For example, `fix(player): restore the paused frame after resize`.
4. [Check your work](#validation) and open a PR against `main`. Explain what
   changed and why, and link any related issue. Describe **what you tested
   and what you observed**. Mention anything you couldn't check.

For visible UI changes, attach **before and after screenshots** of the same
view to the PR. Use synthetic media and hide private paths and window titles.
For recording bugs, a short sample or measurements can help.

Use a draft for work in progress. Mark it ready to start applicable CI checks.
If `main` changes affect your work or cause conflicts, update your branch
and rerun the relevant checks. Maintainers handle review and merging.

See [Architecture](architecture.md) for the split between the recorder and dashboard.

## Development

Use the repository's Rust toolchain from the workspace root. Keep the two
executables together and choose a disposable recorder scope.

### Linux

For Ubuntu 24.04 x86-64, install the [runtime packages](linux.md#install) and
the build dependencies. Packaging also uses Node.js 24 and downloads the
pinned AppImage runtime.

```sh
sudo apt install build-essential pkg-config libfontconfig1-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
cargo build --locked --workspace
CLIPP_SCOPE=source target/debug/clipp-dashboard
```

This scope uses `$XDG_DATA_HOME/clipp-rs-tests/source` or
`~/.local/share/clipp-rs-tests/source`. Test scopes skip desktop shortcuts,
the tray, sign-in registration, updates and Discord. Use **Settings → General
→ Quit clipp-rs** to stop the recorder. For functional recording tests, use
the isolated desktop below.

```sh
sudo apt install xvfb xauth x11-utils x11-xserver-utils xdotool dbus-daemon pulseaudio-utils fonts-dejavu-core \
  desktop-file-utils minisign squashfs-tools
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
scripts/test-linux.sh
scripts/package-linux.sh
dpkg-deb -x dist/linux/*.deb target/deb
scripts/test-linux.sh target/deb/usr/lib/clipp-rs
APPIMAGE_EXTRACT_AND_RUN=1 scripts/test-linux.sh target/release dist/linux/*.AppImage
```

The test runner needs the `pulseaudio` executable. Use a disposable VM or CI
image with that package installed if your distribution would replace your
desktop's audio server. The runner creates a private Xvfb display, D-Bus
session, audio server, home and library. It checks dashboard activation and
exit, replay, session recording, bookmarks, separate audio tracks and
XComposite capture. No package is installed by the tests.

For recorder changes, run the capture checks without building the dashboard.
The same isolated desktop and audio server are used.

```sh
cargo build --locked -p clipp-engine
scripts/test-linux.sh --engine-only
```

For Wayland, test in a disposable graphical session with PipeWire and a
ScreenCast backend. Approve a display, save a replay and check that stopping
sharing ends capture. Test cancellation, window-only selection, restoring and
forgetting a display, shortcuts and a desktop without a tray. Verify hardware
encoders on machines with the relevant drivers.

For a headless Wayland check, use a test machine with PipeWire, WirePlumber
with the `policy` profile, GStreamer tools, `dbus-run-session`, `python3-dbus`
and `python3-gi`. The [test runner](../scripts/test-wayland.sh) starts a
private PipeWire server and a simulated ScreenCast portal. It checks rejected
grants, display restore tokens, window replay and source loss using a test
pattern. Check the real permission dialog separately on your desktop.

```sh
cargo build --locked -p clipp-engine
scripts/test-wayland.sh
```

### Windows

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

This scope stores its library in `%LOCALAPPDATA%\clipp-rs-tests\source`. The
dashboard starts its sibling recorder. Choose **Quit** from its tray
menu when you finish.

For a packaged test build, use a separate scope here too.

```powershell
.\scripts\package-windows.ps1
$env:CLIPP_SCOPE = "package-test"
.\dist\clipp-rs\clipp-dashboard.exe
Remove-Item Env:CLIPP_SCOPE
```

Setup uses Node.js, NSIS 3.13 and WiX 3.14.1. The first build fetches Cargo
dependencies and caches the pinned FFmpeg, NSIS and WiX tools. Use `-Offline`
once they are cached.
The build writes a setup EXE and a portable ZIP to `dist`.
Use the release build for playback, recording and performance tests.
[Media tool versions and source](media-tools.md)

## Validation

For documentation, check the text and links. For code, run relevant tests
and cover new behavior and bug fixes with regression tests.
Keep personal recordings, settings and unfinished saves out of tests.
Use synthetic media and disposable scopes. Clean up generated clips, temporary
scopes and one-off caches afterward. Keep local runners and raw captures out of Git.

<details>
<summary>Local checks</summary>

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
./scripts/test-deployment.ps1 -ArtifactDirectory dist
```

Run the deployment check after packaging in a 64-bit PowerShell session.
It checks the portable build and setup with a separate per-user installer identity.

</details>

[Validation](../.github/workflows/validation.yml) skips draft PRs and most
documentation changes. Changes to the changelog, license, packaged media guide
or packaging files can trigger it. Ready PRs check formatting and run dashboard
or workspace tests. The Linux job also lints and runs the private desktop test.
Changes to scripts, workflows, release resources or the
changelog also run the release tool tests. Main and manual runs also lint,
package and test installation.
Dispatch Validation on the branch for full checks before merging.

[Website](../.github/workflows/website.yml) checks the site and its browser
demo when their sources, shared dashboard UI, assets, license or Rust toolchain
change. Website-only PRs skip desktop validation. To reproduce the site checks,
use Node.js 24 and run these commands from `website`.

```powershell
cargo fmt --manifest-path demo/Cargo.toml -- --check
npm ci
npm test
npm run check
```

## For maintainers

Review the diff, checks and outstanding feedback against current `main`.
Ask for another review when a change could affect recordings, saved data or updates.
Merge through a PR using a merge commit with a conventional subject and the
PR number, such as `fix(player): restore the paused frame after resize (#123)`.
Preserve published history.

Use the verified public GitHub identity and noreply address for maintainer commits.
A release request includes merging its preparation changes. Publication uses
the separate manual [release workflow](releases.md).
