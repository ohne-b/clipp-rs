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
SWATCHES = (
    0x000000, 0x101010, 0x808080, 0xEBEBEB, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF,
    0x00FFFF, 0xFF00FF, 0xFFFF00, 0xCE825F, 0x1B395C, 0x23785C, 0x665DA2, 0xE94F43,
)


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


def run(title, endpoint, layered=False):
    instance = k.GetModuleHandleW(None)
    callback = WindowProcedure(u.DefWindowProcW)
    window_class = WindowClass(0, callback, 0, 0, instance, None, None, None, None, title)
    assert u.RegisterClassW(c.byref(window_class))
    # WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, shown behind the user's windows.
    width = 256 if layered else 320
    hwnd = u.CreateWindowExW(0x08000080 | (0x80000 if layered else 0), title, title, 0x80000000, 8, 8, width, 180,
                             None, None, instance, None)
    u.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
    assert u.SetWindowPos(hwnd, 1, 8, 8, width, 180, 0x50)
    u.GetDC.argtypes = [w.HWND]
    u.GetDC.restype = w.HDC
    gdi = c.WinDLL("gdi32")
    gdi.StretchDIBits.argtypes = [w.HDC] + [c.c_int] * 8 + [c.c_void_p, c.c_void_p, w.UINT, w.DWORD]
    bitmap = struct.pack("<IiiHHIIiiII", 40, 16, -8, 1, 32, 0, 0, 0, 0, 0, 0)
    if layered:
        gdi.CreateCompatibleDC.argtypes = [w.HDC]
        gdi.CreateCompatibleDC.restype = w.HDC
        gdi.CreateDIBSection.argtypes = [w.HDC, c.c_void_p, w.UINT, c.POINTER(c.c_void_p), w.HANDLE, w.DWORD]
        gdi.CreateDIBSection.restype = w.HBITMAP
        gdi.SelectObject.argtypes = [w.HDC, w.HANDLE]
        gdi.SelectObject.restype = w.HANDLE
        dc = gdi.CreateCompatibleDC(None)
        info = struct.pack("<IiiHHIIiiII", 40, width, -180, 1, 32, 0, 0, 0, 0, 0, 0)
        surface = gdi.CreateDIBSection(dc, info, 0, c.byref(c.c_void_p()), None, 0)
        previous_bitmap = gdi.SelectObject(dc, surface)
        assert surface and previous_bitmap
        gdi.DeleteDC.argtypes = gdi.DeleteObject.argtypes = [w.HANDLE]
        u.UpdateLayeredWindow.argtypes = [w.HWND, w.HDC, c.POINTER(w.POINT), c.POINTER(w.SIZE), w.HDC,
                                          c.POINTER(w.POINT), w.DWORD, c.c_void_p, w.DWORD]
    else:
        dc = u.GetDC(hwnd)
        u.ReleaseDC.argtypes = [w.HWND, w.HDC]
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
                palette = SWATCHES if tick & 32 else SWATCHES[::-1]
                colors = bits * 3 + list(palette) * 2 + [flash] * 48
                argb = [0xFF000000 | rgb for rgb in colors]
                if layered:
                    # The same swatches at quarter opacity must stay dim when H.264 discards alpha.
                    argb[64:80] = [0x40000000 | ((rgb & 0xFCFCFC) >> 2) for rgb in palette]
                    edge = [0] * 8 + [0x40404040] * 8
                    argb[80:96] = edge if tick & 32 else edge[::-1]
                pixels = struct.pack("<128I", *argb)
                assert gdi.StretchDIBits(dc, 0, 0, width, 180, 0, 0, 16, 8, pixels, bitmap, 0, 0xCC0020) > 0
                gdi.GdiFlush()
                if layered:
                    assert u.UpdateLayeredWindow(hwnd, None, None, c.byref(w.SIZE(width, 180)), dc,
                                                 c.byref(w.POINT()), 0, bytes((0, 0, 255, 1)), 2)
            time.sleep(0.001)
    finally:
        mm.timeEndPeriod(1)
        if layered:
            gdi.SelectObject(dc, previous_bitmap)
            gdi.DeleteObject(surface)
            gdi.DeleteDC(dc)
        else:
            u.ReleaseDC(hwnd, dc)
        if audio:
            handle, header, _ = audio
            mm.waveOutReset(handle)
            mm.waveOutUnprepareHeader(handle, c.byref(header), c.sizeof(header))
            mm.waveOutClose(handle)
