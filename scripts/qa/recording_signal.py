"""A nonactivating WGC target with a 120 Hz binary counter and optional audio markers."""
import array
import ctypes as c
from ctypes import wintypes as w
import math
import struct
import time

from qa.private_desktop import WindowClass, WindowProcedure, k
from qa.windows import u

mm = c.WinDLL("winmm")


class WaveHeader(c.Structure):
    _fields_ = [
        ("data", c.c_void_p), ("size", w.DWORD), ("used", w.DWORD), ("user", c.c_size_t),
        ("flags", w.DWORD), ("loops", w.DWORD), ("next", c.c_void_p), ("reserved", c.c_size_t),
    ]


class WaveCaps(c.Structure):
    _fields_ = [
        ("manufacturer", w.WORD), ("product", w.WORD), ("version", w.DWORD), ("name", w.WCHAR * 32),
        ("formats", w.DWORD), ("channels", w.WORD), ("reserved", w.WORD), ("support", w.DWORD),
    ]


def play_signal(endpoint):
    matches = []
    for index in range(mm.waveOutGetNumDevs()):
        caps = WaveCaps()
        if not mm.waveOutGetDevCapsW(index, c.byref(caps), c.sizeof(caps)) and endpoint.startswith(caps.name):
            matches.append(index)
    if len(matches) != 1:
        raise ValueError(f"Expected one waveOut device matching {endpoint!r}, found {len(matches)}")
    handle = c.c_void_p()
    pcm = struct.pack("<HHIIHHH", 1, 1, 48000, 96000, 2, 16, 0)
    second = array.array("h", (
        round(240 * math.sin(2 * math.pi * 613 * i / 48000)
              + (700 if i < 9600 else 0) * math.sin(2 * math.pi * 1997 * i / 48000))
        for i in range(48000)
    ))
    data = c.create_string_buffer(second.tobytes())
    # Loop a single immutable one-second buffer for the fixture process lifetime.
    header = WaveHeader(c.addressof(data), len(data) - 1, 0, 0, 4 | 8, 0xFFFFFFFF, None, 0)
    assert mm.waveOutOpen(c.byref(handle), matches[0], pcm, 0, 0, 0) == 0
    assert mm.waveOutPrepareHeader(handle, c.byref(header), c.sizeof(header)) == 0
    assert mm.waveOutWrite(handle, c.byref(header), c.sizeof(header)) == 0
    return handle, header, data


def run(title, endpoint):
    instance = k.GetModuleHandleW(None)
    callback = WindowProcedure(u.DefWindowProcW)
    window_class = WindowClass(0, callback, 0, 0, instance, None, None, None, None, title)
    assert u.RegisterClassW(c.byref(window_class))
    # WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, shown behind the user's windows.
    hwnd = u.CreateWindowExW(0x08000080, title, title, 0x80000000, 8, 8, 320, 180,
                             None, None, instance, None)
    u.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
    assert u.SetWindowPos(hwnd, 1, 8, 8, 320, 180, 0x50)
    u.GetDC.argtypes = [w.HWND]
    u.GetDC.restype = w.HDC
    dc = u.GetDC(hwnd)
    gdi = c.WinDLL("gdi32")
    gdi.StretchDIBits.argtypes = [w.HDC] + [c.c_int] * 8 + [c.c_void_p, c.c_void_p, w.UINT, w.DWORD]
    bitmap = struct.pack("<IiiHHIIiiII", 40, 16, -2, 1, 32, 0, 0, 0, 0, 0, 0)
    audio = play_signal(endpoint) if endpoint else None
    start = time.perf_counter()
    previous = None
    message = w.MSG()
    mm.timeBeginPeriod(1)
    try:
        while u.IsWindow(hwnd):
            while u.PeekMessageW(c.byref(message), None, 0, 0, 1):
                u.DispatchMessageW(c.byref(message))
            elapsed = time.perf_counter() - start
            tick = int(elapsed * 120)
            if tick != previous and u.IsWindow(hwnd):
                previous = tick
                bits = [0xFFFFFF if tick & (1 << i) else 0 for i in range(16)]
                flash = 0xFFFFFF if elapsed % 1 < 0.2 else 0
                pixels = struct.pack("<32I", *bits, *([flash] * 16))
                assert gdi.StretchDIBits(dc, 0, 0, 320, 180, 0, 0, 16, 2, pixels, bitmap, 0, 0xCC0020) > 0
                gdi.GdiFlush()
            time.sleep(0.001)
    finally:
        mm.timeEndPeriod(1)
        if audio:
            handle, header, _ = audio
            mm.waveOutReset(handle)
            mm.waveOutUnprepareHeader(handle, c.byref(header), c.sizeof(header))
            mm.waveOutClose(handle)
