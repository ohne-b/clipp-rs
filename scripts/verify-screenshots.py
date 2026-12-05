"""Verify Windows Graphics Capture against an owned, non-activating fixture window."""
import argparse
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import struct
import subprocess as sp
import sys

from qa.private_desktop import k
from qa.scoped_engine import REPO, ScopedEngine, sha, wait
from qa.windows import NO_WINDOW, u

WIDTH, HEIGHT = 641, 359
gdi = c.WinDLL("gdi32", use_last_error=True)
gdi.CreateSolidBrush.argtypes = [w.DWORD]
gdi.CreateSolidBrush.restype = w.HBRUSH
gdi.DeleteObject.argtypes = [w.HANDLE]
u.GetDC.argtypes = [w.HWND]
u.GetDC.restype = w.HDC
u.ReleaseDC.argtypes = [w.HWND, w.HDC]
u.FillRect.argtypes = [w.HDC, c.POINTER(w.RECT), w.HBRUSH]
u.ShowWindow.argtypes = [w.HWND, c.c_int]
u.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
u.UpdateWindow.argtypes = u.DestroyWindow.argtypes = [w.HWND]


@contextmanager
def fixture(title):
    hwnd = u.CreateWindowExW(0x08000080, "Static", title, 0x80000000,
                             20, 20, WIDTH, HEIGHT, None, None, k.GetModuleHandleW(None), None)
    if not hwnd:
        raise c.WinError(c.get_last_error())
    try:
        # SW_SHOWNOACTIVATE, then HWND_BOTTOM with SWP_NOSIZE|SWP_NOMOVE|SWP_NOACTIVATE.
        u.ShowWindow(hwnd, 4)
        assert u.SetWindowPos(hwnd, 1, 0, 0, 0, 0, 0x0013)
        u.UpdateWindow(hwnd)
        dc = u.GetDC(hwnd)
        try:
            for rect, color in [(w.RECT(0, 0, WIDTH, HEIGHT), 0x3648C8),
                                (w.RECT(60, 50, 260, 200), 0xC78520)]:
                brush = gdi.CreateSolidBrush(color)
                try:
                    assert brush and u.FillRect(dc, c.byref(rect), brush)
                finally:
                    gdi.DeleteObject(brush)
        finally:
            u.ReleaseDC(hwnd, dc)
        owner = w.DWORD()
        assert u.GetWindowThreadProcessId(hwnd, c.byref(owner)) and owner.value == os.getpid()
        yield hwnd
    finally:
        u.DestroyWindow(hwnd)


def verify(bin_dir, recording, output):
    lab = ScopedEngine(bin_dir)
    lab.root.mkdir(parents=True)
    # Do not claim any desktop shortcuts in this scope.
    (lab.root / "settings.json").write_text(json.dumps(dict(target="window:0", **{
        f"{action}_hotkey": "" for action in ("save", "session", "bookmark", "screenshot")
    })))
    (lab.root / "custom-games.json").write_text(json.dumps({sys.executable: "Screenshot QA"}))

    def browse(kind, trashed=False):
        return lab.cmd("browse", kind=kind, trashed=trashed, offset=0, limit=24,
                       query="", oldest_first=False)["clips"]

    def screenshot():
        message = w.MSG()
        while u.PeekMessageW(c.byref(message), None, 0, 0, 1):
            u.TranslateMessage(c.byref(message))
            u.DispatchMessageW(c.byref(message))
        found = browse("screenshot")
        status = lab.cmd("status")
        if not found and status["jobs"] == 0 and "error" in status["last_event"].lower():
            raise RuntimeError(status["last_event"])
        return found and found[0]

    try:
        lab.launch()
        legacy = lab.cmd("status")
        assert "screenshot_hotkey" not in legacy["settings"]
        assert legacy["screenshot_hotkey"] == ""
        lab.cmd("import", path=str(recording.resolve()))
        before = wait(lambda: lab.ready_clips(1))[0]
        before_hash = sha(before["path"])

        with fixture(lab.title) as hwnd:
            lab.cmd("configure", settings=dict(legacy["settings"], target=f"window:{hwnd}"))
            lab.cmd("screenshot")
            item = wait(screenshot, 12)
            settings = lab.cmd("status")["settings"]
            lab.cmd("configure", settings=dict(settings, replay_enabled=True, desktop_audio="", microphone="",
                                               encoder="software", fps=24, width=640, height=360))
        wait(lambda: not lab.cmd("status")["capture"]["active"])
        status = lab.cmd("status")
        assert status["settings"]["replay_enabled"]
        # Both shortcut strings disable the key; changing the saved spelling claims no desktop input.
        lab.cmd("configure", settings=dict(status["settings"], save_hotkey=" "))
        status = lab.cmd("status")
        assert not status["capture"]["active"] and status["settings"]["save_hotkey"] == " "
        options = dict(status["recording_options"], recording_sounds=True)
        lab.cmd("configure", settings=dict(status["settings"], recording_options=options))
        status = lab.cmd("status")
        assert not status["capture"]["active"] and status["recording_options"]["recording_sounds"]
        lab.cmd("configure", settings=dict(status["settings"], replay_enabled=False))
        assert item["game"] == "Screenshot QA" and Path(item["thumbnail"]).is_file(), item
        assert struct.unpack_from(">II", Path(item["path"]).read_bytes(), 16) == (WIDTH, HEIGHT)
        lab.cmd("export", id=item["id"], path=str(output))
        wait(lambda: output.is_file())
        assert sha(item["path"]) == sha(output)

        ffmpeg = lab.bin / "media/ffmpeg.exe"
        if not ffmpeg.is_file():
            ffmpeg = REPO / "tools/media/ffmpeg.exe"
        pixels = sp.check_output([ffmpeg, "-v", "error", "-i", output, "-f", "rawvideo",
                                  "-pix_fmt", "rgb24", "-"], creationflags=NO_WINDOW)
        for (x, y), color in [((30, 20), bytes([200, 72, 54])), ((110, 75), bytes([32, 133, 199]))]:
            offset = 3 * (y * WIDTH + x)
            assert pixels[offset:offset + 3] == color, (x, y, list(pixels[offset:offset + 3]))

        lab.cmd("trash", id=item["id"])
        wait(lambda: len(browse("all_media", True)) == 1)
        assert not browse("screenshot") and not browse("", True)
        lab.quit()
        lab.launch()
        assert lab.cmd("status")["screenshot_hotkey"] == ""
        lab.cmd("restore", id=item["id"])
        wait(lambda: len(browse("screenshot")) == 1)
        assert sha(item["path"]) == sha(output)
        assert [clip["id"] for clip in browse("")] == [before["id"]]
        assert sha(before["path"]) == before_hash
        print(f"Verified {WIDTH}x{HEIGHT} WGC PNG, two source colors, game metadata, original export, "
              "Trash and restore after restarting the engine, and an unchanged video.")
    finally:
        lab.clean()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--video", type=Path, required=True, help="Local synthetic video fixture")
    parser.add_argument("--out", type=Path, required=True, help="New path for the exported fixture PNG")
    args = parser.parse_args()
    if args.out.exists():
        parser.error("--out must be a new path")
    verify(args.bin, args.video, args.out.resolve())
