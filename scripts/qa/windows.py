"""Window lookup shared by the Windows QA fixtures."""
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path

NO_WINDOW = 0x08000000

u = c.WinDLL("user32", use_last_error=True)
u.FindWindowW.argtypes = [w.LPCWSTR, w.LPCWSTR]
u.FindWindowW.restype = w.HWND
u.FindWindowExW.argtypes = [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR]
u.FindWindowExW.restype = w.HWND
u.GetPropW.argtypes = [w.HWND, w.LPCWSTR]
u.GetPropW.restype = w.HWND
u.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
u.IsWindowVisible.argtypes = [w.HWND]
u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]


def process_image(hwnd):
    """Return the executable that owns a window, if it is still running."""
    pid = w.DWORD()
    u.GetWindowThreadProcessId(hwnd, c.byref(pid))
    k = c.WinDLL("kernel32", use_last_error=True)
    k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.OpenProcess.restype = w.HANDLE
    k.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
    k.CloseHandle.argtypes = [w.HANDLE]
    process = k.OpenProcess(0x1000, False, pid.value)
    if process:
        try:
            length = w.DWORD(32768)
            path = c.create_unicode_buffer(length.value)
            if k.QueryFullProcessImageNameW(process, 0, path, c.byref(length)):
                return Path(path.value)
        finally:
            k.CloseHandle(process)
    return None


def window(pid, *, marker=None):
    """Find a visible process window or a window with the specified marker."""
    result = []

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def visit(hwnd, _):
        owner = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if pid is None or owner.value == pid:
            matches = u.GetPropW(hwnd, marker) if marker else u.IsWindowVisible(hwnd)
            if matches:
                result.append(hwnd)
        return True

    u.EnumWindows(visit, 0)
    return result[0] if result else None
