"""Verify game detection and Library filters during selected-window recording with replay off.

On an interactive Windows desktop: python scripts/verify-game-library.py --bin target/release
"""
import argparse
from contextlib import contextmanager, ExitStack
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess as sp
import sys
import time

from qa.scoped_engine import REPO, ScopedEngine, wait
from qa.windows import NO_WINDOW, u, window


def fixture_window(title, color):
    screenshot = runpy.run_path(str(Path(__file__).with_name("verify-screenshots.py")))
    with screenshot["fixture"](title) as hwnd:
        gdi = screenshot["gdi"]
        brush = gdi.CreateSolidBrush(color)
        dc = u.GetDC(hwnd)
        try:
            rect = w.RECT(0, 0, screenshot["WIDTH"], screenshot["HEIGHT"])
            msg = w.MSG()
            stop = Path(sys.executable).with_suffix(".stop")
            while not stop.exists():
                while u.PeekMessageW(c.byref(msg), None, 0, 0, 1):
                    u.TranslateMessage(c.byref(msg))
                    u.DispatchMessageW(c.byref(msg))
                assert u.FillRect(dc, c.byref(rect), brush)
                time.sleep(.1)
        finally:
            u.ReleaseDC(hwnd, dc)
            gdi.DeleteObject(brush)


@contextmanager
def game_process(lab, number, name, color):
    title = f"{lab.title} {number}"
    exe = lab.root / str(number) / "Player.exe"
    exe.parent.mkdir()
    shutil.copyfile(Path(sys.base_prefix) / ("python.exe" if number == 1 else "pythonw.exe"), exe)
    if number == 1:
        manifest = {"name": name, "playTasks": [{"isPrimary": True, "path": exe.name}]}
        (exe.parent / "goggame-1.info").write_text(json.dumps(manifest))
    env = dict(lab.env, PYTHONHOME=sys.base_prefix, PATH=sys.base_prefix + os.pathsep + os.environ["PATH"])
    process = sp.Popen([exe, Path(__file__).resolve(), "--fixture", title, str(color)],
                       env=env, creationflags=NO_WINDOW)
    try:
        hwnd = wait(lambda: window(process.pid))
        assert u.FindWindowW("Static", title) == hwnd
        yield title, exe
    finally:
        try:
            exe.with_suffix(".stop").touch()
            process.wait(3)
        except (OSError, sp.TimeoutExpired):
            process.kill()
            process.wait()


def verify_icon(exe, png):
    # Windows provides the reference colors and transparent mask for this executable.
    script = r"""
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Name Native -Namespace QA -MemberDefinition '
  [DllImport("user32.dll", CharSet=CharSet.Unicode)]
  public static extern uint PrivateExtractIcons(string file, int index, int w, int h,
      out IntPtr icon, IntPtr id, uint count, uint flags);'
$h = [IntPtr]::Zero
if ([QA.Native]::PrivateExtractIcons($env:QA_EXE, 0, 48, 48, [ref]$h, [IntPtr]::Zero, 1, 0) -ne 1) {throw 'No PE icon'}
$icon = [Drawing.Icon]::FromHandle($h).ToBitmap()
$png = [Drawing.Bitmap]::new($env:QA_ICON)
if ($png.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid -or $png.Width -ne 48 -or $png.Height -ne 48) {throw 'Expected 48x48 PNG'}
$colors = @{}
for ($y=0; $y -lt 48; $y++) {for ($x=0; $x -lt 48; $x++) {
    $p = $icon.GetPixel($x,$y)
    if ($p.A -eq 0 -and $png.GetPixel($x,$y).A -ne 0) {throw "Lost icon transparency at ($x,$y)"}
    if ($p.A -ne 255) {continue}
    if ($p.ToArgb() -ne $png.GetPixel($x,$y).ToArgb()) {throw "Wrong icon pixel ($x,$y)"}
    $colors[$p.ToArgb()] = 1
}}
if ($colors.Count -lt 2) {throw 'Fixture has no recognizable colored icon'}
"""
    sp.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script], check=True,
           env=dict(os.environ, QA_EXE=str(exe), QA_ICON=str(png)), creationflags=NO_WINDOW)


def verify(bin_dir):
    lab = ScopedEngine(bin_dir)
    settings = dict(target="window:0", replay_enabled=False, desktop_audio="", microphone="",
                    recording_options=dict(capture_cursor=False), encoder="software", fps=15,
                    width=320, height=180, bitrate_kbps=1400, replay_seconds=2)
    settings.update({f"{action}_hotkey": "" for action in ("save", "session", "bookmark", "screenshot")})
    games = [("Orbit Circuit", 0x2840C8), ("Moon Rally", 0x4AB72A)]
    ffmpeg = lab.bin / "media/ffmpeg.exe"
    if not ffmpeg.is_file():
        ffmpeg = REPO / "tools/media/ffmpeg.exe"

    def browse(game="", offset=0, limit=24):
        return lab.cmd("browse", game=game, kind="all_media", trashed=False, offset=offset,
                       limit=limit, query="", oldest_first=False)

    try:
        lab.root.mkdir(parents=True)
        (lab.root / "settings.json").write_text(json.dumps(settings))
        with ExitStack() as stack:
            fixtures = [stack.enter_context(game_process(lab, i, name, color))
                        for i, (name, color) in enumerate(games, 1)]
            lab.launch()
            offers = {item["label"]: item["id"] for item in lab.cmd("sources")["targets"]}
            saved = {}
            for index in (0, 1, 0):
                name, color = games[index]
                title, exe = fixtures[index]
                target = offers[title]
                assert target.startswith("window:")
                lab.cmd("configure", settings=dict(lab.cmd("status")["settings"], target=target))
                if index == 1:
                    assert not lab.cmd("status")["capture"].get("game")
                    lab.cmd("register_game", path=str(exe), name=name)
                wait(lambda: lab.cmd("status")["capture"].get("game") == name)
                idle = lab.cmd("status")
                assert idle["settings"]["target"] == target and not idle["settings"]["replay_enabled"]
                assert not idle["capture"]["active"] and idle["capture"]["game"] == name
                icon = Path(idle["capture"]["game_icon"])
                assert icon.resolve().is_relative_to(lab.root)
                if name not in saved:
                    verify_icon(exe, icon)
                lab.cmd("start_session")
                wait(lambda: lab.cmd("status")["capture"]["buffered_seconds"] >= 2)
                live = lab.cmd("status")
                assert not live["settings"]["replay_enabled"] and live["capture"]["recording"]
                assert (live["capture"]["game"], live["capture"]["game_icon"]) == (name, str(icon))
                lab.cmd("save", seconds=2)
                lab.cmd("stop_session")
                old_ids = set().union(*saved.values())
                clips = wait(lambda: lab.ready_clips(len(old_ids) + 2), 40)
                new = [item for item in clips if item["id"] not in old_ids]
                assert len(new) == 2 and {item["kind"] for item in new} == {"clip", "session"}, new
                for item in new:
                    assert (item["game"], item["game_icon"]) == (name, str(icon)), item
                    pixel = sp.check_output([ffmpeg, "-v", "error", "-i", item["path"], "-frames:v", "1",
                                             "-vf", "crop=16:16,scale=1:1", "-f", "rawvideo", "-pix_fmt",
                                             "rgb24", "-"], creationflags=NO_WINDOW)
                    expected = color.to_bytes(3, "little")
                    assert len(pixel) == 3 and max(abs(a - b) for a, b in zip(pixel, expected)) < 12, (name, pixel)
                saved.setdefault(name, set()).update(item["id"] for item in new)
            page = browse()
            assert page["total"] == 6 and set(page["games"]) == set(saved)
            for name, ids in saved.items():
                pages = [browse(name, offset, 2) for offset in range(0, len(ids) + 2, 2)]
                assert all(page["total"] == len(ids) for page in pages) and not pages[-1]["clips"]
                assert {item["id"] for page in pages for item in page["clips"]} == ids
            print("Verified GOG and custom detection, embedded icon pixels, idle and recording status "
                  "with replay off, and paged game filters over six color-checked A/B/A window captures.")
    finally:
        lab.clean()


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run game-library verification without Python optimization.")
    if sys.argv[1:2] == ["--fixture"]:
        fixture_window(sys.argv[2], int(sys.argv[3]))
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--bin", required=True, type=Path)
        verify(parser.parse_args().bin)
