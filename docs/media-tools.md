# Capture implementation and media tools

[Linux capture](architecture.md#linux) uses system FFmpeg and ffprobe from the
same absolute directory on `PATH`. Playback and PipeWire capture use GStreamer.
See the [Linux guide](linux.md) for runtime packages.

## Windows media tools

clipp-rs runs its frame clock in a private worker mode of the same engine executable. It loads the local clipp-media.dll adapter and shared FFmpeg libraries only inside the capture worker. File probing and export use the independent FFmpeg command-line tools. Each portable build places `media/ffmpeg.exe`, `media/ffprobe.exe` and the upstream `media/LICENSE` beside the engine. A source build also checks `target/media` in the checkout.

## Reproduce the media payload

Run this from the repository root in PowerShell.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-media.ps1
target/media/ffmpeg.exe -version
```

The script pins Gyan Doshi's **FFmpeg 9.1 full shared build** for Windows x64
(`--enable-gpl --enable-version3`). The package includes the GPLv3 license.

1. Verify the archive SHA-256 before extraction and each installed file afterward.
2. Extract headers and import libraries to `target/media/sdk`.
3. Compile `apps/engine/src/capture/windows/media.c` with Visual Studio Build Tools.
   Portable builds need only the resulting DLL and packaged runtime files.

[Binary release](https://github.com/GyanD/codexffmpeg/releases/tag/9.1) · [FFmpeg source](https://github.com/FFmpeg/FFmpeg/tree/n9.1) · [Upstream build information](https://www.gyan.dev/ffmpeg/builds/)

| File | SHA-256 |
|---|---|
| ffmpeg-9.1-full_build-shared.7z | `6bc6f09cd4379ed914489728044c1e0115861a9d47f7a1c07d71b8bec02708d7` |
| ffmpeg.exe | `d412d9e0370b8555f4a706442108761c11d9c874ab2881f35b27e653fd1c607e` |
| ffprobe.exe | `c7732950f4a99f15e42e076a5490d5e0a2874c0648ee4ab95336cd378c03f86f` |
| LICENSE | `8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903` |

## Video and audio

| Capture target | Source |
| --- | --- |
| Windows 10 display | `ddagrab` via DXGI Desktop Duplication. Match HMONITOR to adapter and output, then recheck before screenshot publication or encoder startup. Fit native textures during NV12 conversion. Rotated displays and software conversion use software filters. Resize HDR after PQ conversion. |
| Windows 11 display, any window or game | [FFmpeg gfxcapture](https://ffmpeg.org/ffmpeg-filters.html#gfxcapture) takes HMONITOR or HWND. [Windows Graphics Capture](https://learn.microsoft.com/en-us/windows/uwp/audio-video-camera/screen-capture) supplies D3D11 textures. GPU scaling preserves aspect ratio. |

For WGC, request up to twice the output rate. Keep five pending surfaces plus
the current image. Choose the closest presentation timestamp with at most
40 ms scheduling delay. Repeat the last image for still or occluded windows
until another arrives or the window closes.

After a delay, the worker can skip up to two overdue repeats per encoded
frame without changing the video clock or skipping audio. It keeps the first
and last frames of each second so replay segments start on keyframes and
fragmented MP4 preserves the full duration of each segment.

### Encoding

Automatic tries NVENC, AMF and QSV before libx264, libx265 or libaom-av1
for the selected codec. Manual selection reports failures directly. Quality
and Performance both keep one-second keyframe intervals. Driver support and
protected content can limit capture.

- **SDR** keeps premultiplied RGB for translucent windows and the sRGB transfer
  characteristic. D3D11 converts full-range RGB to limited-range BT.709 NV12.
  NVENC and AMF use textures on the same GPU vendor. Across vendors the worker
  downloads the selected NV12 frame. If GPU conversion or startup fails, retry
  the encoder with CPU conversion. QSV and software use CPU conversion directly.
- **10-bit HDR** uses F16C to unpack linear FP16 scRGB to planar float RGB.
  Preserve values above 1.0 for highlights. zscale converts linear BT.709 to
  BT.2020 PQ at 80 nits per scRGB unit. Software uses 10-bit planar YUV and
  hardware uses P010.

After building the adapter, check the decoded brightness ramp with
`cargo test --locked -p clipp-engine hdr_preserves_highlights -- --ignored`.

### Audio clock

[WASAPI loopback](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording)
and microphone capture use shared mode. Exclusive, protected or disconnected
devices can block recording. Take the first two channels and duplicate mono.

1. Allow 80 ms for delivery. Align audio to the video origin, resample to
   48 kHz, correct clock drift gradually and fill gaps with silence.
2. Optional nnnoiseless filtering runs on 480-sample microphone blocks before
   gain and mixing. Compensate its one-block delay within the delivery buffer.
3. Write the stereo mix and optional isolated system/application and microphone
   tracks at 160, 256 or 320 kbps per AAC track. Pad the final partial block.
   Disabling both sources produces video only.

## Replay and recovery

Segments start on keyframes each second. H.264 uses MPEG-TS. HEVC and AV1
use fragmented MP4 with a shared `init.mp4` pinned before each save.
Keep the requested interval, one preceding complete GOP and the active segment.
Starting at the preceding keyframe adds up to one second before a warm clip.
During warm-up only available footage can be saved.

| Limit | Behavior |
| --- | --- |
| 8 export jobs | Count pending, active and failed jobs together |
| 4,096 bookmarks | Per session, including while replay exports run |
| Video trails real time or audio trails video by over 2 seconds for 500 ms | Stop capture and report which stream fell behind |
| No frame progress for 3 seconds | Terminate the stalled worker, preserve completed segments and report an error |
| Free space | Require 256 MiB at startup. Check every two seconds and stop below the 192 MiB threshold. Remux needs room for a second copy plus 32 MiB. |

**Save.** Record the intent on disk. Hard-link completed segments before
pruning, falling back to copy and rename. One worker remuxes continuous
timestamps to MP4 with stream copy, checks the codec and verifies duration
with ffprobe. Publish `Session-<id>.bookmarks.json` before the MP4.

**Restart.** Windows job objects stop child encoders on exit. Recover requested
exports and sessions through the last complete segment. The unfinished GOP
can be lost. Unsaved replay history expires. Failed exports keep their intent
and segments for retry on the next launch.
