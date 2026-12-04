# Capture and local library workflows

The supplied Medal desktop build is 2648.673.1 and the recorder build is 2648.3842.1. The routes below combine static REA analysis with direct reads at the recorded archive locations. The reference package stayed unmodified and was read without launching its executables. [Workflow evidence](../../evidence/workflows.json) · [Build evidence](../../evidence/build.json)

| Workflow | Verified in the shipped artifacts | Inferred or unknown |
| --- | --- | --- |
| Capture mode | `renderer-RecorderModes.js:1` reads and writes `RecordingEnabled` and `FullSessionMode` together for manual capture, full-session recording, and disabled capture. The managed `ClipOutput` and `FullSessionOutput` types establish separate rolling export and session writer paths. | The UI settings are consistent with those output paths. The selected JavaScript analysis leaves the full settings propagation chain unresolved. |
| Capture target and quality | `renderer-ScreenRecording.js:1` matches `MonitorDeviceName` against the active display list. `main.min.js:759` forwards `activeDisplays` to the recorder request handler and records returned screenshot paths for the client. `main.min.js:625` contains a separate process-target handler. `renderer-Quality.js:1` reads resolution, frame rate, bitrate, encoder, selected GPU, and available GPU codecs. | Target and encoder fallback order under real hardware and device changes remains unknown. |
| Capture hotkeys | `renderer-CaptureHotkeys.js:1` exposes the capture shortcut list. `renderer-hotkeyConstants.js:1` distinguishes duration-bearing clip actions, bookmark actions, and segment toggles. `renderer-constants.3.js:1` reads and updates the persisted `Hotkeys` setting and has per-game updates. The managed full-session bookmark method records and signals a bookmark. | The complete mapping from a physical input event to each recorder action and the low-level Windows registration strategy remain unknown. |
| Audio selection and microphone check | `renderer-useAvailableAudioDevices.js:1` periodically requests `availableAudioDevices` and `audioProcesses` and writes audio mode and selected device settings. `preload.min.js:1` bridges the request, and `main.min.js:759` forwards it to the recorder WebSocket handler. `renderer-Audio.js:1` sends `micTesting` notifications and plays the returned test audio. The main handler reads the resulting `mic_test.wav` under the user's Music folder. The audio settings expose separate tracks. | The request handlers and device IDs indicate recorder-owned enumeration. Exact Windows audio API selection, process filters, and channel mixing rules remain unknown. |
| Storage | `renderer-PcStorage.js:1` measures the current and proposed clip folders, checks write access, and calls `moveContents`. `preload.min.js:1` passes that request to main, whose handler validates the destination before invoking the move helper at `main.min.js:307`. The client tracks the capture folder's volume ID at `main.min.js:11`, shows a fallback folder if a drive is unavailable, and exposes a storage limit and cleanup controls. Main has a separate cleanup selection path at `main.min.js:727`. | Reconnection timing and cleanup ordering across legacy and newer storage settings depend on conditions outside the focused passes. |
| Import and completed capture | `renderer-LibraryBar.js:1` offers MP4, MOV, MKV, and WebM and forwards selected paths through `fileImport`. The preload invokes `contents:fileImport`, and the handler at `main.min.js:759` accepts explicit paths or opens a native picker. Main probes imports and converges them with completed capture in the library insertion layer. | End-to-end behavior for every codec, malformed container, and duplicate case is unverified. |
| Playback, preview, export, and trash | Main serves local byte ranges at `main.min.js:734` and exposes thumbnail, soft delete, restore, purge, and filesystem copy handlers at `main.min.js:759`. The capture-side exports and local video insertion are traced in the recorder and desktop notes. | The generic filesystem copy handler shows a copy capability. The exact menu-to-handler path for exporting an existing original and its file-conflict behavior remain unknown. |

[Desktop details](desktop.md) · [Recorder details](recorder.md)

### Title-bar recording controls

The shipped Windows client's `chunks/renderer-constants-settings.js` lists
short presses of F8 for a 30-second clip, Alt+F7 for the long-recording toggle
and F8 for a bookmark. All three are keyboard bindings. Medal's recording guide
also describes creating a clip and a bookmark together when the bindings match
during a long recording. [Medal recording guide](https://support.medal.tv/support/solutions/articles/48001157618)

The supplied Medal screenshot shows separate controls for saving recent footage, full-session recording and Auto Clip. The archive member `chunks/renderer-AutoClipping.js` (18,423 bytes, SHA-256 `28f24fa4b89856f564f4cb6934d266f2107fb151eda430a05af16c701d3e48b4`) contains the automatic-clipping setting, an event toggle and separate event lists for Minecraft, Roblox, GTA V, Kingdom Come: Deliverance II and Steam achievements. The underlying event detection was not exercised. clipp-rs shows its selected capture source, saved key bindings, clip duration and manual session control in the same row. Its **Replay** switch controls the local rolling buffer. Automatic game-event highlights are unimplemented.

## clipp-rs media storage

The engine owns local media, SQLite metadata, and derived thumbnails. The dashboard reads the active library or Trash using the engine's read connection. A bounded worker runs imports, recording registration, thumbnails, and original-file exports independently of capture. Imports copy compatible MP4 files and normalize supported incompatible files to MP4 with FFmpeg. A SHA-256 fingerprint of the source identifies repeated imports even when the file is renamed or the stored MP4 was transcoded. If the matching clip is in Trash, Restore brings it back. The original source fingerprint for older imports may be unavailable.

The library journals new imports in SQLite before publishing the finished video. Recovery completes staged imports and indexes completed recordings. Export copies the stored video to a user-selected MP4 path and refuses an existing filename.

Trash retains the video, thumbnail, and session bookmarks. Permanent deletion starts from Trash with explicit confirmation and journals the deletion before removing those managed files. An interrupted purge resumes during recovery. Session details read the local bookmark sidecar and show up to 4,096 timestamps within the playable duration.

## Reproduce the REA passes

From the repository root, set `$sample` to the supplied distribution. The resulting evidence bundles go to the temporary directory. The checked-in report retains pass IDs, source hashes and line and column anchors.

```powershell
$sample = Join-Path $env:USERPROFILE 'Downloads/OpenMedal'
$report = Get-Content -LiteralPath evidence/workflows.json -Raw | ConvertFrom-Json
$archive = Join-Path $sample $report.artifact
Get-FileHash -LiteralPath $archive -Algorithm SHA256

foreach ($pass in $report.passes) {
    $sources = foreach ($source in $pass.sourcePaths) { '--source-path'; $source }
    $bundle = Join-Path ([System.IO.Path]::GetTempPath()) "openmedal-workflow-$([guid]::NewGuid()).json"
    npm.cmd exec --yes --package=node@24.22.1 --package=rea-agents@7.0.0 -- rea analyze-javascript-application $archive --integrity-policy record-and-continue @sources --semantic-analysis $pass.semanticAnalysis --detail summary --evidence_output $bundle --filter-output summary.normalized_result.parent_evidence_id,evidence_bundle --json
}
```

The two structure-only passes parsed seven and two selected bundles. The complete semantic pass parsed four selected bundles and retains partial graph coverage. Its conditional Electron loader remained unresolved, so the IPC channel and handler claims come from direct inspection of the packaged preload and main files. Each inspected source matched its ASAR entry digest. REA reported the same three unpacked companion contradictions described in the build notes. [Windows build and integrity notes](windows-build.md)
