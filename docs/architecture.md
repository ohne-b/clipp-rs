# Architecture

## Workspace

| Component | Owns |
| --- | --- |
| [Engine](../apps/engine/src/main.rs) | Recording, keyboard shortcuts, the tray, settings and the clip library. The engine can run without a dashboard. |
| [Dashboard](../apps/dashboard/src/main.rs) | The Slint window, browsing, native dialogs and the Media Foundation player. |
| [Protocol](../crates/protocol/src/lib.rs) | The settings and clip types used by both binaries, versioned messages and the per-user Windows pipe. |

## Process lifetime

Opening the dashboard connects to the engine, starting the sibling executable if
needed. The engine takes a file lock before opening the library. A second dashboard
launch forwards to the existing window using a session mutex and window marker.

Closing the dashboard destroys its player and exits the process. The engine’s
Win32 message loop continues to receive hotkeys. **Quit** from the tray
stops capture, finishes pending recording exports, drains the library worker
and closes any open dashboard. With capture off and no exports pending, the
controller blocks on its event receiver. During capture it checks the spool on
incoming events or after 100 ms. [Runtime](../apps/engine/src/runtime.rs) · [Tray](../apps/engine/src/tray.rs)

## Discord Rich Presence

The [Discord worker](../apps/engine/src/discord.rs) receives the store ID and
executable basename from the current capture sample when both switches are on.
It looks up the Steam or Epic ID locally, falling back to a unique Windows
executable match. Only a matched catalog entry can supply the public game name
and artwork. The recorder keeps local paths and custom names private.

For display capture, the detector retains a handle to the last recognized
game process for Discord. It checks for exit without blocking and drops the
handle when sharing stops or the capture target changes. Clip attribution
and game presets continue to use the current capture sample.

The [catalog](../apps/engine/src/discord/catalog.rs) loads on demand while
Discord is connected. Its public endpoint is undocumented. The worker keeps
using cached entries if a refresh fails and shows the generic clipp-rs activity
when no match is available. Disposable recorder scopes skip Discord entirely.

## Local commands

One request occupies one byte-mode pipe connection. A four-byte little-endian
length precedes UTF-8 JSON with `version` and `body`. Version 1 limits frames to
256 KiB and pages to 64 clips. Commands carry settings, clip IDs and local paths.
Video, audio and thumbnails travel through local files and the media pipeline.

The pipe name includes the version, user SID and test scope. The first listener
requires first-instance ownership. A protected ACL grants access to the user
SID and the server rejects remote clients. The client checks the server token’s
SID before sending a request. Eight connections, a 32-event engine queue and
per-request deadlines bound pending work. A media job acknowledges admission
to the queue. Its result appears in recorder status.
[Wire format](../crates/protocol/src/pipe/frame.rs) · [Pipe security](../crates/protocol/src/pipe/security.rs) · [Engine dispatch](../apps/engine/src/ipc.rs)

The engine advertises cursor, mixer and sound preferences in the optional
top-level `recording_options` field of Status. The separate `encoding` block
contains the video format, performance preference, AAC rate and microphone
filter. The optional `theme` and `dashboard_hardware_acceleration` fields identify
dashboard preferences. Configure accepts these fields inside `settings`.
Omitted fields keep their saved values.
This keeps the strict `status.settings` schema readable by older dashboards.

## Capture and replay

A worker invocation of `clipp-engine.exe` captures the selected display or window
through Windows Graphics Capture, except for explicit Windows 10 display targets.
Those use DXGI Desktop Duplication. Game and window targets never switch to
desktop capture. The worker keeps up to five incoming D3D11 surfaces
and selects by presentation time for each output frame. A still window repeats
its last frame so the recording keeps time.

The capture worker loads FFmpeg through a small C adapter. On the tested
RTX 3070, D3D11 converts SDR capture textures to BT.709 NV12 on the GPU and
feeds them to NVENC. The [worker configuration](../apps/engine/src/capture/encoding.rs)
selects a codec and input layout. [Encoder options](../apps/engine/src/capture/encoding.h)
and [HDR conversion](../apps/engine/src/capture/hdr.h) stay inside the adapter.
WASAPI supplies microphone, output-device or process-tree
loopback audio. Selected executables have individual gains. The mixer aligns
inputs to the recording clock, resamples to 48 kHz and fills gaps with silence.
Optional [microphone filtering](../apps/engine/src/capture/audio/denoise.rs)
runs before the mix and uses 10 ms of the existing delivery buffer.
The default AAC track is the stereo mix. Separate-track mode also writes
isolated system/application and microphone tracks. Windows job objects tie child media processes to the engine.
On stop, the controller publishes a cutoff in an eight-byte mapping in the run
directory. The worker finishes video at that deadline while the mixer delivers
the remaining audio.
[Capture](../apps/engine/src/capture/mod.rs) · [Media formats, backpressure and disk limits](media-tools.md)

Replay keeps encoded segments on disk. Each segment starts at a keyframe and
normally spans one second. A save pins its time range before the rolling buffer
can discard it. HEVC and AV1 saves also pin the fMP4 initialization segment.
A replay can start one keyframe interval before the requested time.
Sessions pin the same stream until stopped. The exporter remuxes those segments
to MP4 without re-encoding. An export intent and the completed segments survive
a crash. On restart the engine can finish through the last complete segment.
[Spool](../apps/engine/src/capture/spool.rs) · [Recovery](../apps/engine/src/capture/recovery.rs)

With Replay enabled and automatic game capture waiting, the engine scans
for new windows every two seconds. [Epic recognition](../apps/engine/src/capture/games/epic.rs)
checks for an `.egstore` directory and matches a complete Windows installation
in `%LOCALAPPDATA%/com.epicgames.eglv2/installations.jsonl` to a game in
`cache/prod/catalog-cache.json` by item ID and namespace. Older launchers
use `.item` files under `%PROGRAMDATA%/Epic/EpicGamesLauncher/Data/Manifests`.
Within the matching folder, the running executable must match the launch
path or the game title. The latter handles games started by a launcher.

The tray invalidates source-list entries when Windows destroys their windows.
Before publishing the list or accepting a selection, the engine waits for earlier
destruction events to arrive. Each new binding gets its own window property value.
The recording worker checks that value after the first WGC frame and before
encoding. If the window closes, selecting its replacement creates a new binding,
even when Windows recycles the HWND in the same process. Restarting the engine
also requires selecting the window again. Legacy clients may still configure
a raw HWND and receive the bound numeric source ID in Status. Windows blocks
property changes on higher-integrity windows, so those selections fail.

A screenshot uses a one-shot Windows Graphics Capture job with the same
selected source. For window screenshots the job verifies its binding again before
publishing the native-resolution PNG for indexing and thumbnail generation.
Startup discards unverified frames. The recorder waits for an accepted screenshot
job when quitting or installing an update.

## Library and settings

The engine writes settings through a temporary file and replacement. It stores
clips in SQLite with a write-ahead log. A bounded worker runs imports, thumbnail
generation, original-file exports and deletion. A separate catalog connection serves searches, pages and favorite edits during media jobs.
The star updates on click, and the recorder acknowledges the SQLite write before reporting success.

Imports are staged and fingerprinted before publication. Compatible MP4s copy
directly. Other supported media can be remuxed or converted. Trash keeps media
and bookmarks. Permanent deletion journals the operation and removes only managed
library files. Startup reconciles pending imports, captures and deletions.
[Library](../apps/engine/src/storage/mod.rs) · [Job queues](../apps/engine/src/work.rs) · [Files and backups](data-and-privacy.md)

### Clip editing

The dashboard samples the filmstrip with bounded, local FFmpeg seeks. While
scrubbing, the playhead follows the pointer directly. The player requests the
latest preview frame when the previous seek finishes. Releasing the pointer
seeks to the selected frame immediately.

The dashboard sends
the source ID, start and exclusive end in microseconds, audio choice, quality,
optional size limit and destination to the engine. A single render can be queued
or running. Its token and progress travel in Status independently of recorder
notices. Closing the dashboard releases the preview and leaves the job with the
library worker.

The worker encodes H.264 and optional stereo AAC into a staging file. It checks
size and duration before publishing. Library saves use the import journal and
shift retained bookmarks to the new origin. External exports and clipboard files
omit game metadata. Only the dashboard writes to the clipboard after a request
it initiated. [Editor](../apps/dashboard/src/app/editor.rs) ·
[Rendering](../apps/engine/src/storage/edit.rs)

## Dashboard

The [Slint root](../apps/dashboard/ui/app.slint) composes the title bar, navigation
and feature views. Shared controls and tokens live in `ui/shared`.
The theme picker and controls read the same palettes. The native frame uses
the active border color, and Windows contrast colors override the palette
until contrast mode ends. Dashboard preferences leave capture and hotkeys running.
The IPC worker gives the first recorder status up to two seconds to select
FemtoVG (OpenGL) before window creation. Software rendering is the default.
If accelerated startup fails before the native window is ready, the dashboard
relaunches once with `--software-rendering`, preserving any requested clip.
The Rust application owns navigation, playback state and command dispatch. Windows-specific
code in `src/platform` owns the native frame, file dialogs, pipe client and player.

Win32 uses the Slint layout bounds to distinguish draggable caption space from
recorder controls at the current display scale. The library loads visible rows
and one extra row on each side. Opening the player or settings releases the grid
images. After a short hover, one Media Foundation player loops the local clip
with audio muted. The dashboard samples it at 12 FPS into a reusable bitmap bounded
to the thumbnail's 640 × 480 size limit. Both images use the same centered crop.
Cards with an audio track can unmute that player or open fullscreen at the preview position.
Leaving the card releases the preview. The full player reads the selected file in the dashboard process and
releases it when playback closes. [Window frame](../apps/dashboard/src/platform/frame.rs) · [Application](../apps/dashboard/src/app.rs)

## Installation and updates

The NSIS wizard runs as the current user. Its native plugin validates the destination
and calls Windows Installer directly with the embedded per-user package. The MSI owns the
program files and uninstall registration. Clips, settings and unfinished saves
live outside the install folder. Setup waits for the recorder to release its
library lock before replacing or removing the application.

On a Desktop where other local users can create files, Setup places its shortcut
after MSI finishes. It records the identity of the old shortcut before a move or
removal so an interrupted run can resume without taking over a different file.

The dashboard sends update commands over the existing recorder pipe. The
engine reads release information from the clipp-rs GitHub repository and validates
the version and download URL in `latest.json`. The engine and installation helper
verify the installer against the embedded signature and compiled Minisign public key.
Downloading and installing are separate user actions. During installation a
temporary helper waits for the recorder to finish saving, runs setup and reopens
the application. [Engine updater](../apps/engine/src/updates/mod.rs) · [Release guide](releases.md)
