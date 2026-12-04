# Desktop and library

The renderer owns the library, playback interface, capture settings, and editor. Electron main owns SQLite and mediates access to files, FFmpeg jobs, and the recorder. The overlay ships as its own bundle. All archive locators below refer to the unmodified `current/resources/app.asar` in the [build evidence](../../evidence/build.json).

## Process boundary

| Evidence | Observed behavior |
| --- | --- |
| `index.js:139` | Selects the production main-process bundle, `main.min.js`. |
| `preload.min.js:1` | Exposes `MedalIPC` through Electron's context bridge. It wraps renderer calls for library, media, and recorder operations. |
| `chunks/renderer-LibraryClips.js:1` | The clips library calls the bridge's `getContents` method. |
| `main.min.js:759` | Main handles requests for library reads, imports, trimming, thumbnails, and trash. It forwards recorder notifications and requests to a WebSocket handler. |
| `overlay.min.js` | Separate overlay source. REA parsed it in the focused UI pass. |

REA found literal IPC operations in the preload. Direct reading of main confirmed the handlers. The selected renderer bundle calls a wrapper, so a search limited to direct Electron calls would miss that part of the path.

## Library and playback

The SQLite initializer opens a per-account `medal-<userId>.db` or `medal-guest.db` under the session data directory. It sets up WAL and applies migrations. The code defines `contents`, `key_values`, `deleted_contents`, and `content_counts`, and maintains counts with triggers. `main.min.js:8` holds the initializer and table definitions. The insert routine at `:178` stores content fields and JSONB metadata.

Imported files and recorder clip events both enter the main-process library insertion routine. For session-type clip events, the event handler updates session state and emits a session change notification. The event handler is in `main.min.js:329`. `chunks/renderer-LibrarySessions.js:1` shows a separate library view gated by a feature flag.

Local playback uses main-process file handling. `main.min.js:734` registers a seekable file stream with HTTP 206 responses for supported byte ranges. The same section defines a separate `medal-fs:` stream path.

Soft delete moves eligible content into the deleted-content store. Restore clears tombstones for successfully restored entries. Purge clears deleted records and performs media cleanup. These paths are visible in `main.min.js:151` and `:307`.

## Import and media jobs

| Job | Shipped behavior | Locator |
| --- | --- | --- |
| Import | Probes selected or supplied files, checks supported formats, and handles recognized duplicates. Compatible MP4 can be linked or copied. Compatible non-MP4 can be remuxed. Incompatible streams can be re-encoded. The import path verifies output and checks duration when the source provides it. Signed-in imports can attempt remote creation. | `main.min.js:9`, `:178`, `:759` |
| Quick trim | Writes into the clip folder's `Edits` directory. Copies the video stream. Unchanged audio can pass through. Track-level gain or mute can trigger AAC encoding, and an `All Audio` mix can be rebuilt while preserving individual tracks. The code probes the result before optional source deletion. | `main.min.js:13`, `:759` |
| Thumbnail | Reuses a JPEG keyed by the clip basename or extracts the first frame with FFmpeg. It fits the image within 640 × 480 while preserving aspect ratio. | `main.min.js:13–14`, `:759` |
| Filmstrip | Samples ten frames from 0% through 90% and assembles a horizontal strip with 108-pixel-high tiles. The library stores the derived path. | `main.min.js:13–14`, `:178`, `:759` |
| Timeline editor | A separate renderer chunk exposes Rendley timeline and project operations including import, serialization, save, render, cancellation, and cleanup. | `chunks/renderer-VideoEditor.2.js:8` |

The clip workflow establishes where media is inserted, streamed, edited, and removed. Static analysis leaves frame-accurate trim behavior, the active editor effects, runtime feature flags, and remote publishing behavior unresolved.

## Interfaces for an original client

A recorder adapter can publish normalized status and completed media. The library store can own insertion, listing, changes, trash, and restore. Media jobs can operate on local media IDs and publish outputs after probing succeeds. Keep fast stream-copy trim and frame-accurate trim as distinct operations so callers choose the timing guarantee they need.
