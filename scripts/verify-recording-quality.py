"""Measure color, motion, audio continuity and sync in a saved replay and session."""
import argparse
import array
import json
import math
from pathlib import Path
import shutil
import statistics
import subprocess as sp
import sys
import time

from qa.recording_signal import SWATCHES, run as signal_window
from qa.scoped_engine import REPO, ScopedEngine, sha, wait
from qa.windows import NO_WINDOW, window


def audio_metrics(samples, start, flashes):
    def levels(frequency):
        angles = [2 * math.pi * frequency * i / 16000 for i in range(160)]
        cosine = list(map(math.cos, angles))
        sine = list(map(math.sin, angles))
        result = []
        for i in range(0, len(samples) - 159, 160):
            block = samples[i:i + 160]
            real = sum(x * y for x, y in zip(block, cosine))
            imag = sum(x * y for x, y in zip(block, sine))
            result.append(math.hypot(real, imag) / 160)
        return result

    pilot = levels(613)[50:-50]
    median = statistics.median(pilot)
    marker = levels(1997)
    threshold = sorted(marker)[int(0.9 * len(marker))] / 2
    tones = [start + i / 100 for i in range(1, len(marker)) if marker[i] > threshold >= marker[i - 1]]
    offsets = []
    for flash in flashes[1:-1]:
        if not tones:
            break
        closest = min(tones, key=lambda value: abs(value - flash))
        offsets.append(round((closest - flash) * 1000))
        tones.remove(closest)
    return dict(pilot_level=round(median, 2), missing_10ms_bins=sum(v < median / 4 for v in pilot),
                audio_minus_video_ms=offsets, expected_markers=len(flashes[1:-1]))


def measure(tools, path, fps, audio, layered=False):
    def probe(*args):
        return json.loads(sp.check_output([tools / "ffprobe.exe", "-v", "error", *args, "-of", "json", path]))

    def decode(*args):
        return sp.check_output([tools / "ffmpeg.exe", "-v", "error", "-xerror", "-i", path, *args, "-"])

    streams = probe("-show_entries", "stream=codec_type,codec_name,start_time,color_range,color_primaries,color_transfer,color_space")["streams"]
    assert [s["codec_name"] for s in streams] == (["h264", "aac"] if audio else ["h264"])
    packets = probe("-select_streams", "v:0", "-show_entries", "packet=pts_time")["packets"]
    pts = [float(p["pts_time"]) for p in packets]
    # Convert at native resolution before sampling so 4:2:0 chroma from adjacent swatches stays separate.
    # The narrower layered window occupies 64 of 80 columns. Each source swatch spans four columns.
    width, step = (80, 4) if layered else (16, 1)
    raw = decode("-an", "-vf", f"format=rgb24,scale={width}:8:flags=neighbor", "-fps_mode", "passthrough", "-f", "rawvideo")
    stride = width * 8 * 3
    assert len(raw) == len(pts) * stride
    ticks = []
    color_error = edge_error = padding_error = 0
    for frame in range(0, len(raw), stride):
        tick = sum(1 << bit for bit in range(16) if raw[frame + (bit * step + step // 2) * 3] > 128)
        ticks.append(tick)
        colors = SWATCHES if tick & 32 else SWATCHES[::-1]
        for row in (3, 4):
            for col, expected in enumerate(colors):
                offset = frame + (row * width + col * step + step // 2) * 3
                target = expected.to_bytes(3, "big")
                if row == 4 and layered:
                    target = [channel // 4 for channel in target]
                color_error = max(color_error, *(abs(a - b) for a, b in zip(raw[offset:offset + 3], target)))
        if layered:
            # Two source pixels either side of the moving transparency boundary.
            off = frame + (5 * width + 31) * 3
            expected = (0, 64) if tick & 32 else (64, 0)
            for value in expected:
                edge_error = max(edge_error, *(abs(a - value) for a in raw[off:off + 3]))
                off += 3
            for row in range(8):
                off = frame + (row * width + 65) * 3
                padding_error = max(padding_error, max(raw[off:off + 15 * 3]))
    # Exclude startup and shutdown when measuring steady-state motion.
    ticks = ticks[fps // 2:-max(1, fps // 4)]
    deltas = [(b - a) % 65536 for a, b in zip(ticks, ticks[1:])]
    gaps = [b - a for a, b in zip(pts, pts[1:])]
    report = dict(frames=len(pts), repeat_percent=round(100 * deltas.count(0) / len(deltas), 2),
                  largest_source_step_ms=round(max(deltas) * 1000 / 120, 2),
                  max_pts_error_ms=round(1000 * max(abs(gap - 1 / fps) for gap in gaps), 3),
                  max_swatch_channel_error=color_error,
                  color={k: v for k, v in streams[0].items() if k.startswith("color_")})
    if layered:
        report.update(max_edge_channel_error=edge_error, max_padding_channel_error=padding_error)
    if audio:
        flash_pixel = (6 * width + 8 * step) * 3
        flashes = [pts[i] for i in range(1, len(pts)) if raw[i * stride + flash_pixel] > 128 >= raw[(i - 1) * stride + flash_pixel]]
        samples = array.array("h")
        samples.frombytes(decode("-vn", "-ac", "1", "-ar", "16000", "-f", "s16le"))
        report.update(audio_metrics(samples, float(streams[1]["start_time"]), flashes))
    return report


def verify(args):
    lab = ScopedEngine(args.bin)
    lab.root.mkdir(parents=True)
    args.out.mkdir(parents=True, exist_ok=True)
    (lab.root / "settings.json").write_text(json.dumps({s + "_hotkey": "" for s in ("save", "session", "bookmark")}))
    try:
        lab.launch()
        endpoint = ""
        if args.endpoint:
            devices = lab.cmd("sources")["desktop_audio"]
            matches = [d["id"] for d in devices if d["id"] not in ("", "default") and args.endpoint.casefold() in d["id"].casefold()]
            if len(matches) != 1:
                raise ValueError(f"Choose one endpoint from {[d['label'] for d in devices[2:]]}")
            endpoint = matches[0]
        fixture_args = [sys.executable, __file__, "--signal", lab.title, endpoint]
        if args.layered:
            fixture_args.append("--layered")
        lab.fixture = sp.Popen(fixture_args, creationflags=NO_WINDOW)
        hwnd = wait(lambda: window(lab.fixture.pid))
        settings = lab.cmd("status")["settings"]
        software = args.encoder == "software"
        fps = 30 if software else 60
        settings.update(target=f"window:{hwnd}", fps=fps, width=640 if software else 1920,
                        height=360 if software else 1080, encoder=args.encoder, desktop_audio=endpoint,
                        microphone="", replay_enabled=True, replay_seconds=5)
        lab.cmd("configure", settings=settings)
        lab.cmd("start_session")
        time.sleep(args.seconds)
        lab.cmd("save", seconds=5)
        time.sleep(1)
        lab.cmd("stop_session")
        capture = lab.cmd("status")["capture"]
        if args.encoder != "auto":
            assert capture["encoder"] == args.encoder, capture
        settings["replay_enabled"] = False
        lab.cmd("configure", settings=settings)
        tools = lab.bin / "media"
        if not tools.exists():
            tools = REPO / "tools/media"
        report = dict(encoder=capture["encoder"], fps=fps, endpoint=endpoint, layered=args.layered,
                      engine_sha256=sha(lab.bin / "clipp-engine.exe"), adapter_sha256=sha(tools / "clipp-media.dll"))
        for kind in ("clip", "session"):
            path = args.out / (kind + ".mp4")
            shutil.copyfile(lab.new_clip(kind, set())["path"], path)
            report[kind] = measure(tools, path, fps, bool(endpoint), args.layered)
        (args.out / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
        print(json.dumps(report, indent=2))
        for kind, seconds in (("clip", 5), ("session", args.seconds + 1)):
            result = report[kind]
            assert abs(result["frames"] / fps - seconds) <= 1.1, result
            assert result["max_swatch_channel_error"] <= 8, result
            if args.layered:
                assert result["max_edge_channel_error"] <= 8 and result["max_padding_channel_error"] <= 8, result
            color = result["color"]
            assert color.get("color_space") == "bt709", color
            assert (color.get("color_range"), color.get("color_primaries"), color.get("color_transfer")) == (
                "tv", "bt709", "iec61966-2-1"), color
            assert result["repeat_percent"] < 5 and result["largest_source_step_ms"] < 150, result
            assert result["max_pts_error_ms"] < 0.1, result
            if endpoint:
                offsets = result["audio_minus_video_ms"]
                assert result["pilot_level"] > 5 and result["missing_10ms_bins"] == 0, result
                assert len(offsets) == result["expected_markers"] and len(offsets) >= 2, result
                assert max(map(abs, offsets)) <= 100, result
    finally:
        lab.clean()


if __name__ == "__main__":
    if sys.argv[1:2] == ["--signal"]:
        signal_window(sys.argv[2], sys.argv[3], "--layered" in sys.argv[4:])
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--bin", type=Path, default=REPO / "dist/clipp-rs")
        parser.add_argument("--endpoint", help="unique part of the test playback device name; omit for video only")
        parser.add_argument("--encoder", choices=("auto", "nvenc", "amf", "qsv", "software"), default="auto")
        parser.add_argument("--layered", action="store_true", help="include a per-pixel translucent swatch row")
        parser.add_argument("--seconds", type=int, default=12)
        parser.add_argument("--out", type=Path, required=True, help="new directory for synthetic recordings and results")
        args = parser.parse_args()
        if not 6 <= args.seconds <= 300 or args.out.exists():
            parser.error("Choose 6–300 seconds and an unused output directory.")
        verify(args)
