# Contributing

## Pull requests and merges

1. Start a branch from `main` in your fork or checkout. A descriptive name is enough.
2. Keep the change focused. [Check the parts you changed](#validation).
3. Open a PR against [`main`](https://github.com/ohne-b/clipp-rs) with a short
   title. Explain what changed, why and how you checked it. If you couldn't
   test something, say so.

Plain English titles and commits are fine. Conventional Commits are welcome.
A screenshot or a short sample can help explain a visual or recording issue.
Use synthetic media and remove private paths and window titles before sharing.

Drafts are optional. Mark your PR ready when you want feedback and checks.
Update your branch if you hit a conflict or a change on `main` affects your work.
Maintainers handle review and merging.

See [Architecture](architecture.md) for the split between the recorder and dashboard.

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

For documentation, check the text and links. For code, run relevant tests.
Keep personal recordings, settings and unfinished saves out of tests.
Use synthetic media and disposable scopes. Clean up generated clips, temporary
scopes and one-off caches afterward.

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
or workspace tests. Main and manual runs also lint, package and test installation.
Dispatch Validation on the branch for full checks before merging.

## For maintainers

Check the diff and relevant CI results. Preserve published history and use
the verified public GitHub identity and noreply address for maintainer commits.
Use a merge commit with a short subject and PR number, such as
`fix(player): restore the paused frame after resize (#123)`.

A release request includes merging its preparation changes. Publication uses
the separate manual [release workflow](releases.md).
