"""Exercise the Windows dashboard and take window-only captures on a private desktop."""
import argparse
import base64
import binascii
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import zlib

from qa.private_desktop import finish, private_desktop, spawn_private
from qa.scoped_engine import ScopedEngine, sha, wait
from qa.windows import u, window


class MonitorInfo(c.Structure):
    _fields_ = [("size", w.DWORD), ("monitor", w.RECT), ("work", w.RECT), ("flags", w.DWORD)]


gdi = c.WinDLL("gdi32", use_last_error=True)
u.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
u.IsZoomed.argtypes = [w.HWND]
u.MonitorFromWindow.argtypes = [w.HWND, w.DWORD]
u.MonitorFromWindow.restype = w.HANDLE
u.GetMonitorInfoW.argtypes = [w.HANDLE, c.POINTER(MonitorInfo)]
u.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
u.ScreenToClient.argtypes = [w.HWND, c.POINTER(w.POINT)]
u.ClientToScreen.argtypes = [w.HWND, c.POINTER(w.POINT)]
u.ChildWindowFromPointEx.argtypes = [w.HWND, w.POINT, w.UINT]
u.ChildWindowFromPointEx.restype = w.HWND
u.GetDpiForWindow.argtypes = [w.HWND]
u.GetDC.argtypes = [w.HWND]
u.GetDC.restype = w.HDC
u.ReleaseDC.argtypes = [w.HWND, w.HDC]
u.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
u.InvalidateRect.argtypes = [w.HWND, c.c_void_p, w.BOOL]
u.UpdateWindow.argtypes = [w.HWND]
u.SetThreadDpiAwarenessContext.argtypes = [c.c_void_p]
u.SetThreadDpiAwarenessContext.restype = c.c_void_p
u.MapVirtualKeyW.argtypes = [w.UINT, w.UINT]
u.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]
u.SendMessageTimeoutW.restype = w.LPARAM
gdi.CreateCompatibleDC.argtypes = [w.HDC]
gdi.CreateCompatibleDC.restype = w.HDC
gdi.CreateDIBSection.argtypes = [w.HDC, c.c_void_p, w.UINT, c.POINTER(c.c_void_p), w.HANDLE, w.DWORD]
gdi.CreateDIBSection.restype = w.HBITMAP
gdi.SelectObject.argtypes = [w.HDC, w.HANDLE]
gdi.SelectObject.restype = w.HANDLE
gdi.DeleteObject.argtypes = gdi.DeleteDC.argtypes = [w.HANDLE]


def inspect(desktop, hwnd, button=None):
    """Run UI Automation on the same desktop as the target, with no global input."""
    ps = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    with tempfile.TemporaryDirectory(prefix="clipp-uia-") as work:
        report = Path(work) / "uia.json"
        report_path = str(report).replace("'", "''")
        safe_name = "'" + button.replace("'", "''") + "'" if button else "$null"
        source = f"""
            $ErrorActionPreference = 'Stop'
            try {{
                Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
                $root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]{hwnd})
                $found = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                    [System.Windows.Automation.Condition]::TrueCondition)
                $rows = foreach ($child in $found) {{
                    $item = $child.Current
                    if (!$item.IsOffscreen -and $item.Name -and !$item.BoundingRectangle.IsEmpty) {{
                        $r = $item.BoundingRectangle
                        [pscustomobject]@{{name=$item.Name;kind=$item.ControlType.ProgrammaticName;enabled=$item.IsEnabled;
                            bounds=@($r.Left,$r.Top,$r.Right,$r.Bottom)}}
                    }}
                }}
                $name = {safe_name}
                if ($name) {{
                    $button = $found | Where-Object {{
                        $_.Current.Name -eq $name -and !$_.Current.IsOffscreen -and
                        $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button
                    }} | Select-Object -First 1
                    if (!$button) {{ throw ("No button named " + $name) }}
                    $pattern = $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
                    $pattern.Invoke()
                }}
                ConvertTo-Json -InputObject @($rows) -Compress | Set-Content -Encoding UTF8 '{report_path}'
            }} catch {{
                ConvertTo-Json -InputObject @{{error=$_.ToString()}} -Compress | Set-Content -Encoding UTF8 '{report_path}'
                exit 1
            }}
        """
        encoded = base64.b64encode(source.encode("utf-16-le")).decode("ascii")
        process = spawn_private(desktop, [ps, "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded])
        code = finish(process, 10, kill=True)
        if not report.exists():
            raise RuntimeError(f"No private UI Automation response (exit {code})")
        data = json.loads(report.read_text(encoding="utf-8-sig"))
        if isinstance(data, dict):
            raise RuntimeError(data["error"])
        return data


def write_png(path, width, height, bgra):
    data = bytearray()
    for y in range(height):
        row = bgra[y * width * 4:(y + 1) * width * 4]
        rgb = bytearray(width * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = row[2::4], row[1::4], row[0::4]
        data.append(0)
        data += rgb
    def chunk(tag, payload):
        return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", binascii.crc32(tag + payload))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(data, 6)) + chunk(b"IEND", b""))


def capture(hwnd, path, *, dark_point=None, thumbnail_tiles=()):
    r = w.RECT()
    assert u.GetClientRect(hwnd, c.byref(r))
    width, height = r.right, r.bottom
    assert 910 <= width <= 4000 and 640 <= height <= 2400, (width, height)
    source = u.GetDC(hwnd)
    dc = gdi.CreateCompatibleDC(source)
    bits = c.c_void_p()
    header = c.create_string_buffer(struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0))
    bitmap = gdi.CreateDIBSection(dc, header, 0, c.byref(bits), None, 0)
    assert dc and bitmap and bits.value
    old = gdi.SelectObject(dc, bitmap)
    try:
        u.InvalidateRect(hwnd, None, False)
        u.UpdateWindow(hwnd)
        for flags in (3, 1, 2, 0):
            c.memset(bits, 0, width * height * 4)
            if u.PrintWindow(hwnd, dc, flags):
                bgra = c.string_at(bits, width * height * 4)
                colors = len({bgra[i:i + 3] for i in range(0, len(bgra), 116)})
                if colors > 16:
                    write_png(path, width, height, bgra)
                    def pixel(x, y):
                        assert 0 <= x < width and 0 <= y < height
                        start = (y * width + x) * 4
                        return bgra[start:start + 3]
                    for left, top, right in thumbnail_tiles:
                        expected = pixel(right + 2, top + 2)
                        for x in (left + 1, right - 2):
                            for y in (top + 1, top + 2):
                                actual = pixel(x, y)
                                assert max(abs(a - b) for a, b in zip(actual, expected)) <= 4, (
                                    f"Thumbnail spills outside the rounded corner at {(x, y)}", actual, expected)
                    if dark_point is not None:
                        assert max(pixel(*dark_point)) < 100, f"Unpainted playback controls at {dark_point}"
                    return {"file": path.name, "width": width, "height": height, "print_flags": flags}
        raise RuntimeError("PrintWindow returned no usable private dashboard content")
    finally:
        gdi.SelectObject(dc, old)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(dc)
        u.ReleaseDC(hwnd, source)


def wait_names(desktop, hwnd, *names, attempts=12):
    misses = set(names)
    for _ in range(attempts):
        rows = inspect(desktop, hwnd)
        misses = set(names) - {row["name"] for row in rows}
        if not misses:
            return rows
        time.sleep(.15)
    raise AssertionError(f"Private dashboard did not expose {sorted(misses)}")


def notify_focus(hwnd):
    # Winit tracks activation and focus separately. Neither message changes the active desktop.
    assert u.PostMessageW(hwnd, 0x86, 1, 0)
    assert u.PostMessageW(hwnd, 0x07, 0, 0)
    time.sleep(.15)


def key_message(hwnd, vk, kind):
    scan = u.MapVirtualKeyW(vk, 0)
    params = 1 | (scan << 16)
    if kind == "repeat":
        params |= 1 << 30
    elif kind == "release":
        params |= 3 << 30
    assert u.PostMessageW(hwnd, 0x101 if kind == "release" else 0x100, vk, params)


def posted_click(desktop, hwnd, label, kind=".Button"):
    button = next(row for row in inspect(desktop, hwnd) if row["name"] == label and row["kind"].endswith(kind))
    click_bounds(hwnd, button["bounds"])


def click_bounds(hwnd, bounds):
    left, top, right, bottom = bounds
    point = w.POINT(round((left + right) / 2), round((top + bottom) / 2))
    assert u.ScreenToClient(hwnd, c.byref(point))
    payload = (point.x & 0xFFFF) | ((point.y & 0xFFFF) << 16)
    for message, flags in ((0x200, 0), (0x201, 1), (0x202, 0)):
        assert u.PostMessageW(hwnd, message, flags, payload)


def hit_test(hwnd, x, y):
    packed = (round(x) & 0xFFFF) | ((round(y) & 0xFFFF) << 16)
    result = c.c_size_t()
    if not u.SendMessageTimeoutW(hwnd, 0x84, 0, packed, 2, 1000, c.byref(result)):
        raise RuntimeError("The private dashboard did not answer WM_NCHITTEST")
    return result.value


def client_y(hwnd, screen_point):
    point = w.POINT(*(round(v) for v in screen_point))
    assert u.ScreenToClient(hwnd, c.byref(point))
    return point.y


def client_controls(desktop, hwnd, *labels):
    """Prove caption elements are hit-tested as client controls and fit its 48px strip."""
    rows = inspect(desktop, hwnd)
    found = {}
    scale = u.GetDpiForWindow(hwnd) / 96
    for label in labels:
        for item in rows:
            if item["name"] != label or not item["kind"].endswith(".Button"):
                continue
            x1, y1, x2, y2 = item["bounds"]
            top = client_y(hwnd, (x1, y1))
            bottom = client_y(hwnd, (x2, y2))
            if top >= 0 and bottom <= round(49 * scale):
                assert abs((bottom - top) - round(32 * scale)) <= 1, (label, top, bottom)
                hit = hit_test(hwnd, (x1 + x2) / 2, (y1 + y2) / 2)
                assert hit == 1, (label, hit, item["bounds"])
                found[label] = {"hit": "HTCLIENT", "enabled": item["enabled"], "client_y": [top, bottom]}
                break
    missing = set(labels) - found.keys()
    assert not missing, f"Controls outside the 48px caption: {sorted(missing)}"
    return found


def test_caption(lab, desktop, hwnd, title, report, out):
    labels = "Go back", "Go forward", "Capture source", "Save clip", "Record session", "Start buffer", "Search library"
    wait_names(desktop, hwnd, "Ctrl", "Alt", "F20", "F21", attempts=4)
    states = client_controls(desktop, hwnd, *labels)
    assert not states["Save clip"]["enabled"] and states["Record session"]["enabled"]
    assert not states["Go back"]["enabled"] and not states["Go forward"]["enabled"]
    area = w.RECT()
    origin = w.POINT()
    assert u.GetClientRect(hwnd, c.byref(area)) and u.ClientToScreen(hwnd, c.byref(origin))
    blank_y = origin.y + 24 * u.GetDpiForWindow(hwnd) / 96
    blank = next((x for x in range(origin.x + area.right - 152, origin.x + 450, -12)
                  if hit_test(hwnd, x, blank_y) == 2), None)
    assert blank, "No draggable blank area between the toolbar and system caption buttons"

    original = w.RECT()
    assert u.GetWindowRect(hwnd, c.byref(original))
    minimum_width = round(910 * u.GetDpiForWindow(hwnd) / 96)
    height = original.bottom - original.top
    resize_flags = 0x02 | 0x04 | 0x10  # Keep position, z-order and activation unchanged.
    assert u.SetWindowPos(hwnd, None, 0, 0, minimum_width, height, resize_flags)
    try:
        time.sleep(.25)
        minimum_controls = client_controls(desktop, hwnd, *labels)
        wait_names(desktop, hwnd, "Ctrl", "Alt", "F20", "F21", attempts=4)
        minimum = capture(hwnd, out / "library-minimum.png")
        assert abs(minimum["width"] - minimum_width) <= 1, minimum
        report["images"].append(minimum)
    finally:
        assert u.SetWindowPos(hwnd, None, 0, 0, original.right - original.left, height, resize_flags)
        time.sleep(.25)

    notify_focus(hwnd)
    def recorder_menu():
        inspect(desktop, hwnd, "Capture source")
        return wait_names(desktop, hwnd, "Recorder settings", "Recording quality", "Recorder microphone")

    def bounds(rows, name, kind):
        return next(row["bounds"] for row in rows if row["name"] == name and row["kind"].endswith(kind))

    quick = recorder_menu()
    report["images"].append(capture(hwnd, out / "quick-recorder.png"))
    original = lab.cmd("status")["settings"]
    assert original["microphone"] == "" and not original["replay_enabled"]
    for label, device in (("Windows default", "default"), ("Off", "")):
        click_bounds(hwnd, bounds(quick, "Recorder microphone", ".ComboBox"))
        options = wait_names(desktop, hwnd, "Off", "Windows default")
        click_bounds(hwnd, bounds(options, label, ".ListItem"))
        wait(lambda: lab.cmd("status")["settings"] == dict(original, microphone=device))
        quick = recorder_menu()
    report["checks"].append("The quick microphone selector changes only the chosen input")
    click_bounds(hwnd, bounds(quick, "Recorder settings", ".Button"))
    wait_names(desktop, hwnd, "Capture settings", "Capture target")
    posted_click(desktop, hwnd, "Go back")
    wait_names(desktop, hwnd, title, "Collapse library sidebar")
    posted_click(desktop, hwnd, "Go forward")
    wait_names(desktop, hwnd, "Capture settings", "Capture target")
    posted_click(desktop, hwnd, "Go back")
    wait_names(desktop, hwnd, title, "Collapse library sidebar")
    status = lab.cmd("status")
    assert not status["capture"]["active"] and not status["settings"]["replay_enabled"]
    report["caption"] = {"controls": states, "minimum_width_controls": minimum_controls,
                         "blank_hit": "HTCAPTION", "capture_left_idle": True}
    report["checks"].append("48px caption client hit zones, 32px item boxes at 910px, draggable blank, source and Back/Forward actions")


def left_edge(rows, name):
    return next(row["bounds"][0] for row in rows if row["name"] == name and row["kind"].endswith(".Button"))


def test_sidebar(desktop, hwnd, title, report):
    wide = left_edge(wait_names(desktop, hwnd, title, "Collapse library sidebar"), title)
    inspect(desktop, hwnd, "Collapse library sidebar")
    narrow = left_edge(wait_names(desktop, hwnd, title, "Expand library sidebar"), title)
    assert abs((wide - narrow) - 124 * u.GetDpiForWindow(hwnd) / 96) < 3, (wide, narrow)
    inspect(desktop, hwnd, "Expand library sidebar")
    restored = left_edge(wait_names(desktop, hwnd, title, "Collapse library sidebar"), title)
    assert abs(wide - restored) < 2, (wide, restored)
    report["checks"].append("Library sidebar collapses from 180 to 56 logical pixels and re-expands")


def test_type_filter(desktop, hwnd, titles, report, out):
    notify_focus(hwnd)
    for label in ("Replays", "Sessions", "All types"):
        posted_click(desktop, hwnd, "Filter clip type", ".ComboBox")
        rows = wait_names(desktop, hwnd, "All types", "Replays", "Sessions", attempts=5)
        options = [row for row in rows if row["kind"].endswith(".ListItem")]
        assert [row["name"] for row in options] == ["All types", "Replays", "Sessions"]
        if label == "Replays":
            report["images"].append(capture(hwnd, out / "type-filter.png"))
        click_bounds(hwnd, next(option["bounds"] for option in options if option["name"] == label))
        if label != "All types":
            wait_names(desktop, hwnd, "No matching clips")
        else:
            wait_names(desktop, hwnd, *titles, "3 clips")
    report["checks"].append("Replay and session filters work and All types restores all three existing clips")


def dismiss_notice(desktop, hwnd):
    if any(row["name"] == "Dismiss message" for row in inspect(desktop, hwnd)):
        inspect(desktop, hwnd, "Dismiss message")
        wait(lambda: not any(row["name"] == "Dismiss message" for row in inspect(desktop, hwnd)), 6)


def test_search(lab, desktop, hwnd, titles, clip, report, out):
    query = "x" if all("x" not in name.casefold() for name in titles) else lab.scope.replace("-", "")

    def type_query():
        for character in query:
            vk = ord(character.upper())
            key_message(hwnd, vk, "press")
            time.sleep(.025)
            key_message(hwnd, vk, "release")
        wait_names(desktop, hwnd, "No matching clips", "Clear search", "Reset filters")

    def no_actions(*names):
        rows = wait_names(desktop, hwnd, *names)
        assert {"Clear search", "Reset filters"}.isdisjoint(row["name"] for row in rows)
        return rows

    def caption_search():
        posted_click(desktop, hwnd, "Search library")
        no_actions("Search clips", *titles, "3 clips")
        type_query()

    def select(label, value):
        posted_click(desktop, hwnd, label, ".ComboBox")
        rows = wait_names(desktop, hwnd, value)
        click_bounds(hwnd, next(row["bounds"] for row in rows
                                if row["name"] == value and row["kind"].endswith(".ListItem")))

    def order(rows):
        positions = {row["name"]: (row["bounds"][1], row["bounds"][0])
                     for row in rows if row["name"] in titles and row["kind"].endswith(".Button")}
        return sorted(titles, key=positions.__getitem__)

    inspect(desktop, hwnd, "Settings")
    wait_names(desktop, hwnd, "Capture settings")
    caption_search()
    posted_click(desktop, hwnd, "Clear search")
    newest = order(no_actions(*titles, "3 clips"))
    type_query()  # Clearing puts typing focus back in the field.
    for vk in (0x09, 0x0D):
        key_message(hwnd, vk, "press")
        key_message(hwnd, vk, "release")
    no_actions(*titles, "3 clips")

    inspect(desktop, hwnd, clip["title"])
    wait_names(desktop, hwnd, "Mute")
    caption_search()
    inspect(desktop, hwnd, "Reset filters")
    no_actions(*titles, "3 clips")
    select("Clip sort order", "Oldest first")
    assert order(wait_names(desktop, hwnd, *titles, "3 clips")) == newest[::-1]
    select("Filter clip type", "Replays")
    wait_names(desktop, hwnd, "No matching clips", "Reset filters")
    posted_click(desktop, hwnd, "Search clips", ".Edit")
    type_query()
    report["images"].append(capture(hwnd, out / "search-no-matches.png"))
    posted_click(desktop, hwnd, "Clear search")
    rows = wait_names(desktop, hwnd, "No matching clips", "Reset filters")
    assert "Clear search" not in {row["name"] for row in rows}
    type_query()
    inspect(desktop, hwnd, "Reset filters")
    assert order(no_actions(*titles, "3 clips")) == newest[::-1]

    inspect(desktop, hwnd, "Sessions")
    no_actions("No sessions yet")
    posted_click(desktop, hwnd, "Search clips", ".Edit")
    type_query()
    inspect(desktop, hwnd, "Reset filters")
    no_actions("No sessions yet")
    inspect(desktop, hwnd, "All clips")
    assert order(no_actions(*titles, "3 clips")) == newest[::-1]
    select("Clip sort order", "Newest first")
    assert order(no_actions(*titles, "3 clips")) == newest
    report["checks"].append("Caption Search from Settings and playback, pointer and keyboard clear with focus restored, and Reset filters preserving sort order and the active library view")


def hold_keys(desktop, hwnd, report):
    tests = []
    report["keyboard_repeat"] = tests
    for name, vk in (("Space", 0x20), ("Enter", 0x0D)):
        wait_names(desktop, hwnd, "Mute")
        notify_focus(hwnd)
        posted_click(desktop, hwnd, "Mute")
        wait_names(desktop, hwnd, "Unmute", attempts=3)
        time.sleep(.22)
        key_message(hwnd, vk, "press")
        wait_names(desktop, hwnd, "Mute", attempts=3)
        key_message(hwnd, vk, "repeat")
        wait_names(desktop, hwnd, "Mute", attempts=3)
        for _ in range(6):
            key_message(hwnd, vk, "repeat")
            time.sleep(.04)
        key_message(hwnd, vk, "release")
        wait_names(desktop, hwnd, "Mute", attempts=3)
        key_message(hwnd, vk, "press")
        key_message(hwnd, vk, "release")
        wait_names(desktop, hwnd, "Unmute", attempts=3)
        inspect(desktop, hwnd, "Unmute")
        wait_names(desktop, hwnd, "Mute", attempts=3)
        tests.append(dict(key=name, repeat_messages=7, toggles_during_hold=1, fresh_press_toggled_back=True))


def test_player_transport(desktop, hwnd, clip, report, out):
    rows = wait_names(desktop, hwnd, "Playback position", "Enter fullscreen", "Mute")
    if any(row["name"] == "Pause" for row in rows):
        inspect(desktop, hwnd, "Pause")
    wait_names(desktop, hwnd, "Play")
    surface = u.FindWindowExW(hwnd, None, "Static", "Clip playback")
    video = w.RECT()
    assert surface and u.GetWindowRect(surface, c.byref(video))
    center = w.POINT((video.left + video.right) // 2, (video.top + video.bottom) // 2)
    assert u.ScreenToClient(hwnd, c.byref(center))
    assert u.ChildWindowFromPointEx(hwnd, center, 0x3) == hwnd  # Skip invisible and disabled children.
    picture = (video.left, video.top, video.right, video.bottom)
    click_bounds(hwnd, picture)
    wait_names(desktop, hwnd, "Pause")
    click_bounds(hwnd, picture)
    wait_names(desktop, hwnd, "Play")
    report["checks"].append("Clicking the video plays and pauses through the dashboard")
    notify_focus(hwnd)
    posted_click(desktop, hwnd, "Playback position", ".Slider")
    clock = lambda: u.GetPropW(hwnd, "ClippRS.PlaybackMilliseconds") or 0
    duration = clip["duration_ms"]
    wait(lambda: abs(clock() - duration / 2) < max(400, duration * .01))
    for kind in ("press", "release"):
        key_message(hwnd, 0x24, kind)  # Home
    wait(lambda: any(row["name"].startswith("Playback time 0:00 /") for row in inspect(desktop, hwnd)))
    for _ in range(2):
        key_message(hwnd, 0x27, "press")
        key_message(hwnd, 0x27, "release")
    wait(lambda: abs(clock() - min(10000, duration)) < 400)
    report["checks"].append("Pointer seek, Home and two consecutive five-second keyboard seeks")

    original = w.RECT()
    assert u.GetWindowRect(hwnd, c.byref(original))
    scale = u.GetDpiForWindow(hwnd) / 96
    sizes = [("player", original.right - original.left, original.bottom - original.top),
             ("player-minimum", round(910 * scale), round(640 * scale))]
    try:
        for name, width, height in sizes:
            assert u.SetWindowPos(hwnd, None, 0, 0, width, height, 0x16)
            time.sleep(.35)
            rows = wait_names(desktop, hwnd, "Playback position", "Enter fullscreen", "Mute", "Play")
            video = w.RECT()
            surface = u.FindWindowExW(hwnd, None, "Static", "Clip playback")
            assert surface and u.GetWindowRect(surface, c.byref(video))
            for label in ("Playback position", "Mute", "Enter fullscreen", "Play"):
                bounds = next(row["bounds"] for row in rows if row["name"] == label)
                assert video.bottom <= bounds[1] + 1 and bounds[3] > bounds[1], (label, bounds, video.bottom)
            # The shrunken native video previously left a white rectangle over the transport.
            point = w.POINT(round((video.left + video.right) / 2), round((bounds[1] + bounds[3]) / 2))
            assert u.ScreenToClient(hwnd, c.byref(point))
            report["images"].append(capture(hwnd, out / (name + ".png"), dark_point=(point.x, point.y)))
    finally:
        assert u.SetWindowPos(hwnd, None, 0, 0, sizes[0][1], sizes[0][2], 0x16)
    report["checks"].append("Player transport clears the native video at normal and minimum sizes")


def test_fullscreen(desktop, hwnd, report):
    def bounds():
        frame = w.RECT()
        assert u.GetWindowRect(hwnd, c.byref(frame))
        return (frame.left, frame.top, frame.right, frame.bottom)

    info = MonitorInfo(size=c.sizeof(MonitorInfo))
    assert u.GetMonitorInfoW(u.MonitorFromWindow(hwnd, 2), c.byref(info))
    monitor = (info.monitor.left, info.monitor.top, info.monitor.right, info.monitor.bottom)
    surface = u.FindWindowExW(hwnd, None, "Static", "Clip playback")
    assert surface
    for maximized in (False, True):
        if maximized:
            assert u.PostMessageW(hwnd, 0x112, 0xF030, 0)  # SC_MAXIMIZE
            wait(lambda: u.IsZoomed(hwnd))
        before = bounds()
        posted_click(desktop, hwnd, "Enter fullscreen")
        wait(lambda: bounds() == monitor)
        rows = wait_names(desktop, hwnd, "Exit fullscreen")
        assert "Record session" not in {row["name"] for row in rows}
        assert u.FindWindowExW(hwnd, None, "Static", "Clip playback") == surface
        if maximized:
            posted_click(desktop, hwnd, "Exit fullscreen")
        else:
            notify_focus(hwnd)
            posted_click(desktop, hwnd, "Mute")
            wait_names(desktop, hwnd, "Unmute")
            for kind in ("press", "release"):
                key_message(hwnd, 0x1B, kind)
        wait(lambda: bounds() == before and bool(u.IsZoomed(hwnd)) == maximized)
        wait_names(desktop, hwnd, "Enter fullscreen")
    report["checks"].append("Fullscreen retains the video surface and restores normal placement on Escape and maximized placement on button exit")


def test_playback_recovery(lab, desktop, hwnd, clip, report):
    path = Path(clip["path"]).resolve()
    assert path.is_relative_to(lab.root.resolve()), path
    saved = path.with_suffix(".before-retry")
    retry = "Retry playback"

    def surface():
        return u.FindWindowExW(hwnd, None, "Static", "Clip playback")

    def clock():
        return u.GetPropW(hwnd, "ClippRS.PlaybackMilliseconds")

    path.rename(saved)
    try:
        inspect(desktop, hwnd, clip["title"])
        rows = wait_names(desktop, hwnd, retry, "Play", "Mute", "Playback position")
        assert any("missing or inaccessible" in row["name"] for row in rows)
        assert not any(row["enabled"] and row["name"] in ("Play", "Mute", "Playback position") for row in rows)
        assert not surface() and not clock()

        with path.open("xb") as corrupt:
            corrupt.write(b"invalid video")
        inspect(desktop, hwnd, retry)
        wait(lambda: any("Windows could not play" in row["name"] for row in inspect(desktop, hwnd)))
        assert not surface() and not clock()
    finally:
        saved.replace(path)

    inspect(desktop, hwnd, retry)
    wait(clock)
    assert u.IsWindowVisible(surface())
    rows = wait_names(desktop, hwnd, "Mute", "Playback position")
    assert retry not in {row["name"] for row in rows}
    assert all(row["enabled"] for row in rows if row["name"] in ("Mute", "Playback position"))
    inspect(desktop, hwnd, "Library")
    wait_names(desktop, hwnd, clip["title"], "All clips")
    assert not surface() and not clock()
    report["checks"].append("Missing clip, decoder failure on retry, restored playback and native cleanup on navigation")


def test_shortcuts(lab, desktop, hwnd, report, function_key=13):
    original = lab.cmd("status")["settings"]
    record = "Add a bookmark shortcut"
    clear = "Clear " + record
    notify_focus(hwnd)
    inspect(desktop, hwnd, record)
    key_message(hwnd, 0x1B, "press")
    key_message(hwnd, 0x1B, "release")
    assert "Save" not in {row["name"] for row in inspect(desktop, hwnd)}

    inspect(desktop, hwnd, record)
    for event in ("press", "repeat", "release"):
        key_message(hwnd, 0x6F + function_key, event)
    wait_names(desktop, hwnd, "Save", "Cancel")
    assert lab.cmd("status")["settings"] == original
    inspect(desktop, hwnd, "Save")
    changed = dict(original, bookmark_hotkey=f"F{function_key}")
    wait(lambda: lab.cmd("status")["settings"] == changed)
    inspect(desktop, hwnd, clear)
    inspect(desktop, hwnd, "Cancel")
    assert lab.cmd("status")["settings"] == changed
    inspect(desktop, hwnd, clear)
    inspect(desktop, hwnd, "Save")
    wait(lambda: lab.cmd("status")["settings"] == dict(original, bookmark_hotkey=""))
    inspect(desktop, hwnd, "Shortcut help")
    inspect(desktop, hwnd, "Restore defaults")
    defaults = {"save_hotkey": "F8", "session_hotkey": "Alt+F7", "bookmark_hotkey": "F8"}
    wait_names(desktop, hwnd, *defaults.values(), "Cancel", "Save")
    if all(original[name] == chord for name, chord in defaults.items()):
        inspect(desktop, hwnd, "Save")
    else:
        inspect(desktop, hwnd, "Cancel")
        assert lab.cmd("status")["settings"] == dict(original, bookmark_hotkey="")
        lab.cmd("configure", settings=original)
    wait(lambda: lab.cmd("status")["settings"] == original)
    assert not lab.cmd("status")["capture"]["active"]
    report["checks"].append("Recorded, cancelled, saved, cleared and reset a shortcut with every unrelated recorder setting preserved")


def run(lab, desktop_name, report, out, fixtures):
    u.SetThreadDpiAwarenessContext(c.c_void_p(-4))
    lab.root.mkdir(parents=True)
    media = lab.root / "media"
    media.mkdir()
    # A complete one-shot PNG awaiting indexing exercises the same startup recovery as a saved F7 frame.
    encoder = lab.bin / "media/ffmpeg.exe"
    subprocess.run([encoder, "-nostdin", "-v", "error", "-ss", "0.5", "-i", fixtures[0],
                    "-frames:v", "1", "-threads", "1", "-c:v", "png", "-f", "image2", "-update", "1",
                    media / "Screenshot-a.part"], check=True, creationflags=subprocess.CREATE_NO_WINDOW)
    # Windows hotkeys can also be held by the installed recorder.
    (lab.root / "settings.json").write_text(json.dumps({
        "save_hotkey": "Ctrl+Alt+F20", "session_hotkey": "Ctrl+Alt+F21",
        "bookmark_hotkey": "Ctrl+Alt+F22",
        "screenshot_hotkey": "Ctrl+Alt+F23",
    }), encoding="utf-8")
    report["fixtures"] = [dict(title=path.stem, sha256=sha(path)) for path in fixtures]
    with private_desktop(desktop_name) as (desktop, tray):
        exercise(lab, desktop, tray, report, out, fixtures)


def exercise(lab, launch_on, tray_receiver, report, out, fixtures):
    process = engine = engine_tray = None
    hwnd = None
    try:
        engine = spawn_private(launch_on, [lab.bin / "clipp-engine.exe", "--background"], env=lab.env)
        status = wait(lambda: lab.cmd("status"))
        engine_tray = u.FindWindowW("ClippRS.Tray." + lab.scope, None)
        tray_owner = w.DWORD()
        assert engine_tray and u.GetWindowThreadProcessId(engine_tray, c.byref(tray_owner))
        assert engine.pid == status["pid"] == tray_owner.value
        assert status["last_event"] == "Ready", status["last_event"]
        wait(lambda: tray_receiver.acknowledgements >= 1)
        assert not status["capture"]["active"] and not status["settings"]["replay_enabled"]
        report["private_engine"] = {
            "pid": engine.pid,
            "tray_window_on_private_desktop": True,
            "tray_registration_receiver": "Hidden QA fixture",
            "hotkeys": {name: status["settings"][name]
                        for name in ("save_hotkey", "session_hotkey", "bookmark_hotkey")},
        }
        for path in fixtures:
            lab.cmd("import", path=str(path))
        clips = wait(lambda: lab.ready_clips(len(fixtures)), 50)
        if max(clip["duration_ms"] for clip in clips) < 5000:
            raise ValueError("At least one fixture must be at least five seconds long")

        process = spawn_private(launch_on, [lab.bin / "clipp-dashboard.exe"], env=lab.env)
        hwnd = wait(lambda: window(process.pid, marker="ClippRS.Dashboard." + lab.scope))
        titles = [clip["title"] for clip in clips]
        play_clip = max(clips, key=lambda clip: clip["duration_ms"])
        rows = wait_names(launch_on, hwnd, *titles, "All clips", "Sessions", "Trash")
        assert "Import video" not in {row["name"] for row in rows}
        dismiss_notice(launch_on, hwnd)
        origin = w.POINT()
        assert u.ClientToScreen(hwnd, c.byref(origin))
        tiles = []
        for row in rows:
            if row["name"] in titles and row["kind"].endswith(".Button"):
                left, top, right, _ = row["bounds"]
                tiles.append((round(left) - origin.x, round(top) - origin.y, round(right) - origin.x))
        assert len(tiles) == len(titles)
        report["images"].append(capture(hwnd, out / "library.png", thumbnail_tiles=tiles))
        print(f"Captured {out / 'library.png'}", flush=True)
        report["checks"].append("Three imported fixture clips and Library toolbar")
        report["checks"].append("Both top corners of every thumbnail leave the library background visible outside the border")
        test_caption(lab, launch_on, hwnd, titles[0], report, out)
        test_sidebar(launch_on, hwnd, titles[0], report)
        test_type_filter(launch_on, hwnd, titles, report, out)
        test_search(lab, launch_on, hwnd, titles, play_clip, report, out)

        inspect(launch_on, hwnd, "Sessions")
        wait_names(launch_on, hwnd, "No sessions yet")
        lab.cmd("trash", id=clips[0]["id"])
        wait(lambda: lab.cmd("detail", id=clips[0]["id"])["trashed"])
        inspect(launch_on, hwnd, "Trash")
        wait_names(launch_on, hwnd, clips[0]["title"])
        lab.cmd("restore", id=clips[0]["id"])
        wait(lambda: not lab.cmd("detail", id=clips[0]["id"])["trashed"])
        inspect(launch_on, hwnd, "All clips")
        wait_names(launch_on, hwnd, *titles)
        report["checks"].append("Sessions, Trash and return to All clips")

        inspect(launch_on, hwnd, "Screenshots")
        wait_names(launch_on, hwnd, "Take screenshot", "Search screenshots", "1 screenshot", "Screenshot")
        report["images"].append(capture(hwnd, out / "screenshots.png"))
        inspect(launch_on, hwnd, "Screenshot")
        viewer = wait_names(launch_on, hwnd, "Actual size", "Export", "Move to trash")
        assert not any(row["name"] in ("Play", "Mute") for row in viewer)
        inspect(launch_on, hwnd, "Actual size")
        wait_names(launch_on, hwnd, "Fit to window")
        inspect(launch_on, hwnd, "Move to trash")
        wait_names(launch_on, hwnd, "No screenshots yet")
        inspect(launch_on, hwnd, "Trash")
        wait_names(launch_on, hwnd, "Screenshot")
        inspect(launch_on, hwnd, "Screenshot")
        wait_names(launch_on, hwnd, "Restore screenshot")
        inspect(launch_on, hwnd, "Restore screenshot")
        inspect(launch_on, hwnd, "Screenshots")
        wait_names(launch_on, hwnd, "Screenshot", "1 screenshot")
        report["checks"].append("Screenshot recovery, dedicated tab, actual-size viewer, Trash and restore")

        inspect(launch_on, hwnd, "Settings")
        wait_names(launch_on, hwnd, "Capture settings", "Capture target", "System audio", "Microphone",
                   "Resolution", "Frame rate", "Encoder", "Video bitrate", "Replay buffer")
        dismiss_notice(launch_on, hwnd)
        report["images"].append(capture(hwnd, out / "settings.png"))
        report["checks"].append("Compact Settings groups with all eight accessible capture controls")
        inspect(launch_on, hwnd, "About clipp-rs")
        about = wait_names(launch_on, hwnd, "ABOUT", "Source", "Credits", "Third-party notices")
        assert not any(row["name"] == "Check for updates" for row in about)
        report["images"].append(capture(hwnd, out / "about.png"))
        inspect(launch_on, hwnd, "Updates & installation")
        updates = wait_names(launch_on, hwnd, "UPDATES", "Release notes", "Check for updates")
        assert not next(row["enabled"] for row in updates if row["name"] == "Check for updates")
        report["images"].append(capture(hwnd, out / "updates.png"))
        report["checks"].append("About and Updates are distinct settings pages in the portable dashboard")

        inspect(launch_on, hwnd, "Keyboard shortcuts")
        wait_names(launch_on, hwnd, "Recording shortcuts", "Save a replay shortcut", "Toggle session shortcut",
                   "Add a bookmark shortcut")
        report["images"].append(capture(hwnd, out / "shortcuts.png"))
        test_shortcuts(lab, launch_on, hwnd, report)

        inspect(launch_on, hwnd, "Library")
        wait_names(launch_on, hwnd, *titles, "GitHub repository")
        report["checks"].append("Library rail returns to populated Library")
        test_playback_recovery(lab, launch_on, hwnd, play_clip, report)

        try:
            inspect(launch_on, hwnd, play_clip["title"])
            wait_names(launch_on, hwnd, "Mute")
            inspect(launch_on, hwnd, "Mute")
            wait_names(launch_on, hwnd, "Unmute", attempts=3)
            inspect(launch_on, hwnd, "Unmute")
            wait_names(launch_on, hwnd, "Mute", attempts=3)
            report["checks"].append("UI Automation invoked Mute and Unmute")
            hold_keys(launch_on, hwnd, report)
            report["checks"].append("Space and Enter each toggle the focused Mute action only once while held")
            test_player_transport(launch_on, hwnd, play_clip, report, out)
        except Exception as error:
            report["keyboard_inconclusive"] = repr(error)
            raise
        test_fullscreen(launch_on, hwnd, report)
    finally:
        if hwnd:
            u.PostMessageW(hwnd, 0x10, 0, 0)
        if process:
            status = finish(process, 4, kill=True)
            report["dashboard_exit_code"] = status
        if engine:
            if engine_tray:
                u.PostMessageW(engine_tray, 0x111, 4, 0)
            report["engine_exit_code"] = finish(engine, 4, kill=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True, help="directory containing the staged dashboard and engine executables")
    parser.add_argument("--fixtures", type=Path, nargs=3, required=True, metavar="MP4",
                        help="three local MP4 files; at least one must be five seconds or longer")
    parser.add_argument("--out", type=Path, required=True, help="directory for the report and PNG captures")
    parser.add_argument("--expected-sha")
    args = parser.parse_args()
    fixtures = [path.resolve() for path in args.fixtures]
    if (len({str(path).casefold() for path in fixtures}) != 3
            or any(not path.is_file() or path.suffix.casefold() != ".mp4" for path in fixtures)):
        parser.error("--fixtures requires three distinct, existing MP4 files")
    args.out.mkdir(parents=True, exist_ok=True)
    lab = ScopedEngine(args.bin)
    report = {"scope": lab.scope, "dashboard_sha256": sha(lab.bin / "clipp-dashboard.exe"),
              "engine_sha256": sha(lab.bin / "clipp-engine.exe"),
              "desktop": "Private Win32 desktop (never activated)", "checks": [], "images": []}
    try:
        if args.expected_sha:
            assert args.expected_sha.casefold() == report["dashboard_sha256"], report["dashboard_sha256"]
        run(lab, "clipp-qa-" + lab.scope, report, args.out, fixtures)
        assert report["dashboard_exit_code"] == report["engine_exit_code"] == 0
        report["passed"] = True
    except Exception as error:
        report.update(passed=False, error=repr(error))
        raise
    finally:
        try:
            (args.out / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
        finally:
            lab.clean()
