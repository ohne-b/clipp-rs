"""Verify moving hover previews without placing the user's mouse over the dashboard."""
import argparse
import ctypes as c
import json
from pathlib import Path
import shutil
import tempfile

from ctypes import wintypes as w
from qa.private_desktop import finish, private_desktop, spawn_private
from qa.scoped_engine import ScopedEngine, wait
from qa.windows import u
from winmetrics import processes


def verify(bin_dir, test_exe, videos):
    lab = ScopedEngine(bin_dir)
    lab.env["SLINT_SCALE_FACTOR"] = "1"
    try:
        lab.root.mkdir(parents=True)
        (lab.root / "settings.json").write_text(json.dumps({
            "save_hotkey": "", "session_hotkey": "", "bookmark_hotkey": "", "screenshot_hotkey": "",
        }), encoding="utf-8")
        with tempfile.TemporaryDirectory() as stage, private_desktop(lab.scope) as (desktop, _):
            stage = Path(stage)
            runner = Path(shutil.copy2(test_exe, stage / "hover-test.exe"))
            # Use exactly the media binaries shipped with this build.
            shutil.copytree(lab.bin / "media", stage / "media")
            engine = spawn_private(desktop, [lab.bin / "clipp-engine.exe", "--background"], env=lab.env)
            tray = None
            try:
                wait(lambda: lab.cmd("status")["pid"] == engine.pid)
                tray = u.FindWindowW("ClippRS.Tray." + lab.scope, None)
                owner = w.DWORD()
                assert tray and u.GetWindowThreadProcessId(tray, c.byref(owner)) and owner.value == engine.pid
                for path in videos:
                    lab.cmd("import", path=str(path.resolve()))
                wait(lambda: lab.ready_clips(2))
                args = [runner, "app::previews::tests::hover_two_cards_and_leave", "--exact", "--ignored"]
                for crash in (False, True):
                    dashboard = spawn_private(desktop, args, env=lab.env)
                    try:
                        def decoders():
                            return {pid for pid, (parent, name) in processes().items()
                                    if parent == dashboard.pid and name == "ffmpeg.exe"}
                        active = wait(decoders, 18)
                        assert len(active) == 1
                        if crash:
                            from qa.private_desktop import k
                            assert k.TerminateProcess(dashboard.process, 9)
                    finally:
                        code = finish(dashboard, 22, kill=True)
                    assert code == (9 if crash else 0), (crash, code)
                    wait(lambda: active.isdisjoint(processes()), 5)
                    assert lab.cmd("status")["pid"] == engine.pid
                    print("Forced dashboard exit reaped the decoder" if crash else
                          "Moving frames, card switch and pointer exit passed")
            finally:
                if tray:
                    u.PostMessageW(tray, 0x111, 4, 0)
                assert finish(engine, 5, kill=True) == 0
    finally:
        lab.clean()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--test-exe", type=Path, required=True,
                        help="clipp_dashboard test executable from cargo test -p clipp-dashboard --release --no-run")
    parser.add_argument("--fixtures", type=Path, nargs=2, required=True, help="two distinct moving video files")
    args = parser.parse_args()
    verify(args.bin, args.test_exe, args.fixtures)
