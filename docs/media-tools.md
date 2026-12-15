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

Windows 10 display capture uses FFmpeg's `ddagrab` for screenshots, replays and sessions. The engine matches the selected HMONITOR to a DXGI adapter and output, then checks the mapping again before publishing a screenshot or starting the encoder. Desktop Duplication delivers native-size textures. The D3D11 processor fits SDR frames to the recording size during NV12 conversion. Rotated displays and software conversion use software filters. HDR resizing follows the PQ conversion.

For all windows and games, and for Windows 11 displays, the recorder passes the selected HWND or HMONITOR to FFmpeg's `gfxcapture` source. Windows Graphics Capture supplies D3D11 textures. The worker requests captures at up to twice the output rate. It keeps at most five pending surfaces plus the current image and uses WGC presentation timestamps to choose the nearest surface for each output frame. The scheduling delay is at most 40 ms. A static window holds its last image. A stopped or occluded target retains its last delivered image until WGC supplies another or the window closes. The capture source scales the selected area to the requested dimensions on the GPU and preserves its aspect ratio. Automatic tries NVENC, AMF and QSV with the chosen codec. Software fallback uses libx264, libx265 or libaom-av1. Quality and Performance use different encoder presets and retain a one-second keyframe interval. A manually selected encoder reports its own failure.

SDR capture preserves premultiplied RGB for translucent windows and saves the source sRGB transfer characteristic. The D3D11 video processor converts full-range RGB into limited-range BT.709 NV12 before hardware encoding. NVENC and AMF receive GPU textures when capture and encoding use the same GPU vendor. Across vendors the worker downloads the smaller NV12 frame after selecting it for encoding. If GPU conversion or encoder startup fails, the engine retries the same encoder with CPU-converted NV12. QSV and software encoding use the same explicit BT.709 CPU conversion. Hardware encoders emit an IDR keyframe every second so replays can start on a complete segment. Different GPUs and protected content depend on Windows and driver support. [FFmpeg graphics capture](https://ffmpeg.org/ffmpeg-filters.html#gfxcapture) · [Windows capture](https://learn.microsoft.com/en-us/windows/uwp/audio-video-camera/screen-capture)

For 10-bit HDR, the capture source returns linear FP16 scRGB. The adapter unpacks the selected frame into planar float RGB using F16C. The intermediate values can exceed 1.0, so a conversion that clamps them to SDR white loses highlights. FFmpeg's zscale converts BT.709 linear RGB to BT.2020 PQ with 80 nits per scRGB unit. Software receives 10-bit planar YUV and hardware receives P010. Run `cargo test --locked -p clipp-engine hdr_preserves_highlights -- --ignored` after building the media adapter to check the decoded brightness ramp.

Desktop audio uses shared-mode WASAPI loopback on a selected playback endpoint. The microphone uses shared-mode input on a selected capture endpoint. The engine converts each device's channel layout to left/right using the first two channels, duplicating mono. The mixer allows 80 ms for packet delivery. It resamples each endpoint to the 48 kHz recording clock, corrects small clock differences gradually and fills gaps after discontinuities with silence. Audio begins at the video clock origin and the final partial AAC input block is padded on stop. The optional nnnoiseless filter processes 480-sample microphone blocks before gain and mixing. Its one-block delay is compensated inside the existing delivery buffer. With audio enabled, the MP4 contains a stereo mix and can also include isolated application/system and microphone tracks. Each AAC track targets 160, 256 or 320 kbps. Disabling both creates video-only output. Exclusive-mode, protected and disconnected endpoints can prevent capture. [WASAPI loopback](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording)

## Replay and recovery

The encoder publishes a keyframed segment each second. H.264 keeps the original MPEG-TS layout. HEVC and AV1 use fragmented MP4 with a shared init.mp4 that the engine pins before the first fragment of each save. The rolling buffer retains the requested number of seconds plus one preceding complete GOP and the in-flight segment. A save starts at the preceding keyframe and ends at the requested trigger time, so a warm clip can include up to one extra second at its beginning. During warm-up it contains the available footage.

The engine admits up to eight pending, active or failed export jobs. Each session accepts up to 4,096 bookmarks. A worker that stays more than two seconds behind its clock stops capture. The engine terminates a worker that reports no encoded frames for three seconds. Both paths retain completed segments for pending saves and signal a recording error.

An acknowledged replay or session has an on-disk intent. The engine hard-links its completed segments in the same data directory before pruning the rolling buffer. Filesystems without hard-link support use a copy followed by a rename. One background worker remuxes the linked sequence to MP4 with stream copy and checks the video codec against the segment format and verifies duration with ffprobe. Source timestamps are continuous across segments. Sessions can record bookmarks while replay exports run. The engine publishes `Session-<id>.bookmarks.json` before the corresponding MP4.

Windows job objects stop child encoders when the engine exits. Restarting recovers requested exports and open sessions through the last fully published segment. An interrupted, incomplete GOP can be lost. Replay-only history without a save request expires on restart. Capture checks free space at startup and every two seconds, with a 256 MiB start threshold and a 192 MiB stop threshold. Remux checks space for a second copy of the encoded data plus 32 MiB. A failed export keeps its intent and linked segments for retry on the next launch.
