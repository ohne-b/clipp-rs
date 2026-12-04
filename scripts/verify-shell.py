"""Use a fresh engine scope and physical Windows mouse events to exercise the shell."""
import argparse
import base64
import ctypes as c
from ctypes import wintypes as w
import json
import math
from pathlib import Path
import subprocess as sp
import time

from qa.scoped_engine import REPO, ScopedEngine, sha, wait
from qa.windows import NO_WINDOW, u, window
from winmetrics import descendants, processes

dwm = c.WinDLL("dwmapi")
dwm.DwmGetWindowAttribute.argtypes = [w.HWND, w.DWORD, c.c_void_p, w.DWORD]
for f in [u.GetDpiForWindow, u.IsZoomed, u.IsIconic, u.SetForegroundWindow]:
    f.argtypes = [w.HWND]
u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
u.IsWindow.argtypes = [w.HWND]
u.GetParent.argtypes = [w.HWND]
u.GetParent.restype = w.HWND
u.GetAncestor.argtypes = [w.HWND, w.UINT]
u.GetAncestor.restype = w.HWND
u.WindowFromPoint.argtypes = [w.POINT]
u.WindowFromPoint.restype = w.HWND
u.SetThreadDpiAwarenessContext.argtypes = [c.c_void_p]
u.SetThreadDpiAwarenessContext.restype = c.c_void_p
u.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]
u.SendMessageTimeoutW.restype = w.LPARAM


def hit(hwnd, x, y):
    packed = (round(x) & 0xFFFF) | ((round(y) & 0xFFFF) << 16)
    result = c.c_size_t()
    if u.SendMessageTimeoutW(hwnd, 0x84, 0, packed, 0x2, 1000, c.byref(result)):
        return result.value
    return None


def frame(hwnd, visible=True):
    r = w.RECT()
    if visible:
        assert dwm.DwmGetWindowAttribute(hwnd, 9, c.byref(r), c.sizeof(r)) == 0
    else:
        assert u.GetWindowRect(hwnd, c.byref(r))
    return (r.left, r.top, r.right, r.bottom)


def dimensions(rect):
    return (rect[2] - rect[0], rect[3] - rect[1])


def scoped_window(lab):
    return window(lab.dash.pid, marker="ClippRS.Dashboard." + lab.scope)


def require_target(hwnd, point=None):
    if u.GetAncestor(u.GetForegroundWindow(), 3) != u.GetAncestor(hwnd, 3):
        raise RuntimeError("The test window lost focus. Run the physical test on an available desktop.")
    if point:
        visible = u.WindowFromPoint(w.POINT(round(point[0]), round(point[1])))
        assert u.GetAncestor(visible, 2) == hwnd, "Another window covers the test point"


def click(hwnd, x, y, count=1):
    require_target(hwnd, (x, y))
    assert u.SetCursorPos(round(x), round(y))
    time.sleep(.075)
    for i in range(count):
        if i:
            time.sleep(.1)
        require_target(hwnd, (x, y))
        u.mouse_event(0x0002, 0, 0, 0, 0)
        time.sleep(.045)
        u.mouse_event(0x0004, 0, 0, 0, 0)
    time.sleep(.075)


def drag(hwnd, x, y, dx, dy):
    require_target(hwnd, (x, y))
    assert u.SetCursorPos(round(x), round(y))
    time.sleep(.11)
    left, top, width, height = (u.GetSystemMetrics(index) for index in (76, 77, 78, 79))
    require_target(hwnd, (x, y))
    u.mouse_event(0x0002, 0, 0, 0, 0)
    try:
        for step in range(1, 13):
            require_target(hwnd)
            px = round((x + dx * step / 12 - left) * 65535 / (width - 1))
            py = round((y + dy * step / 12 - top) * 65535 / (height - 1))
            u.mouse_event(0xC001, px, py, 0, 0)
            time.sleep(.035)
    finally:
        u.mouse_event(0x0004, 0, 0, 0, 0)
    time.sleep(.16)


def powershell(source):
    encoded = base64.b64encode(source.encode("utf-16-le")).decode("ascii")
    return sp.check_output(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded],
        creationflags=NO_WINDOW, encoding="utf-8", stderr=sp.DEVNULL, timeout=10,
    )


def controls(hwnd):
    data = powershell(f"""
        [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
        Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
        $root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]{hwnd})
        $list = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)
        $rows = foreach ($child in $list) {{
            $item = $child.Current
            if (!$item.IsOffscreen -and $item.Name -and !$item.BoundingRectangle.IsEmpty) {{
                $r = $item.BoundingRectangle
                [pscustomobject]@{{name=$item.Name;kind=$item.ControlType.ProgrammaticName;
                   enabled=$item.IsEnabled;x=$r.X+$r.Width/2;y=$r.Y+$r.Height/2}}
            }}
        }}
        ConvertTo-Json -InputObject @($rows) -Compress
    """)
    return json.loads(data.strip())


def find_control(hwnd, names, kind=None):
    if isinstance(names, str):
        names = [names]
    wanted = {name.casefold() for name in names}
    for item in controls(hwnd):
        if item["name"].casefold() in wanted and (kind is None or item["kind"].endswith(kind)):
            return item
    return None


def activate(hwnd, names, kind=(".Button", ".TabItem", ".Hyperlink")):
    try:
        item = wait(lambda: find_control(hwnd, names, kind), 6)
    except RuntimeError as err:
        raise RuntimeError(f"No enabled control found for {names!r}") from err
    assert item["enabled"], item
    click(hwnd, item["x"], item["y"])


def has_text(hwnd, names):
    try:
        return wait(lambda: find_control(hwnd, names), 6)
    except RuntimeError as err:
        raise RuntimeError(f"No visible content found for {names!r}") from err


def screenshot(hwnd, path):
    width, height = dimensions(frame(hwnd, visible=False))
    path = str(path.resolve()).replace("'", "''")
    powershell(f"""
        Add-Type -AssemblyName System.Drawing
        Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices;
          public class Shot {{ [DllImport("user32.dll")] public static extern bool
          PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags); }}'
        $bitmap = [System.Drawing.Bitmap]::new({width}, {height})
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        try {{
            $dc = $graphics.GetHdc()
            try {{
                if (![Shot]::PrintWindow([IntPtr]{hwnd}, $dc, 2)) {{ throw "PrintWindow failed" }}
            }} finally {{ $graphics.ReleaseHdc($dc) }}
            $bitmap.Save('{path}', [System.Drawing.Imaging.ImageFormat]::Png)
        }} finally {{ $graphics.Dispose(); $bitmap.Dispose() }}
    """)


def push_caption(hwnd, name):
    item = find_control(hwnd, name, ".Button")
    expected = {"Minimize": 8, "Maximize": 9, "Restore": 9, "Close": 20}[name]
    assert item and hit(hwnd, item["x"], item["y"]) == expected, (name,item)
    click(hwnd, item["x"], item["y"])


def caption_center(hwnd):
    l, t, r, _ = frame(hwnd)
    y = t + 24 * u.GetDpiForWindow(hwnd) / 96
    for fraction in (.80, .76, .72, .68, .64, .60, .56, .52, .48, .04):
        x = l + (r - l) * fraction
        if hit(hwnd, x, y) == 2:
            owner = u.GetAncestor(u.WindowFromPoint(w.POINT(round(x), round(y))), 2)
            assert owner == hwnd, ("Caption point is covered by a different window", owner, hwnd, x, y)
            return x, y
    raise AssertionError("No native HTCAPTION region on the title row")


def video_surface(hwnd):
    h = u.FindWindowExW(hwnd, None, "Static", "Clip playback")
    if h and u.IsWindowVisible(h) and u.GetParent(h) == hwnd:
        return h
    return None


def launch_fixture(lab, path):
    lab.fixture = sp.Popen([
        "powershell.exe", "-NoProfile", "-Sta", "-ExecutionPolicy", "Bypass", "-File",
        REPO / "scripts/sync-fixture.ps1", "-MediaPath", path, "-WindowTitle", lab.title,
    ], env=lab.env, creationflags=NO_WINDOW)
    return wait(lambda: u.FindWindowW(None, lab.title))


def exercise_frame(lab, hwnd, events):
    time.sleep(.25)
    l, t, r, b = start = frame(hwnd, visible=False)
    dx = 95 if r + 110 < u.GetSystemMetrics(0) else -95
    dy = 60 if b + 75 < u.GetSystemMetrics(1) else -60
    drag(hwnd, *caption_center(hwnd), dx, dy)
    moved = frame(hwnd, visible=False)
    assert math.hypot(moved[0] - l, moved[1] - t) >= 70 and dimensions(start) == dimensions(moved), (start, moved)
    events.append(dict(step="physical title drag", start=start, moved=moved))

    click(hwnd, *caption_center(hwnd), count=2)
    wait(lambda: u.IsZoomed(hwnd), 4)
    click(hwnd, *caption_center(hwnd), count=2)
    wait(lambda: not u.IsZoomed(hwnd), 4)
    push_caption(hwnd, "Maximize")
    wait(lambda: u.IsZoomed(hwnd), 4)
    push_caption(hwnd, "Restore")
    wait(lambda: not u.IsZoomed(hwnd), 4)
    push_caption(hwnd, "Minimize")
    wait(lambda: u.IsIconic(hwnd), 4)
    other = sp.Popen([lab.bin / "clipp-dashboard.exe"], env=lab.env)
    assert other.wait(8) == 0
    wait(lambda: not u.IsIconic(hwnd), 4)
    assert scoped_window(lab) == hwnd and lab.dash.poll() is None
    events.append(dict(step="caption double-click, buttons, minimize and reopen", hwnd=hwnd))


def run(lab, out, events, fixtures):
    lab.launch()
    for path in fixtures:
        lab.cmd("import", path=str(path))
    clips = wait(lambda: lab.ready_clips(len(fixtures)), 100)
    play = max(clips, key=lambda clip: clip["duration_ms"])
    lab.dashboard()
    hwnd = wait(lambda: scoped_window(lab))
    u.SetForegroundWindow(hwnd)
    has_text(hwnd, play["title"])
    exercise_frame(lab, hwnd, events)
    activate(hwnd, "Library")
    activate(hwnd, ["All clips", "All Clips"])
    has_text(hwnd, play["title"])
    screenshot(hwnd, out / "library.png")
    activate(hwnd, "Import video")
    picker = wait(lambda: window_owned_by(lab, "Import video"), 6)
    tap_escape(picker)
    wait(lambda: not u.IsWindow(picker), 6)
    activate(hwnd, "Sessions")
    has_text(hwnd, ["No sessions yet", "No sessions", "No clips yet"])
    lab.cmd("trash", id=clips[0]["id"])
    wait(lambda: lab.cmd("detail", id=clips[0]["id"])["trashed"])
    activate(hwnd, "Trash")
    has_text(hwnd, clips[0]["title"])
    lab.cmd("restore", id=clips[0]["id"])
    wait(lambda: not lab.cmd("detail", id=clips[0]["id"])["trashed"])
    activate(hwnd, "Settings")
    has_text(hwnd, ["Capture target", "Capture settings"])
    screenshot(hwnd, out / "settings.png")
    assert find_control(hwnd, "GitHub repository", ".Button")
    activate(hwnd, ["About", "About clipp-rs"])
    has_text(hwnd, "#MadeWithSlint")
    tap_escape(hwnd)
    if find_control(hwnd, "#MadeWithSlint"):
        x, y, _, _ = frame(hwnd)
        click(hwnd, x + 4, y + 106)
    activate(hwnd, ["Shortcuts", "Keyboard shortcuts"])
    has_text(hwnd, ["Save a replay", "Save a replay shortcut", "Add a bookmark"])
    screenshot(hwnd, out / "shortcuts.png")
    events.append(dict(step="library, all clips, sessions, trash, settings, shortcuts and about"))

    other = sp.Popen([lab.bin / "clipp-dashboard.exe", "--play", play["id"]], env=lab.env)
    assert other.wait(8) == 0
    surface = wait(lambda: video_surface(hwnd))
    progress = wait(lambda: u.GetPropW(hwnd, "ClippRS.PlaybackMilliseconds"))
    wait(lambda: (u.GetPropW(hwnd, "ClippRS.PlaybackMilliseconds") or 0) > progress + 110)
    before_video = frame(surface, visible=False)
    l, t, r, b = frame(hwnd)
    dx = 110 if r + 125 < u.GetSystemMetrics(0) else -110
    dy = 75 if b + 90 < u.GetSystemMetrics(1) else -75
    _, _, outer_r, outer_b = frame(hwnd, visible=False)
    corners = ((r - 2, b - 2), (outer_r - 2, outer_b - 2), (r + 2, b + 2))
    point = next((point for point in corners if hit(hwnd, *point) == 17), None)
    assert point, "No native HTBOTTOMRIGHT resize corner"
    drag(hwnd, *point, dx, dy)
    wait(lambda: dimensions(frame(surface, False)) != dimensions(before_video), 5)
    after_video = frame(surface, visible=False)
    after_win = frame(hwnd)
    w0, h0 = dimensions(before_video)
    w1, h1 = dimensions(after_video)
    assert abs(w0 / h0 - w1 / h1) < .02, (before_video, after_video)
    assert after_win[0] <= after_video[0] < after_video[2] <= after_win[2]
    assert after_win[1] <= after_video[1] < after_video[3] <= after_win[3]
    screenshot(hwnd, out / "playback.png")
    activate(hwnd, ["Back", "‹ Back"])
    events.append(dict(step="physical corner resize fitted native video", before=before_video, after=after_video))

    target = launch_fixture(lab, fixtures[0])
    lab.configure(f"window:{target}", audio=False, enabled=False)
    u.SetForegroundWindow(hwnd)
    activate(hwnd, ["Start buffer", "Start replay buffer", "Enable replay buffer"])
    wait(lambda: lab.cmd("status")["capture"]["buffered_seconds"] >= 4, 20)
    activate(hwnd, ["Save clip", "Save replay"])
    wait(lambda: any(clip["kind"] == "clip" for clip in lab.clips()), 25)
    activate(hwnd, ["Record session", "Start recording"])
    wait(lambda: lab.cmd("status")["capture"]["recording"])
    activate(hwnd, ["Bookmark", "Add bookmark"])
    time.sleep(.8)
    activate(hwnd, ["Stop recording", "Stop session"])
    session = wait(lambda: next((clip for clip in lab.clips() if clip["kind"] == "session"), None), 25)
    bookmarks = lab.cmd("detail", id=session["id"])["bookmarks_ms"]
    assert bookmarks, session
    events.append(dict(step="physical recorder controls saved replay and session bookmark", bookmarks_ms=bookmarks))

    ui_tree = descendants(lab.dash.pid, processes())
    engine = lab.engine.pid
    push_caption(hwnd, "Close")
    assert lab.dash.wait(10) == 0
    wait(lambda: not set(ui_tree) & processes().keys())
    assert lab.cmd("status")["pid"] == engine and lab.engine.poll() is None
    events.append(dict(step="physical close left zero UI PIDs and engine live", engine_pid=engine, remaining_ui_pids=[]))


def window_owned_by(lab, title):
    hwnd = u.FindWindowW(None, title)
    owner = w.DWORD()
    if hwnd and u.IsWindowVisible(hwnd):
        u.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == lab.dash.pid:
            return hwnd
    return None


def tap_escape(hwnd):
    require_target(hwnd)
    u.keybd_event(0x1B, 0, 0, 0)
    u.keybd_event(0x1B, 0, 2, 0)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=REPO / "dist/clipp-rs")
    parser.add_argument("--out", type=Path, default=REPO / "target/redesign-qa")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--fixtures", type=Path, required=True, help="directory with three different local MP4 clips, one at least five seconds long")
    args = parser.parse_args()
    u.SetThreadDpiAwarenessContext(c.c_void_p(-4))
    args.out.mkdir(parents=True, exist_ok=True)
    fixtures = sorted(args.fixtures.resolve().glob("*.mp4"))[:3]
    assert len(fixtures) == 3, "Three MP4 fixtures are required"
    lab = ScopedEngine(args.bin, short=True)
    result = dict(scope=lab.scope, binaries={p.name: sha(p) for p in (lab.bin / "clipp-dashboard.exe", lab.bin / "clipp-engine.exe")}, events=[])
    cursor = w.POINT()
    u.GetCursorPos(c.byref(cursor))
    try:
        run(lab, args.out, result["events"], fixtures)
        result["passed"] = True
    except Exception as error:
        result["passed"] = False
        result["error"] = repr(error)
        if (lab.dash and lab.dash.poll() is None and (hwnd := scoped_window(lab))
                and not u.IsIconic(hwnd)):
            try:
                screenshot(hwnd, args.out / "failure.png")
                (args.out / "failure-controls.json").write_text(json.dumps(controls(hwnd), indent=2), encoding="utf-8")
            except Exception:
                pass
        raise
    finally:
        try:
            (args.out / "shell-report.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        finally:
            try:
                lab.clean(args.keep)
            finally:
                if result.get("passed"):
                    u.SetCursorPos(cursor.x, cursor.y)
