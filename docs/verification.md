# Windows verification

## Recording quality

### Low-resolution recording

On Windows, the dashboard saved both 640 × 360 and 854 × 480 at 24 FPS and
3 Mbps. The settings file and recorder status matched after the save and
after a recorder restart. Both configurations reached the software capture
worker. The recorder captured a QA-owned color window through Windows
Graphics Capture. FFprobe confirmed H.264 at the chosen dimensions and
24 FPS in each replay and session MP4. The bitrate is the configured encoder
target. The static window was used to check format and attribution.
[Capture settings](../evidence/capture-workflows/capture-360p.png) · [Measured results](../evidence/capture-workflows/report.json)

### Cursor, audio mix and recording sounds

On an inactive Windows desktop, the release dashboard saved system audio at
36%, mic at 75%, mono mic on, cursor off and sound on. A recorder restart
restored all five choices. An older dashboard saved settings and played video
against the new engine. The compatibility fixture also exercised the reverse
pairing and verified that an older Configure request preserves the new choices.
The recorder rejected a 101% level. The expanded replay picker saved both
180 and 300 seconds through the same form.
[Capture preferences](images/capture-preferences.png) · [Compatibility fixture](../scripts/verify-compatibility.py)

A silent fixture supplied a 480 Hz system tone on the left and a 1,200 Hz
microphone tone on the right. It substituted generated frames for WGC and
timestamped PCM packets for device input. The recorder mixed the sources
and wrote AAC in both replay and session MP4s. Measurements below are peak
amplitudes from one decoded second. Both exports gave the same results.

| Settings | System tone, L / R | Microphone tone, L / R |
| --- | --- | --- |
| Both sources at 100%, stereo mic | 0.3198 / 0.0000 | 0.0000 / 0.4798 |
| System 50%, mic 25%, mono mic | 0.1600 / 0.0000 | 0.0599 / 0.0599 |

With the Windows sound call replaced by a counter, one session start and two
completed exports produced three cues. The disabled setting produced zero.
Changing only the sound setting preserved the worker PID during recording.
The fixture observed both cursor values in the requested capture graph.
The production WGC source returned 0x80070057 when creating its frame pool
on this inactive desktop, so visible cursor pixels and live WASAPI input
were outside this check. The unmodified release independently recovered a
one-second synthetic segment to a playable H.264 MP4. Release tests used
source `d055665`; the duration check also included the two picker changes
from `59cbeea`.

### Frame timing

A 120 Hz numbered window and a continuous test tone ran through Windows
Graphics Capture, WASAPI loopback, the capture worker and the MP4 exporter.
Each run saved a five-second replay during a one-minute session. The signal
used the monitor's HDMI audio endpoint on a Windows 11 PC with an RTX 3070
and a 239 Hz display. The source window measured 320 × 180 pixels.

| 1080p60 NVENC | Repeated video frames, session | Repeated video frames, replay | Audio minus video, session | Missing 10 ms tone intervals |
| --- | ---: | ---: | ---: | ---: |
| Previous release | 9.99% | 8.00% | −38 to +5 ms | 0 |
| Corrected release | 0.83% | 0.39% | −15 to +2 ms | 0 |

The test decodes the captured counter to identify repeated images, checks each
video packet timestamp and measures the continuous tone in 10 ms intervals.
The sync measurement includes the fixture's audio output latency. The same
check passed for software H.264 at 640 × 360 and 30 fps, and for NVENC with
audio disabled. The corrected NVENC worker used a median 64.1 MiB of private
working set across eleven samples. [Measurements and build hashes](../evidence/recording-quality.json)

To reproduce, select a spare playback endpoint by a unique part of its name.
The test plays a quiet tone on that endpoint and records its loopback. Omitting
the endpoint runs video only. Use a new output directory for each run.

```powershell
python scripts/verify-recording-quality.py --bin dist/clipp-rs --encoder nvenc --endpoint "25G3ZM" --seconds 60 --out target/recording-quality-nvenc
python scripts/verify-recording-quality.py --bin dist/clipp-rs --encoder software --endpoint "25G3ZM" --out target/recording-quality-software
```

### Recording colors

On Windows 11 with HDR off, the previous NVIDIA recording decoded in Windows
Media Foundation with pure green at RGB (0, 216, 0). The corrected 1080p60
recording decoded at (0, 255, 1). Black, dark gray (16), mid-gray (128),
light gray (235) and white matched their source values. On the software encoder,
the largest opaque swatch error across FFmpeg-decoded frames fell from 40 to
2 levels per channel on the 8-bit scale.

The layered-window fixture tests 16 colors at full and quarter opacity, a moving
transparent edge and black aspect-ratio padding. During a one-minute NVIDIA
session the worst channel error was 3, and 0.17% of steady-state frames repeated.
The five-second replay had a maximum channel error of 2. Both exports preserved
the edge and padding samples exactly. Color tests used a synthetic window and
no audio. On the same PC, capture on NVIDIA and encoding on the integrated
Radeon produced a 304-frame replay and 783-frame session at 1080p60. The worst
channel error was 2 in both files. The session repeated 1.63% of frames.
Intel Quick Sync and HDR remain unverified.

```powershell
python scripts/verify-recording-quality.py --bin dist/clipp-rs --encoder nvenc --layered --seconds 60 --out target/colors-nvenc
python scripts/verify-recording-quality.py --bin dist/clipp-rs --encoder amf --layered --out target/colors-amf
python scripts/verify-recording-quality.py --bin dist/clipp-rs --encoder software --layered --out target/colors-software
```

## Installer and updates

Version 0.1.0 passed all 34 workspace tests, formatting and Clippy on Windows 11
x64. All 17 files in the portable ZIP matched the unpacked build. The recorder
reported the public key in `assets/update-key.pub`. [Installer and binary hashes](../evidence/installer/build.json)

The production wizard opened on an inactive Windows desktop. We checked the
default folder, both optional components and cancellation. The transaction
suite uses the same source and payload under separate MSI identities, with its
own registry, library and shortcut folders. [Welcome](../evidence/installer/welcome.png) · [Components](../evidence/installer/components.png) · [Destination](../evidence/installer/directory.png)

All 17 setup checks passed. Browse selected the app subfolder under the user's
Programs folder. On a Desktop with Users Modify access, Setup preserved a
customized shortcut through an update and move. The test upgraded 0.1.0 to
0.1.1, rejected a downgrade and kept the same recorder PID after dashboard close. Default
uninstall kept a playable MP4 and settings. With deletion selected, a locked
MP4 survived until the file was released and cleanup was retried. [Setup results](../evidence/installer/report.json)

A separate Windows Installer test forced a file-copy failure during upgrade.
The old executable still ran, and Windows could remove it with the original
cached MSI. A successful RC-to-stable upgrade replaced changed files and
removed obsolete ones. Moving the app to a Unicode path preserved its shortcuts.
The test kept an unrelated file through uninstall. [Rollback fixture](../scripts/qa/verify-desktop-msi.ps1)

Five update-settings checks exercised the packaged dashboard with a local
recorder fixture, including download progress, cancellation, retry and the
confirmation during recording. All 11 portable dashboard checks also passed.
[Update controls](../evidence/installer/updates/report.json) · [Portable dashboard](../evidence/installer/shell.json)

The new dashboard played clips from the preceding engine, and the preceding
dashboard played clips from the new engine.
Three clips retained their IDs, thumbnails, bookmarks and Trash state. With
capture off, ten samples one second apart gave a median private working set of
**14.1 MiB** with the dashboard open and **2.0 MiB** after it closed.
[Library and process measurements](../evidence/installer/compatibility.json)

```powershell
python scripts/verify-installer.py --out target/installer-ci
python scripts/verify-update-settings.py --out target/update-settings
node --test scripts/tests/release.test.mjs
```

The release tests sign a Windows executable fixture and manifest with a
disposable key. Engine tests cover the recording space reserve, unfinished
exports and a helper that exits during recording finalization. The handoff test
waits on real Windows process handles. A public GitHub update from a running
recording, a Windows reboot and power loss during setup remain untested.
[Updater tests](../apps/engine/src/updates/tests.rs) · [Release guide](releases.md)

A separate clean checkout built, tested and staged its installer. The staged
SHA-256 matched the tested setup and its build record. The first silent-install
run failed at fresh install without recording an exit code. The complete repeat
passed. The harness now includes that code in fresh-install failures.
[Local release rehearsal](../evidence/installer/staging.json)

## Earlier portable build

The refactored build passed all 16 Rust tests, formatting and Clippy with warnings
denied. Every file in the ZIP matched the unpacked package manifest. The build
and integration reports identify both executables by SHA-256. [Package hashes](../evidence/refactor/build.json)

The compatibility test imported three clips with the preceding engine, moved one
to Trash and saved nondefault recording settings. The new engine reopened the
same test library. Clip IDs, titles, dates, thumbnails, video hashes and Trash
state matched. Restoring and exporting the trashed video produced an identical
MP4. The new dashboard played a clip from the old engine, and the old dashboard
played one from the new engine. [Compatibility and memory samples](../evidence/refactor/compatibility.json)

With capture off and three clips in the library, the engine and dashboard used a
combined median **14.1 MiB** of private working set. Closing the dashboard left
the same idle engine at **1.9 MiB**. Each state was sampled ten times at one-second
intervals on an inactive Windows desktop. These numbers describe the library at
rest. Active capture uses a separate encoder worker, measured below.

## Dashboard checks

The Library suite exercised 20 workflows on an inactive Windows desktop,
including rounded card corners, quick microphone selection, screenshot
browsing and restore, and the separate Updates and About pages. The hover
test decoded two different moving clips, switched between their cards, then
confirmed that leaving the card stopped the decoder. Forcing the dashboard
to exit also closed its decoder while the recorder kept the same PID.
[Library suite](../scripts/verify-shell-private.py) · [Hover test](../scripts/verify-hover.py)

At 100% and 125% display scaling, opening the recorder menu over playing
video kept the menu visible and the playback clock advancing. Resizing and
dismissing the menu preserved the native video window. The paused image
returned on dismissal, and four menu cycles left the GDI object count at 49
at both scales. [Recorder menu](images/quick-recorder.png)

The clip player passed the private Windows desktop suite with three local MP4s.
Clicking the picture paused and resumed playback. Two rapid Right presses
advanced two five-second steps, clamped to the clip end. Shrinking a paused
window from 1186 × 799 to 910 × 640 kept all controls below the video and the
exposed toolbar repainted. After the fixture file went missing, Retry reported a
decoder error for an invalid replacement and played the clip once the original
file was restored. [Player test report](../evidence/dashboard/player.json)

A session fixture jumped to its selected bookmark at 6 seconds. Portrait (9:16)
and widescreen (16:9) clips retained their proportions at both window sizes. On
one 1920 × 1080 monitor, fullscreen kept the same native video surface and the
playback clock advanced. Esc from the focused mute button restored the normal
window. The fullscreen button restored the maximized window. Closing the
dashboard from fullscreen left the recorder running with the same PID.
[Fullscreen measurements](../evidence/dashboard/fullscreen.json) · [Session bookmarks](images/playback-bookmarks.png)

The Crosshair RS–style dashboard passed 11 checks on a private Windows desktop.
The suite exercised the title bar at the 910-pixel minimum width, the library
filter and search, shortcut editing, playback and clean exit. All 39 release
workspace tests passed. A separate recorder check dispatched the shared
shortcut against synthetic video. During a session it saved a playable replay
and added one bookmark, including with standalone replay buffering off. The
check used an alternate registered chord on this machine.
[Dashboard results](../evidence/dashboard/redesign.json) · [Library](images/library.png) · [Capture settings](images/settings.png) · [Keybinds](images/shortcuts.png)

The refactored dashboard passed all 11 private-desktop checks. The library at two
widths, capture settings and shortcut settings produced four PNGs byte-identical
to the previous build. The suite also checked search focus, held-key behavior,
playback and clean shutdown. [Results and image hashes](../evidence/refactor/shell.json)

Use three different local MP4s, including one at least five seconds long. The
shell test creates its own Windows desktop and leaves it inactive. The compatibility
test needs both portable builds, with the media tools beside each engine.

```powershell
$clips = 'C:\fixtures\one.mp4', 'C:\fixtures\two.mp4', 'C:\fixtures\three.mp4'
py -3 scripts/verify-shell-private.py --bin dist/clipp-rs --fixtures @clips --out target/shell-results
py -3 scripts/verify-compatibility.py --before C:\builds\previous\clipp-rs --after dist/clipp-rs --fixtures @clips --report target/compatibility.json
```

The previous 48 px dashboard passed native caption hit tests, playback after Back
and Forward, sidebar collapse, type filters, title search, keyboard repeat and
close/reopen. Restart recovery produced a three-second replay and a four-second
session with a bookmark at 1.25 seconds. [Shell](../evidence/dashboard/shell.json) · [Lifecycle and recovery](../evidence/dashboard/smoke.json) · [Tested build](../evidence/dashboard/build.json)

Physical dragging was last tested on the earlier 32 px caption. The window moved
86 × 60 pixels. Caption double-click, minimize, maximize, restore, playback
resize and hotkey recording passed. Use an available interactive desktop to
repeat the physical input checks. [Earlier physical test](../evidence/dashboard/frame.json)

```powershell
py -3 scripts/verify-shell.py --bin dist/clipp-rs --fixtures C:\fixtures\videos --out target/shell-results
```

## Offline game recognition

The private dashboard opened the native executable picker, suggested `Example
Game` from the chosen fixture filename, and saved the custom registration.
During live capture of a separate QA-owned window, the engine matched a custom
registration that used different path casing and a parent component. Both saved
replays and sessions carried `Arcade QA` in the Library and in MP4 metadata,
with a PNG game icon in the Library.

In a separate private-desktop test, the Library recovered two tagged fixture
exports and one untagged legacy export. Choosing `Arcade QA` narrowed three
items to one. Choosing **All games** restored all three. The automated engine
tests also exercise legacy custom registrations and Steam launch metadata.
[Custom game picker](../evidence/capture-workflows/add-custom-game.png) · [Library filter](../evidence/capture-workflows/library-game-filter.png) · [Measured results](../evidence/capture-workflows/report.json)

## Screenshot capture

The Windows screenshot test opens a non-activating 641 × 359 fixture window
and verifies pixels in the original PNG, game attribution, export, and
Trash/restore across an engine restart. It uses a fresh library and checks the
hash of an existing fixture video before and after the screenshot workflow.
Run it on a composed Windows desktop with a local synthetic video.

```powershell
py -3 scripts/verify-screenshots.py --bin dist/clipp-rs --video C:\fixtures\test-bars.mp4 --out target/screenshot-window-qa.png
```

The window selection test uses two owned windows on an inactive desktop and
a separate library. It checks stale source-list choices, raw HWND callers,
rollback after a settings write fails, and explicit reselection.

```powershell
py -3 scripts/verify-window-selection.py --bin dist/clipp-rs
```

## Recording benchmark build

The following measurements and fault tests exercised the earlier recording release on 2 December 2026. Its manifest also identifies the media adapter, portable ZIP and hardware. [Benchmark release and hardware](../evidence/release/build.json)

### What ran

| Workflow | Observed result |
| --- | --- |
| Dashboard-independent capture | Five simultaneous engine starts produced one owner. After the dashboard exited, a registered global hotkey produced a 4.44 s H.264/AAC clip with a thumbnail in 1.09 s. The reopened dashboard played that clip and its Media Foundation playback clock advanced. [Smoke test](../evidence/release/smoke.json) |
| Dashboard lifetime | Engine PID 22300 continued recording across four close/reopen cycles and a forced dashboard crash. In each case the dashboard process and all its descendants exited. A second dashboard launch exited. Tray Quit closed the open dashboard and finalized the bookmarked session. The session decoded after relaunch. [Process and media observations](../evidence/release/smoke.json) |
| Capture sources | The primary display and a selected window both produced decodable 1920 × 1080 H.264. Closing the selected window stopped capture and reported the lost source. Selecting a replacement resumed it. A frozen window held its frame for the full recording duration and produced a 3.27 s replay plus a 9.45 s session. [Display](../evidence/release/display.json) · [Window and reselection](../evidence/release/smoke.json) · [Frozen source](../evidence/release/still.json) |
| Audio and sync | Selecting an explicit microphone and default render endpoint produced stereo AAC alongside H.264. A nonexistent endpoint was rejected and the prior settings resumed. Two flash/tone runs paired six markers each, ranging from −11 to +5 ms and from −25 to +9 ms. Each ended with one unpaired trailing flash. An earlier run on these executables measured −11 to +102 ms and missed an interior tone, failing the 100 ms acceptance threshold. The test measures the WPF player, output endpoint and recorder together. Its 10 ms bins cannot isolate the cause. [Endpoint test](../evidence/release/microphone.json) · [First measurement](../evidence/release/sync-first.json) · [Second](../evidence/release/sync.json) · [Third](../evidence/release/sync-repeat.json) |
| Software encoding and worker loss | libx264 produced a decodable 640 × 360 H.264 replay at 30 fps. Forced termination of the capture worker during a session preserved a playable 3 s recording. Controller PID 13468 survived and resumed capture. [Software encoder test](../evidence/release/software.json) |
| Library | The engine indexed clips and sessions, generated thumbnails and preserved bookmarks. An exported MP4 matched the library file byte-for-byte. Import, duplicate detection, Trash, restore and permanent deletion passed. The external source survived deletion. [Library checks](../evidence/release/smoke.json) |
| Crash and storage failure | Killing the engine terminated its encoder and startup recovered a decodable 4 s session. Forcing a segment write to fail preserved the previous 5 s as a playable session. Capture restarted successfully afterward. A unit test injected insufficient available bytes and checked that a pending save retained its hard-linked segments and recovered on retry. [Crash](../evidence/release/smoke.json) · [Write failure](../evidence/release/storage.json) · [Space check](../apps/engine/src/capture/spool.rs) |
| Offline operation | An endpoint snapshot of the running controller, encoder and open dashboard found zero IPv4/IPv6 TCP or UDP endpoints. The recorded integration tests exercised the local named pipe and local media files. [Endpoint snapshot](../evidence/release/smoke.json) |

Twelve Rust unit tests passed across the workspace. The release also passed formatting and Clippy with warnings denied.

## Performance

The benchmark ran on Windows 11 Home build 26300, a Ryzen 7 7800X3D (8 cores, 16 logical processors) and a GeForce RTX 3070 with NVIDIA driver 610.88. Windows reported 15.14 GiB of physical memory and a 1920 × 1080 display at 239 Hz. The power scheme was Ultimate Performance. The host also enumerated an AMD integrated adapter. [Hardware inventory](../evidence/release/build.json)

The dashboard remained closed for the entire run. The test captured a synthetic window at 1080p60 using Windows Graphics Capture, D3D11 and H.264 NVENC at a configured 12,000 kbit/s, with WASAPI render loopback and AAC. Replay retained 30 s. The benchmark froze the window for static capture, resumed animation for replay and recorded a five-minute session before saving a replay by hotkey during that session. Both saved files were probed and decoded through the end. [Harness](../scripts/verify.py) · [Raw samples](../evidence/release/bench.json)

The controller and encoder worker each run the engine executable. The tables report them separately and include any sampled media utilities. Private working set counts resident private pages. Commit includes private committed pages regardless of residency. CPU is the mean percentage of total host capacity. Windows GPU engine counters are grouped per PID. A dash means no counter was observed. Sampling was approximately once per second, increasing to about 12 times per second during save. Brief processes can finish between samples. [Windows counter implementation](../scripts/winmetrics.py)

Controller PID 30800 stayed alive throughout. The 30 s replay appeared in the catalog **1.644 s** after the physical hotkey was synthesized. Its decoded duration was 30.12 s. The full session decoded to 304.45 s. The session window's 297 samples put controller commit between 2.74 and 2.87 MiB and worker commit between 219.58 and 220.00 MiB.

| Stage | Process | Samples | Private WS, MiB median [min–max] | Commit, MiB median [min–max] | Mean CPU % | Mean GPU 3D / video encode % |
| --- | --- | ---: | --- | --- | ---: | --- |
| dashboard closed, idle engine | Controller | 10 | 1.59 [1.59–1.61] | 2.17 [2.17–2.20] | 0.010 | — / — |
| idle capture of static window | Controller | 10 | 2.04 [2.04–2.04] | 2.79 [2.79–2.79] | 0.010 | — / — |
| idle capture of static window | Capture worker | 10 | 60.36 [60.36–60.36] | 191.18 [191.18–191.18] | 0.068 | 39.04 / 11.06 |
| 1080p60 replay | Controller | 99 | 2.06 [2.04–2.09] | 2.79 [2.79–2.88] | 0.022 | — / — |
| 1080p60 replay | Capture worker | 99 | 63.61 [60.82–63.66] | 219.69 [208.58–219.80] | 0.174 | 36.52 / 11.09 |
| 1080p60 session and replay | Controller | 297 | 1.64 [1.53–2.06] | 2.74 [2.74–2.87] | 0.020 | — / — |
| 1080p60 session and replay | Capture worker | 297 | 46.94 [46.75–63.65] | 219.87 [219.58–220.00] | 0.197 | 33.95 / 11.10 |
| save 30s during session | Controller | 33 | 1.72 [1.70–1.77] | 3.00 [2.98–3.12] | 0.031 | — / — |
| save 30s during session | Capture worker | 33 | 46.91 [46.91–46.91] | 219.93 [219.93–219.93] | 0.196 | 39.56 / 11.11 |
| save 30s during session | Media utilities | 4 | 2.43 [0.24–7.47] | 17.63 [0.45–27.74] | 2.099 | — / — |

| Stage | Output frames | Superseded arrivals | Repeated surfaces |
| --- | ---: | ---: | ---: |
| dashboard closed, idle engine | 0 | 0 | 0 |
| idle capture of static window | 726 | 0 | 725 |
| 1080p60 replay | 6015 | 65 | 1095 |
| 1080p60 session and replay | 18036 | 344 | 3324 |
| save 30s during session | 187 | 7 | 40 |

The static row includes capture warm-up. Superseded arrivals count source surfaces replaced before the next encoder sample. Repeats occur when the source has supplied no newer surface by an output tick. The full session emitted 18,036 frames during the measured stage. The generated animation and WGC delivery both affect those counts. The 34% mean 3D-engine reading and 11% mean encode-engine reading show measurable GPU cost even with little CPU work.

### Game throughput

Freedoom Phase 2's DEMO2 ran in Chocolate Doom 3.1.1 at a 1280 × 960 window size, with sound disabled and the dashboard closed. The same 5,444 game ticks ran once for warm-up and three times per condition. With the engine idle the median was **2,093.8 fps**. With 1080p60 display replay enabled it was **2,071.1 fps**. That 1.09% difference is one tick on the game's 35 Hz benchmark clock over a roughly 2.6 s run. The two sets of results overlapped. This is a classic game with a software-rendered scene and SDL presentation. It gives little information about GPU-limited modern games. [Per-run results and exact fixture hashes](../evidence/release/game.json) · [Game benchmark harness](../scripts/game-benchmark.py)

## Reproduce

From the checkout root on an interactive Windows 11 desktop, keep the test window available and the Windows audio endpoint enabled. The harness registers its own test hotkeys, creates an isolated library, and removes that library at exit. Pass `--keep` to retain the fixture media. The display test briefly records the primary display.

```powershell
.\scripts\build-release.ps1
py -3 scripts/verify-package.py dist/clipp-rs dist/clipp-rs-windows-x64.zip
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
$build = 'dist/clipp-rs'
$reports = 'target/reproduction'
foreach ($test in 'smoke','still','display','microphone','sync','storage','software') {
    py -3 scripts/verify.py $test --bin $build --audio --report "$reports/$test.json"
    if ($LASTEXITCODE -ne 0) { throw "$test failed" }
}
py -3 scripts/verify.py bench --bin $build --audio --seconds 300 --report "$reports/bench.json"
py -3 scripts/benchmark-report.py "$reports/bench.json"
```

For the game test, extract the 3.1.1 Windows x64 Chocolate Doom ZIP and the Freedoom 0.13.0 ZIP into a scratch directory. Give the harness the game executable and `freedoom2.wad`. It opens the local timedemo and records the primary display during replay runs. [Chocolate Doom download](https://www.chocolate-doom.org/wiki/index.php/Downloads) · [Freedoom release](https://github.com/freedoom/freedoom/releases/tag/v0.13.0)

```powershell
py -3 scripts/game-benchmark.py --game C:\fixtures\chocolate-doom.exe --wad C:\fixtures\freedoom2.wad --bin dist/clipp-rs --report target/reproduction/game.json
```

For a cached build, use `.\scripts\build-release.ps1 -Offline`. The reference investigation has its own read-only [REA reproduction instructions](reference/library-and-sessions.md).

## Coverage limits

The sustained resource workload used a generated window. The separate game measurement covers one classic title. Modern GPU-limited titles, exclusive fullscreen, HDR and Intel Quick Sync remain unmeasured. Multi-adapter and AMD testing covered the SDR color fixture above. The capture-source and write-failure tests did not physically unplug a device, suspend Windows or fill the host volume. Microphone selection and encoding were exercised without a calibrated microphone-level or acoustic latency measurement. The sustained memory observations cover the recorded interval.

The reference investigation found per-game settings, selectable storage locations, and separate audio tracks. This release has global settings, a per-user local library, and one mixed stereo track. [Reference comparisons and remaining unknowns](reference/workflows.md)
