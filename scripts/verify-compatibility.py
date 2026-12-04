"""Open an existing portable build's library with its replacement on an inactive Windows desktop."""

import argparse
from contextlib import contextmanager
import json
from pathlib import Path
from statistics import median
import tempfile
import time

from qa.private_desktop import finish, private_desktop, spawn_private
from qa.scoped_engine import ScopedEngine, sha, wait
from qa.windows import u, window
from winmetrics import Counters, processes


@contextmanager
def engine(desktop, folder, lab):
    process = spawn_private(
        desktop, [folder / "clipp-engine.exe", "--background"], env=lab.env
    )
    tray = None
    try:
        wait(lambda: lab.cmd("status")["pid"] == process.pid)
        tray = wait(lambda: u.FindWindowW("ClippRS.Tray." + lab.scope, None))
        yield process.pid
    finally:
        if tray:
            u.PostMessageW(tray, 0x111, 4, 0)
        if finish(process, 15, kill=True) != 0:
            raise RuntimeError("Engine did not exit cleanly")


@contextmanager
def dashboard(desktop, folder, lab, clip=None):
    command = [folder / "clipp-dashboard.exe"]
    if clip:
        command.extend(["--play", clip])
    process = spawn_private(desktop, command, env=lab.env)
    hwnd = None
    try:
        hwnd = wait(
            lambda: window(process.pid, marker="ClippRS.Dashboard." + lab.scope)
        )
        if clip:
            wait(lambda: (u.GetPropW(hwnd, "ClippRS.PlaybackMilliseconds") or 0) > 250)
        yield process.pid
    finally:
        if hwnd:
            u.PostMessageW(hwnd, 0x10, 0, 0)
        if finish(process, 8, kill=True) != 0:
            raise RuntimeError("Dashboard did not exit cleanly")


def snapshot(lab, ids):
    result = {}
    for clip_id in ids:
        clip = lab.cmd("detail", id=clip_id)
        result[clip_id] = {
            field: clip[field]
            for field in (
                "title",
                "kind",
                "created_ms",
                "duration_ms",
                "bytes",
                "trashed",
                "bookmarks_ms",
            )
        }
        result[clip_id].update(
            video_sha256=sha(clip["path"]), thumbnail_sha256=sha(clip["thumbnail"])
        )
    return result


def memory_samples(pids):
    counters = Counters()
    try:
        samples = []
        for _ in range(10):
            time.sleep(1)
            sample = {}
            for name, pid in pids.items():
                rows = counters.sample(pid)
                sample[name] = next(
                    row["private_ws_mib"] for row in rows if row["pid"] == pid
                )
            samples.append(sample)
        return {
            "samples_mib": samples,
            "median_total_mib": median(sum(sample.values()) for sample in samples),
        }
    finally:
        counters.close()


def run(before, after, fixtures):
    lab = ScopedEngine(before)
    binaries = ("clipp-engine.exe", "clipp-dashboard.exe")
    result = {
        build: {name: sha(folder / name) for name in binaries}
        for build, folder in (("before", before), ("after", after))
    }
    try:
        lab.root.mkdir(parents=True)
        (lab.root / "settings.json").write_text(json.dumps({
            "save_hotkey": "", "session_hotkey": "", "bookmark_hotkey": "",
        }), encoding="utf-8")
        with private_desktop(lab.scope) as (desktop, _tray):
            with engine(desktop, before, lab) as original:
                settings = lab.cmd("status")["settings"]
                settings.update(
                    replay_seconds=17, fps=30, desktop_audio="", microphone=""
                )
                lab.cmd("configure", settings=settings)
                for path in fixtures:
                    lab.cmd("import", path=str(path))
                clips = wait(lambda: lab.ready_clips(len(fixtures)), 60)
                by_duration = sorted(clips, key=lambda clip: clip["duration_ms"])
                playable = by_duration[-1]["id"]
                discarded = by_duration[0]["id"]
                lab.cmd("trash", id=discarded)
                wait(lambda: lab.cmd("detail", id=discarded)["trashed"])
                ids = [clip["id"] for clip in clips]
                previous = snapshot(lab, ids)
                with dashboard(desktop, after, lab, playable):
                    assert lab.cmd("status")["pid"] == original
                result["new_dashboard_played_from_previous_engine"] = True

            with engine(desktop, after, lab) as current:
                status = lab.cmd("status")
                assert settings == status["settings"]
                if "recording_options" in status:
                    options = dict(status["recording_options"], system_volume=36, mic_volume=75,
                                   mono_mic=True, capture_cursor=False)
                    lab.cmd("configure", settings=dict(settings, recording_options=options))
                    lab.cmd("configure", settings=settings)
                    assert lab.cmd("status")["recording_options"] == options
                    result["legacy_configure_preserved_recording_options"] = True
                assert previous == snapshot(lab, ids)
                assert [clip["id"] for clip in lab.clips(trashed=True)] == [discarded]
                result["preserved"] = {
                    "clips": previous,
                    "replay_seconds": settings["replay_seconds"],
                }
                with dashboard(desktop, before, lab, playable):
                    assert lab.cmd("status")["pid"] == current
                result["previous_dashboard_played_from_new_engine"] = True

                lab.cmd("restore", id=discarded)
                wait(lambda: not lab.cmd("detail", id=discarded)["trashed"])
                with tempfile.TemporaryDirectory() as output:
                    exported = Path(output) / "restored.mp4"
                    lab.cmd("export", id=discarded, path=str(exported))
                    wait(
                        lambda: (
                            exported.is_file()
                            and exported.stat().st_size == previous[discarded]["bytes"]
                        )
                    )
                    assert sha(exported) == previous[discarded]["video_sha256"]
                result["restored_export_matches_library_file"] = True

                with dashboard(desktop, after, lab) as ui_pid:
                    opened = memory_samples({"engine": current, "dashboard": ui_pid})
                assert ui_pid not in processes()
                closed = memory_samples({"engine": current})
                assert lab.cmd("status")["pid"] == current
                result["memory"] = {
                    "metric": "Median combined private working set in MiB, 10 samples one second apart per state",
                    "workload": f"Capture off, {len(clips)} local clips, private Windows desktop",
                    "dashboard_open": opened,
                    "dashboard_closed": closed,
                }
            result["passed"] = True
        return result
    finally:
        lab.clean()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", required=True, type=Path)
    parser.add_argument("--after", required=True, type=Path)
    parser.add_argument("--fixtures", type=Path, nargs=3, required=True, metavar="MP4")
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    fixtures = [path.resolve(strict=True) for path in args.fixtures]
    if len(set(map(sha, fixtures))) != len(fixtures):
        parser.error("Choose three different videos")
    report = run(
        args.before.resolve(strict=True), args.after.resolve(strict=True), fixtures
    )
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Compatibility checks passed. Results: {args.report}")
