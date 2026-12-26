# Architecture

[Commands](#local-commands) · [Capture](#capture-and-replay) · [Library](#library-and-settings) · [Dashboard](#dashboard) · [Updates](#installation-and-updates)

## Workspace

| Component | Owns |
| --- | --- |
| [Engine](../apps/engine/src/main.rs) | Recording, keyboard shortcuts, the tray, settings and the clip library. The engine can run without a dashboard. |
| [Dashboard](../apps/dashboard/src/main.rs) | The Slint window, browsing, native dialogs and playback. |
| [Protocol](../crates/protocol/src/lib.rs) | The settings and clip types used by both binaries, versioned messages and per-user transport. |

### Platform boundaries

The workspace builds the same two executables on Windows and Linux. Rust
selects native modules at compile time. Keep decisions about when to record,
which segments to retain and how to recover a save in the shared controller.

| Boundary | Shared code | Windows | Linux |
| --- | --- | --- | --- |
| [Capture](../apps/engine/src/capture/mod.rs) | Source selection, run lifecycle, game timeline, spool and export | [Windows Graphics Capture and DXGI](../apps/engine/src/capture/windows/mod.rs) | [ScreenCast, PipeWire and X11](../apps/engine/src/capture/linux/mod.rs) |
| [Tray](../apps/engine/src/tray.rs) | Shortcut validation and recorder events | [Win32](../apps/engine/src/tray/windows.rs) | [StatusNotifierItem, portal and X11](../apps/engine/src/tray/linux.rs) |
| [Dashboard](../apps/dashboard/src/platform/mod.rs) | Slint views, commands, editing and playback state | [Win32 and Media Foundation](../apps/dashboard/src/platform/windows/mod.rs) | [winit, desktop dialogs and GStreamer](../apps/dashboard/src/platform/linux/mod.rs) |
| [Transport](../crates/protocol/src/pipe.rs) | Framing, connection limits and deadlines | [Named pipes](../crates/protocol/src/pipe/windows.rs) | [Unix sockets](../crates/protocol/src/pipe/linux.rs) |
| [Updates](../apps/engine/src/updates/mod.rs) | Release eligibility, downloads, verification and drain | [Setup helper](../apps/engine/src/updates/windows/helper.rs) | [AppImage replacement and Debian handoff](../apps/engine/src/updates/linux/helper.rs) |

A new backend, such as macOS, implements the same module interfaces. Start
with scoped storage, transport and process lifetime. Add source discovery,
input, encoding, playback and shortcuts behind those interfaces. Publish
supported controls and encoder choices to the shared Slint models. Keep native
dependencies, packaging and update handoff specific to the target.

## Process lifetime

| Event | Behavior |
| --- | --- |
| Launch | The dashboard connects to its sibling engine, starting it if needed. The engine locks the library. Later launches activate the open dashboard using a Windows session mutex and window marker or a Linux lock and private datagram socket. |
| Close dashboard | The player and window exit. The engine continues capture and handles registered shortcuts. |
| Idle | The controller blocks on events. During capture it checks the spool on events or after 100 ms. |
| Quit from tray or Linux Settings | Stop capture, finish pending recording exports, drain the library worker and close the dashboard. |

[Runtime](../apps/engine/src/runtime.rs) · [Tray](../apps/engine/src/tray.rs)

## Discord Rich Presence

The [Discord worker](../apps/engine/src/discord.rs) receives the store ID and
executable basename from the current capture sample when both switches are on.
It looks up the Steam ID or, on Windows, the Epic ID locally, falling back to a
unique executable match for the current platform. Only a matched catalog entry can supply the public game name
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

Each local request uses a fresh connection. The engine
acknowledges admission to the media queue and reports the result in Status.

| Protocol v1 | Contract |
| --- | --- |
| [Frame](../crates/protocol/src/pipe/frame.rs) | Four-byte little-endian length and UTF-8 JSON with `version` and `body`. Maximum 256 KiB and 64 clips per page. Media stays in local files. |
| [Windows identity](../crates/protocol/src/pipe/security.rs) | Pipe name includes version, user SID and test scope. Require first-instance ownership, a user-only ACL and local clients. The client verifies the server token SID. |
| [Linux identity](../crates/protocol/src/pipe/linux.rs) | Require private, user-owned runtime directories and matching peer UIDs on both ends. Hold a lock while serving the versioned socket so only its owner can replace a stale endpoint. |
| [Dispatch](../apps/engine/src/ipc.rs) | Eight connections, a 32-event engine queue and per-request deadlines. |

On shutdown the recorder closes the listener and gives admitted connections
up to 250 ms to finish their replies. Joining the command thread lets the
Unix listener remove its socket before releasing the recorder lease. The
next startup can still replace a stale socket after an abnormal exit.

The engine advertises cursor, mixer and sound preferences in the optional
top-level `recording_options` field of Status. The separate `encoding` block
contains the video format, performance preference, AAC rate and microphone
filter. The optional `theme` and `dashboard_hardware_acceleration` fields identify
dashboard preferences. Configure accepts these fields inside `settings`.
Omitted fields keep their saved values.
This keeps the strict `status.settings` schema readable by older dashboards.

## Capture and replay

### Windows

1. **Select the source.** [Capture](../apps/engine/src/capture/mod.rs) runs
   in a child engine process. Windows 10 display targets use DXGI Desktop
   Duplication. All other targets use Windows Graphics Capture. A window or
   game never falls back to the entire desktop.
2. **Encode.** The [worker](../apps/engine/src/capture/windows/encoding.rs) selects
   the codec and input layout. The C adapter handles [encoder options](../apps/engine/src/capture/windows/encoding.h)
   and [HDR conversion](../apps/engine/src/capture/windows/hdr.h). WASAPI supplies
   device or process-tree loopback and microphone audio. Apply [mic filtering](../apps/engine/src/capture/windows/audio/denoise.rs)
   before mixing. See [media tools](media-tools.md) for clocks and limits.
3. **Save.** Pin the requested range in the [spool](../apps/engine/src/capture/spool.rs)
   before pruning. Sessions pin the same stream until stopped. The exporter
   remuxes to MP4 without re-encoding. [Recovery](../apps/engine/src/capture/recovery.rs)
   can finish requested saves through the last complete segment.
4. **Stop.** The controller publishes a cutoff in an eight-byte mapping in
   the run directory. The worker ends video at that deadline while the mixer
   drains audio. Windows job objects tie child processes to engine lifetime.

### Linux

1. **Acquire one source.** [Wayland](../apps/engine/src/capture/linux/portal.rs)
   validates the ScreenCast grant before opening its restricted remote.
   The [PipeWire reader](../apps/engine/src/capture/linux/pipewire.rs) selects
   the granted serial or a specific legacy node ID and disables fallback.
   Only a monitor can have a restore token. On [X11](../apps/engine/src/capture/linux/x11.rs)
   the selected source is a RandR monitor or a window ticket. A destroy event
   retires the ticket even when the server recycles the window ID. Window
   capture reads the redirected XComposite pixmap.
2. **Feed the encoder.** The [input](../apps/engine/src/capture/linux/input.rs)
   retains the latest frame for screenshots and idle Wayland surfaces.
   Encoder retries share that input. [FFmpeg](../apps/engine/src/capture/linux/encoding.rs)
   receives BGRx video over stdin. The [audio backend](../apps/engine/src/capture/linux/audio/stream.rs)
   opens each selected device directly through libpulse and feeds stereo PCM
   over a private socket. It disables stream moves and checks the device name
   and index before forwarding samples. Losing a device stops capture. Encoder
   progress drives the same controller as on Windows.
3. **Publish and drain.** FFmpeg renames complete one-second segments into the
   shared spool. H.264 uses MPEG-TS. HEVC and AV1 use fragmented MP4 with an
   initialization segment. On stop, the engine closes the video pipe, gives
   the encoder a bounded time to flush and finalizes pinned ranges. Losing the
   selected source ends capture.

### Game detection

With Replay enabled and automatic game capture waiting, the engine scans
for new windows every two seconds. On X11 the recorder uses window process
IDs, local executable paths, Steam metadata and custom registrations. Wayland
uses the user's portal selection and skips automatic window enumeration.

On Windows, [Epic recognition](../apps/engine/src/capture/games/epic.rs)
checks for an `.egstore` directory and matches a complete Windows installation
in `%LOCALAPPDATA%/com.epicgames.eglv2/installations.jsonl` to a game in
`cache/prod/catalog-cache.json` by item ID and namespace. Older launchers
use `.item` files under `%PROGRAMDATA%/Epic/EpicGamesLauncher/Data/Manifests`.
Within the matching folder, the running executable must match the launch
path or the game title. The latter handles games started by a launcher.

### Window identity and screenshots

The Windows tray invalidates source-list entries when Windows destroys their windows.
Before publishing the list or accepting a selection, the engine waits for earlier
destruction events to arrive. Each new binding gets its own window property value.
The recording worker checks that value after the first WGC frame and before
encoding. If the window closes, selecting its replacement creates a new binding,
even when Windows recycles the HWND in the same process. Restarting the engine
also requires selecting the window again. Legacy clients may still configure
a raw HWND and receive the bound numeric source ID in Status. Windows blocks
property changes on higher-integrity windows, so those selections fail.

A screenshot uses a one-shot job with the same selected source. For window screenshots the job verifies its binding again before
publishing the native-resolution PNG for indexing and thumbnail generation.
Startup discards unverified frames. The recorder waits for an accepted screenshot
job when quitting or installing an update.

## Library and settings

The engine writes settings through a temporary file and replacement. It stores
the [Linux desktop type](../apps/engine/src/linux/desktop.rs) in the same file,
outside the settings sent to the dashboard. The recorder checks it before
resuming Replay because X11 and Wayland both use `display:0`.

The engine stores clips in SQLite with a write-ahead log. A bounded worker
runs imports, thumbnail generation, original-file exports and deletion.
A separate catalog connection serves searches, pages and favorite edits during media jobs.
The star updates on click, and the recorder acknowledges the SQLite write before reporting success.

Imports are staged and fingerprinted before publication. Compatible MP4s copy
directly. Other supported media can be remuxed or converted. Trash keeps media
and bookmarks. The dashboard hides cards when it queues a Trash action and
filters stale pages until the media worker goes idle. It then reloads the
catalog so any rejected changes are visible again. A selection takes one worker
job. Empty Trash targets all ready items in Trash when that job runs.
The library stores the time each item entered Trash and clears it on restore.
The media worker checks for expiry at startup and hourly. On upgrade, the first
library open timestamps previously undated Trash entries. A disconnected
library disables expiry in the fallback library.
Permanent deletion journals the operation and removes only managed
library files. Startup reconciles pending imports, captures and deletions.
[Library](../apps/engine/src/storage/mod.rs) · [Job queues](../apps/engine/src/work.rs) · [Files and backups](data-and-privacy.md)

### Clip editing

The dashboard samples the filmstrip with bounded, local FFmpeg seeks. While
scrubbing, the playhead follows the pointer directly. The player requests the
latest preview frame when the previous seek finishes. Releasing the pointer
seeks to the selected frame immediately.

The dashboard sends the source ID, start and exclusive end in microseconds, audio choice, quality,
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

### Playback and previews

The Rust application owns navigation, playback state and command dispatch.
The Linux [player](../apps/dashboard/src/platform/linux/player.rs) decodes
local files with GStreamer and passes RGBA frames to Slint through a bounded
appsink. A paused seek uses the preroll frame. The reusable hover player is
released when the card leaves the preview state.

Win32 uses the Slint layout bounds to distinguish draggable caption space from
recorder controls at the current display scale. The library loads visible rows
and one extra row on each side. Opening the player or settings releases the grid
images. After a short hover, one Media Foundation player loops the local clip
with audio muted. The dashboard samples it at 12 FPS into a reusable bitmap bounded
to the thumbnail's 640 × 480 size limit. Both images use the same centered crop.
Cards with an audio track can unmute that player or open fullscreen at the preview position.
Leaving the card releases the preview. The full player reads the selected file in the dashboard process and
releases it when playback closes. [Window frame](../apps/dashboard/src/platform/windows/frame.rs) · [Application](../apps/dashboard/src/app.rs)

## Installation and updates

On Linux the dashboard and recorder launch independent instances of the
same AppImage so either process can exit first. A Debian installation keeps
both binaries in `/usr/lib/clipp-rs`. The engine selects the running package
in `latest-v2.json`, verifies its exact URL and platform-specific signature,
and checks the staged copy again before installation. It replaces a user-owned
AppImage by atomic rename and restores the previous file if spawning fails.
For Debian it opens the verified package in the system installer.

On Windows the NSIS wizard runs as the current user. Its native plugin validates the destination
and calls Windows Installer directly with the embedded per-user package. The MSI owns the
program files and uninstall registration. Clips, settings and unfinished saves
live outside the install folder. Setup waits for the recorder to release its
library lock before replacing or removing the application.

On a Desktop where other local users can create files, Setup places its shortcut
after MSI finishes. It records the identity of the old shortcut before a move or
removal so an interrupted run can resume without taking over a different file.

On Windows the dashboard sends update commands over the existing recorder pipe. The
engine reads release information from the clipp-rs GitHub repository and validates
the version and download URL in `latest.json`. The engine and installation helper
verify the installer against the embedded signature and compiled Minisign public key.
Downloading and installing are separate user actions. During installation a
temporary helper waits for the recorder to finish saving, runs setup and reopens
the application. [Engine updater](../apps/engine/src/updates/mod.rs) · [Release guide](releases.md)
