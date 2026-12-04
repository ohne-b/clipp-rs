# Recorder and capture

The distribution ships a separate recorder executable and managed pipeline assembly. The desktop requests recorder operations through Electron main's WebSocket handler. The managed recorder calls a native media engine for capture and output. File fingerprints and REA run identities are in the [build evidence](../../evidence/build.json).

## Startup and process layout

| Component | Evidence |
| --- | --- |
| `MedalEncoder.exe` | x64 .NET Framework 4.6.2 PE. REA found 19 type definitions, 65 method definitions, and 64 readable CIL bodies. The entry point `MedalEncoder.Program.Main` constructs `MedalRecorderHost` and calls `CreateWindowThread`. |
| `Recorder.Shared.dll` | .NET Framework 4.6.2 assembly with 3,019 type definitions and 17,305 method definitions. A focused REA pass decoded 132 methods and recorded 1,494 call edges from seven selected types. |
| `ScopeSharp.dll` | Managed .NET Standard 2.0 wrapper. REA found 196 native import declarations for the `scope` module, including file writers and separate audio and video buffers. |
| `scope.dll` | x64 native Scope media engine. Its PE export table contains all 196 names declared by the managed wrapper. |
| `ffmpeg7.exe` and ffprobe binaries | Packaged media tools. The desktop's trim and preview paths call FFmpeg. |

The PE import table for `scope.dll` names Direct3D 11, DXGI, the bundled DirectShow capture library, and FFmpeg codec and format libraries. The export-name comparison verifies the binary interface. It does not exercise the native functions or establish their behavior.

The following paths are static call relationships in `Recorder.Shared.dll`. Branches and runtime scheduling determine which calls execute.

## Rolling clips

1. `MedalEncoder.RecordingSessionManager.CreateSession` subscribes to session start, stop, failure, and disposal events.
2. `MedalEncoder.Recording.OutputModes.ClipOutput.ConfigurePipelineOutput` sets the buffer duration and prepares disk buffering when needed. `AddTo` creates separate video and audio buffers in memory or on disk and connects them as capture sinks.
3. `ClipOutput.Clip` checks recording integrity and whether the requested window remains buffered. The clip length also depends on the recording target.
4. `ClipOutput.SaveClip` calls `SaveVideoFile`. The latter resolves the container from the output filename and calls a native export path, with a timestamped export path available. `AnalyzeClip` probes the resulting media.
5. The clip output type has a desktop notification method. Desktop main handles recorder clip events and commits clips into the library. See [desktop and library](desktop.md).

## Full-session recording

`MedalEncoder.Recording.OutputModes.FullSessionOutput.AddTo` creates a muxer, registers video and audio streams, and connects packet queues and a file writer to the capture pipeline. `OnStarted` attaches a session capture buffer. `OnStopping` detaches it, builds and probes the export, enriches metadata, and includes a call to send a session export event. The separate `Bookmark` method records a bookmark and signals that it was saved.

## Capture and format vocabulary

The recorder assembly has separate classes for screen, window, and OS API capture. The managed Scope wrapper names auto-selection, BitBlt, DXGI, NvFBC, and WinRT options for screen and window capture. It also names H.264, H.265, VP9, and AV1 video, and AAC, MP3, Opus, and PCM audio. These identifiers establish choices represented by the wrapper. Availability, compatibility, defaults, and fallback order depend on configuration and hardware.

The supplied native capture and game-integration components are accounted for in the [Windows build](windows-build.md). Their internal algorithms, capture timing, and hardware-specific outcomes remain open.

## Interfaces for an original recorder

Model rolling clips as a bounded buffer with a range check before export. Model a full session as its own output that owns stream setup, finalization, and bookmarks. Emit a completed file and its metadata only after the output can be probed. That contract lets the desktop library handle completed clips without depending on the capture backend.

## Instant screenshots

Medal's February 26, 2025 changelog names **F7** as the default instant screenshot
shortcut and lists screenshots alongside clips and sessions in its library.
[Medal changelog](https://medal.tv/blog/posts/medal-changelog-updates-2025)
