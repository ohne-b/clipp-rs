# Capture implementation and media tools

clipp-rs runs its frame clock in a private worker mode of the same engine executable. It loads the local clipp-media.dll adapter and shared FFmpeg libraries only inside the capture worker. File probing and export use the independent FFmpeg command-line tools. Each portable build places `media/ffmpeg.exe`, `media/ffprobe.exe` and the upstream `media/LICENSE` beside the engine. A source build also checks `target/media` in the checkout.

## Reproduce the media payload

Run this from the repository root in PowerShell.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-media.ps1
target/media/ffmpeg.exe -version
```

The script pins Gyan Doshi's **FFmpeg 9.1 full shared build** for Windows x64. It checks the archive SHA-256 before extraction and each installed file after extraction. The script extracts the public headers and import libraries under `target/media/sdk` and uses Visual Studio Build Tools to compile the small C adapter at `apps/engine/src/capture/media.c`. A portable installation uses the resulting DLL and requires only the packaged runtime files. This build reports `--enable-gpl --enable-version3` and includes the GNU GPL version 3 license text. The release page and source tag identify the independent media dependency. [Binary release](https://github.com/GyanD/codexffmpeg/releases/tag/9.1) · [FFmpeg source](https://github.com/FFmpeg/FFmpeg/tree/n9.1) · [Upstream build information](https://www.gyan.dev/ffmpeg/builds/)

| File | SHA-256 |
|---|---|
| ffmpeg-9.1-full_build-shared.7z | `6bc6f09cd4379ed914489728044c1e0115861a9d47f7a1c07d71b8bec02708d7` |
| ffmpeg.exe | `d412d9e0370b8555f4a706442108761c11d9c874ab2881f35b27e653fd1c607e` |
| ffprobe.exe | `c7732950f4a99f15e42e076a5490d5e0a2874c0648ee4ab95336cd378c03f86f` |
| LICENSE | `8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903` |

## Video and audio

The recorder enumerates top-level windows and monitors. It passes the selected HWND or HMONITOR to FFmpeg's `gfxcapture` source. Windows Graphics Capture supplies D3D11 textures. The worker requests captures at up to twice the output rate. It keeps at most five pending surfaces plus the current image and uses WGC presentation timestamps to choose the nearest surface for each output frame. The scheduling delay is at most 40 ms. A static window holds its last image. A stopped or occluded target retains its last delivered image until WGC supplies another or the window closes. The capture source scales the selected area to the requested dimensions on the GPU and preserves its aspect ratio. Auto mode opens a real stream and tries NVENC, AMF, QSV and finally libx264 according to the result. A manually selected encoder reports its own failure. The SDR capture preserves premultiplied RGB for translucent windows and saves the source sRGB transfer characteristic. The D3D11 video processor converts full-range RGB into limited-range BT.709 NV12 before hardware encoding. NVENC and AMF receive GPU textures when capture and encoding use the same GPU vendor. Across vendors the worker downloads the smaller NV12 frame after selecting it for encoding. If GPU conversion or encoder startup fails, the engine retries the same encoder with CPU-converted NV12. QSV and software encoding use the same explicit BT.709 CPU conversion. Hardware encoders emit an IDR keyframe every second so replays can start on a complete segment. Different GPUs and protected content depend on Windows and driver support. [FFmpeg graphics capture](https://ffmpeg.org/ffmpeg-filters.html#gfxcapture) · [Windows capture](https://learn.microsoft.com/en-us/windows/uwp/audio-video-camera/screen-capture)

Desktop audio uses shared-mode WASAPI loopback on a selected playback endpoint. The microphone uses shared-mode input on a selected capture endpoint. The engine converts each device's channel layout to left/right using the first two channels, duplicating mono. The mixer allows 80 ms for packet delivery. It resamples each endpoint to the 48 kHz recording clock, corrects small clock differences gradually and fills gaps after discontinuities with silence. Audio begins at the video clock origin and the final partial AAC input block is padded on stop. The MP4 contains one AAC stereo mix when either endpoint is enabled. Disabling both creates video-only output. Exclusive-mode, protected and disconnected endpoints can prevent capture. [WASAPI loopback](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording)

## Replay and recovery

The encoder closes a keyframed MPEG-TS segment each second and renames it into the replay spool. The rolling buffer retains the requested number of seconds plus one preceding complete GOP and the in-flight segment. A save starts at the preceding keyframe and ends at the requested trigger time, so a warm clip can include up to one extra second at its beginning. During warm-up it contains the available footage.

The engine admits up to eight pending, active or failed export jobs. Each session accepts up to 4,096 bookmarks. A worker that stays more than two seconds behind its clock stops capture. The engine terminates a worker that reports no encoded frames for three seconds. Both paths retain completed segments for pending saves and signal a recording error.

An acknowledged replay or session has an on-disk intent. The engine hard-links its completed segments in the same data directory before pruning the rolling buffer. Filesystems without hard-link support use a copy followed by a rename. One background worker remuxes the linked sequence to MP4 with stream copy and verifies the H.264 stream and duration with ffprobe. Source timestamps are continuous across segments. Sessions can record bookmarks while replay exports run. The engine publishes `Session-<id>.bookmarks.json` before the corresponding MP4.

Windows job objects stop child encoders when the engine exits. Restarting recovers requested exports and open sessions through the last fully published segment. An interrupted, incomplete GOP can be lost. Replay-only history without a save request expires on restart. Capture checks free space at startup and every two seconds, with a 256 MiB start threshold and a 192 MiB stop threshold. Remux checks space for a second copy of the encoded data plus 32 MiB. A failed export keeps its intent and linked segments for retry on the next launch.
