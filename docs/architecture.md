# Architecture

[Commands](#local-commands) · [Capture](#capture-and-replay) · [Library](#library-and-settings) · [Dashboard](#dashboard) · [Updates](#installation-and-updates)

## Workspace

| Component | Owns |
| --- | --- |
| [Engine](../apps/engine/src/main.rs) | Recording, keyboard shortcuts, the tray, settings and the clip library. The engine can run without a dashboard. |
| [Dashboard](../apps/dashboard/src/main.rs) | The Slint window, browsing, native dialogs and playback. |
| [Protocol](../crates/protocol/src/lib.rs) | The settings and clip types used by both binaries, versioned messages and per-user transport. |

### Platform boundaries

The workspace builds the same two executables on Windows, Linux and macOS. Rust
selects native modules at compile time. Keep decisions about when to record,
which segments to retain and how to recover a save in the shared controller.

Organize native code by the feature that uses it. A small backend can live in
`windows.rs`, `linux.rs` or `macos.rs`. When it owns several modules, use a
directory with a `mod.rs` entry point. The feature exposes the selected
implementation to its callers. Keep code common to Linux and macOS in
`unix.rs` or `unix/` when both systems use the same mechanism.

| Boundary | Shared code | Windows | Linux | macOS |
| --- | --- | --- | --- | --- |
| [Capture](../apps/engine/src/capture/mod.rs) | Source selection, run lifecycle, game timeline, spool and export | [Windows Graphics Capture and DXGI](../apps/engine/src/capture/windows/mod.rs) | [ScreenCast, PipeWire and X11](../apps/engine/src/capture/linux/mod.rs) | [ScreenCaptureKit and VideoToolbox](../apps/engine/src/capture/macos/mod.rs) |
| [Tray](../apps/engine/src/tray.rs) | Shortcut validation and recorder events | [Win32](../apps/engine/src/tray/windows/mod.rs) | [StatusNotifierItem, portal and X11](../apps/engine/src/tray/linux/mod.rs) | [AppKit, Carbon and ServiceManagement](../apps/engine/src/tray/macos/mod.rs) |
| [Library files](../apps/engine/src/storage/files.rs) | Names, test scopes and staged copies | [Windows file handles and moves](../apps/engine/src/storage/files/windows.rs) | [XDG data and Unix files](../apps/engine/src/storage/files/unix.rs) | [Application Support and Unix files](../apps/engine/src/storage/files/unix.rs) |
| [Dashboard](../apps/dashboard/src/platform/mod.rs) | Slint views, commands, editing and playback state | [Win32 and Media Foundation](../apps/dashboard/src/platform/windows/mod.rs) | [winit, desktop dialogs and GStreamer](../apps/dashboard/src/platform/linux/mod.rs) | [AppKit and AVFoundation](../apps/dashboard/src/platform/macos/mod.rs) |
| [Transport](../crates/protocol/src/pipe.rs) | Framing, connection limits and deadlines | [Named pipes](../crates/protocol/src/pipe/windows/mod.rs) | [Unix sockets](../crates/protocol/src/pipe/unix.rs) | Same Unix transport with local peer credentials |
| [Updates](../apps/engine/src/updates/mod.rs) | Release eligibility, downloads, verification and drain | [Setup helper](../apps/engine/src/updates/windows/helper.rs) | [AppImage replacement and Debian handoff](../apps/engine/src/updates/linux/helper.rs) | [Verified disk image and bundle exchange](../apps/engine/src/updates/macos/helper.rs) |

Linux and macOS share the [Unix encoder process](../apps/engine/src/capture/unix/process.rs),
including pipe ownership, progress, timeouts and shutdown. Each backend
chooses the video input format and how to drain its audio samples. Windows
and macOS share [game audio tracking](../apps/engine/src/capture/game_audio.rs)
when the encoder needs to follow a changing game process.

Platform-specific commands and settings are conditional parts of the
[protocol](../crates/protocol/src/model.rs). The dashboard exposes supported
choices to Slint. The recorder [applies source changes](../apps/engine/src/runtime/capture_settings.rs)
using the backend's replay policy. For example, on macOS a new window
selection retires the previous display before attempting to open the window.
If the switch fails, the saved target remains unarmed.

## Process lifetime

| Event | Behavior |
| --- | --- |
| Launch | The dashboard connects to its sibling engine, starting it if needed. The engine locks the library. Later launches activate the open dashboard using a Windows session mutex and window marker or a Unix lock and private datagram socket. |
| Close dashboard | The player and window exit. The engine continues capture and handles registered shortcuts. |
| Quick Clip Preview | The recorder opens a separate player window on demand. Closing it leaves the dashboard and recorder alone. |
| Idle | The controller blocks on events. During capture it checks the spool on events or after 100 ms. |
| Quit from tray, menu bar or Settings | Stop capture, finish pending recording exports, drain the library worker and close the dashboard. |

[Runtime](../apps/engine/src/runtime.rs) · [Tray](../apps/engine/src/tray.rs)

On macOS AppKit owns the recorder's main thread. The status menu and
registered shortcuts send events to the recorder controller. The dashboard
starts the engine in its own process group. Optional sign-in startup uses
a per-user `SMAppService` login agent whose launcher starts the same engine
without opening a dashboard. A test scope bypasses desktop integration.

## Discord Rich Presence

The [Discord worker](../apps/engine/src/discord.rs) receives the store ID and
executable basename from the current capture sample when both switches are on.
It looks up the Steam ID or, on Windows, the Epic ID locally, falling back to a
unique executable match for the current platform. Only a matched catalog entry can supply the public game name
and artwork. The recorder keeps local paths and custom names private.

For display capture, the detector tracks the last recognized game process
for Discord. Windows checks a process handle for exit. On macOS the detector
verifies the PID, launch time and executable path even when the game has no
visible windows. Stopping sharing or changing targets clears the tracked
game. Clip attribution and game presets continue to use the current capture
sample.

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
| [Windows identity](../crates/protocol/src/pipe/windows/security.rs) | Pipe name includes version, user SID and test scope. Require first-instance ownership, a user-only ACL and local clients. The client verifies the server token SID. |
| [Unix identity](../crates/protocol/src/pipe/unix.rs) | Require private, user-owned runtime directories and matching peer UIDs on both ends. Hold a lock while serving the versioned socket so only its owner can replace a stale endpoint. |
| [Dispatch](../apps/engine/src/ipc.rs) | Eight connections, a 32-event engine queue and per-request deadlines. |

For Configure, StartSession and Screenshot the dashboard sends the source
it observed in `expected_target`. The controller compares that value and acts
in the same event, so a stale request cannot start capture on a new display.
Local shortcuts and older clients can omit the field to use the current target.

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
The optional `replay_options` block carries the buffer minimum and the two
additional replay actions. The first two retain their original settings fields.
This keeps the strict `status.settings` schema readable by older dashboards.

## Capture and replay

The engine registers all four replay actions. The Clip button and first
shortcut use the active game's clip length or the global default. One run
retains the longest of that length, the bound extra actions and the optional
buffer minimum. A settings change updates the live retention limit. The next
tick pins pending saves before pruning. Increasing the limit cannot restore
segments already pruned.

### Windows

1. **Select the source.** [Capture](../apps/engine/src/capture/mod.rs) runs
   in a child engine process. Windows 10 display targets use DXGI Desktop
   Duplication. All other targets use Windows Graphics Capture. A window or
   game never falls back to the entire desktop.
2. **Encode.** The [worker](../apps/engine/src/capture/windows/encoding.rs) selects
   the codec and input layout. The C adapter handles [encoder options](../apps/engine/src/capture/windows/encoding.h)
   and [HDR conversion](../apps/engine/src/capture/windows/hdr.h). WASAPI supplies
   device or process-tree loopback and microphone audio. Apply [mic filtering](../apps/engine/src/capture/windows/audio/denoise.rs)
   before mixing. [Track order](../apps/engine/src/capture/tracks.rs) follows
   the run settings. The save intent carries track names and recording levels
   across recovery without executable paths. See [media tools](media-tools.md) for clocks and limits.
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
   and index before forwarding samples. Losing a device stops capture.
   [Application capture](../apps/engine/src/capture/linux/audio/applications.rs)
   monitors individual sink inputs on their output monitors, matches local
   process trees and writes fixed stereo slots on one clock. Encoder
   progress drives the same controller as on Windows.
3. **Publish and drain.** FFmpeg renames complete one-second segments into the
   shared spool. H.264 uses MPEG-TS. HEVC and AV1 use fragmented MP4 with an
   initialization segment. On stop, the engine closes the video pipe, gives
   the encoder a bounded time to flush and finalizes pinned ranges. Losing the
   selected source ends capture.

### macOS

1. **Select a source.** [The picker](../apps/engine/src/capture/macos/target.rs)
   binds a display UUID or a temporary window ticket to a WindowServer ID,
   PID and process start time. Passive discovery checks existing consent.
   Refresh in Capture settings or an explicit capture action can ask for
   screen access. An unarmed or missing window selection blocks capture,
   including screenshots. Switching sources first retires the old target.
2. **Capture.** [ScreenCaptureKit](../apps/engine/src/capture/macos/capture.m)
   resolves the chosen display or a desktop-independent window and retains
   the latest pixel buffer. A static surface can reuse its last frame.
   Streams that can use VideoToolbox allow up to four surfaces so capture can
   continue while the writer holds a current and a future frame.
   Stopped, blank and suspended streams end capture. A one-shot screenshot
   uses the same filter with SCScreenshotManager and ImageIO.
3. **Encode.** [VideoToolbox](../apps/engine/src/capture/macos/encoding.m)
   consumes NV12 surfaces directly. HDR uses a 10-bit conversion surface.
   The hardware session emits ordered H.264 or HEVC access units and forces a
   keyframe each second. The writer selects by publication time. If it falls
   behind, it keeps one future frame until eligible and can skip intermediate
   updates. FFmpeg assigns timestamps and muxes the segments.
   Automatic mode can retry an encoder failure using raw video and software
   encoding on the same input. A lost source ends the run.
4. **Mix.** [Audio](../apps/engine/src/capture/macos/audio.m) uses the
   selected microphone and either system sound or individual application
   filters. Changing application owners replaces the matching audio tap.
   [Track order](../apps/engine/src/capture/tracks.rs) follows the run settings.
   Save intents carry track names across recovery without executable paths.
   All PCM tracks start at the hardware worker's initial snapshot. Software
   encoding starts PCM at the first raw write because FFmpeg timestamps raw
   frames on arrival.
   [Unix audio](../apps/engine/src/capture/unix/audio.rs) supplies the mix,
   optional separate AAC tracks and microphone filters to the same muxer.

### Game detection

With Replay enabled and automatic game capture waiting, the engine scans
for new windows every two seconds. On X11 the recorder uses window process
IDs, local executable paths, Steam metadata and custom registrations. Wayland
uses the user's portal selection and skips automatic window enumeration.

On macOS [bundle detection](../apps/engine/src/capture/games/macos.rs)
checks the running executable against the app's property list before using
its category, engine resources or local Steam data. The Steam launch entry
can identify a bundle or its executable. A preset or custom registration
can name an otherwise unknown application. Automatic detection waits for a
game window and can resume waiting after a game exits.

On Windows, [Epic recognition](../apps/engine/src/capture/games/windows/epic.rs)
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
library files. An outstanding capture job protects its recording and bookmarks
from deletion even if an earlier engine already indexed the recording.
Startup reconciles pending imports, captures and deletions.
[Library](../apps/engine/src/storage/mod.rs) · [Job queues](../apps/engine/src/work.rs) · [Files and backups](data-and-privacy.md)

The journal fingerprints the staged output of imports, edits and screenshots.
Recovery checks that fingerprint before accepting a published file or retrying
deletion. New screenshots use `.part2` until publication. A legacy screenshot
`.part` without a journal row could be either an interrupted save or a leftover
link to a deleted image. Startup leaves it in place without indexing it.
If a video journal insert fails, the worker can remove the file it still
holds open. Startup leaves unindexed import and edit stages in place because
their names alone cannot prove that they still belong to the failed save.
Screenshot purges verify staging aliases while the PNG is still present.
The worker credits space to the budget only after the catalog deletion commits.

### Clip editing

The dashboard samples the filmstrip with bounded, local FFmpeg seeks. While
scrubbing, the playhead follows the pointer directly. The player requests the
latest preview frame when the previous seek finishes. Releasing the pointer
seeks to the selected frame immediately.

The [crop editor](../apps/dashboard/src/app/editor/crop.rs) keeps the selection
in source pixels after display rotation. The player maps that rectangle onto
the picture inside any letterboxing. Slint handles input on all platforms.
Windows draws the same guides over the native video in a click-through layer.

The dashboard sends the source ID, start and exclusive end in microseconds,
audio choice, quality, optional [crop](../crates/protocol/src/crop.rs), size
limit and destination to the engine. The engine checks that the rectangle
fits the source and uses even pixel coordinates and dimensions. FFmpeg crops
before scaling and preserves the display ratio of fixed presets.

Only one render can be queued or running. Its token and progress travel in
Status independently of recorder notices. Closing the dashboard releases
the preview and leaves the job with the library worker.

The worker encodes H.264 and optional stereo AAC into a staging file. Keeping
all tracks copies compatible AAC for full-length, uncapped exports. Trims and
size limits use the selected AAC rate per track. The worker checks track layout,
size and duration before publishing. Library saves use the import journal and
shift retained bookmarks to the new origin. External exports and clipboard files
omit game metadata. The dashboard handles editor copies. The recorder's
**Clip and copy** hotkey copies the original file after indexing. The request
is tied to one replay job in memory and never restored during recovery. [Editor](../apps/dashboard/src/app/editor.rs) ·
[Rendering](../apps/engine/src/storage/edit.rs)

### Editor audio

For full-length uncapped edits without a crop, the worker can copy compatible H.264 at High
or at Balanced up to 1080p. Copying stereo AAC requires an unchanged route and
gain. A trim always re-encodes to avoid including audio before the selection.

The MP4 tag `clipp_mix_v1` stores the optional system group, isolated source
levels and whether each stream precedes its fader. Windows and Linux gate zero
levels before splitting. Process selection, microphone gating and filtering
remain upstream. An aggregate system track retains the balance of its members.
Only separate streams following **Recording mix** are treated as isolated.
Missing metadata means unity relative to the stored samples. Backends that
apply gain before the split must mark those tracks as post-fader. In that case
each slider applies the ratio between the new and recorded levels. A recorded
zero stays silent.

[Routing](../crates/protocol/src/mixer.rs) is shared by the dashboard and engine.
Track zero supplies the original balance. Changing a source replaces that route
with the weighted isolated tracks. Adjusted all-track exports apply the mix to
each retained stream and mark those gains as baked in. Single-track exports drop
the routing tag. The [preview](../apps/dashboard/src/app/editor/preview.rs)
mutes the native player during processing, aligns a bounded queue of stereo
samples to its video clock and changes weights at the output buffer. Device
startup or a seek can briefly silence audio while decoding catches up.
The [export filters](../apps/engine/src/storage/edit/audio.rs) use the same
linear gain and soft knee above 0.9.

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

The [preview shortcut](../apps/engine/src/runtime/preview.rs) looks up the
latest available clip on a worker and starts the sibling executable with
`--quick-preview`. This [entry point](../apps/dashboard/src/app/quick_preview.rs)
creates only the player window, before the dashboard instance check and IPC
client startup. The recorder sends the managed file path and playback preferences
over the child's private stdin pipe. Further presses reuse that pipe. EOF closes
the player when the recorder exits. No preview process or timer runs at idle.

The Rust application owns navigation, playback state and command dispatch.
The Linux [player](../apps/dashboard/src/platform/linux/player.rs) decodes
local files with GStreamer and passes RGBA frames to Slint through a bounded
appsink. A paused seek uses the preroll frame. The reusable hover player is
released when the card leaves the preview state.

The [Mac player](../apps/dashboard/src/platform/macos/player.rs) uses
AVFoundation for timing, audio selection and seeking. Core Image scales
video output for the Slint view and hover previews. For unsupported video
a bounded [FFmpeg worker](../apps/dashboard/src/platform/macos/player/software.rs)
decodes frames while the native player keeps the clock and audio. Closing
the player releases the decoder. Trimming and export stay in the engine.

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
and budgets the installation copy against the destination filesystem's free
space before stopping capture. It verifies that copy again before installation.
For a user-owned AppImage, the engine checks both file identities around an
atomic exchange. If spawning the update fails, the engine exchanges the
files back when both names still match. If rollback fails, it keeps the
backup and reports the paths it can verify, including any other displaced
file. A recording restart failure preserves those recovery details.
For Debian the engine opens the verified package in the system installer.

On macOS both executables and the pinned media tools live in the app
bundle. The engine selects the signed disk image for its build architecture.
It mounts a verified copy read-only, checks the staged app and prepares it on
the installation volume. After draining, the updater rechecks identity and
content and atomically exchanges the two bundles. The new engine verifies
its bundle and permissions metadata. A separate dashboard probe creates the
Slint component tree without opening a window or connecting to the library.
If either probe fails or the new dashboard process cannot start, the updater
attempts the reverse exchange. A failed restore preserves the backup and
reports its path. Automatic rollback ends when the dashboard process starts.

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
