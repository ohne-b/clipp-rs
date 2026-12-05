"""Window lookup shared by the Windows QA fixtures."""
import _winapi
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


def window_pid(hwnd):
    pid = w.DWORD()
    u.GetWindowThreadProcessId(hwnd, c.byref(pid))
    return pid.value


def process_image(pid):
    """Return the executable for a running process."""
    k = c.WinDLL("kernel32", use_last_error=True)
    k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.OpenProcess.restype = w.HANDLE
    k.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
    k.CloseHandle.argtypes = [w.HANDLE]
    process = k.OpenProcess(0x1000, False, pid)
    if process:
        try:
            length = w.DWORD(32768)
            path = c.create_unicode_buffer(length.value)
            if k.QueryFullProcessImageNameW(process, 0, path, c.byref(length)):
                return Path(path.value)
        finally:
            k.CloseHandle(process)
    return None


def process_exited(pid):
    try:
        process = _winapi.OpenProcess(_winapi.SYNCHRONIZE, False, pid)
    except OSError as exc:
        if exc.winerror == 87:  # ERROR_INVALID_PARAMETER: no such PID
            return True
        raise
    try:
        return _winapi.WaitForSingleObject(process, 0) == _winapi.WAIT_OBJECT_0
    finally:
        _winapi.CloseHandle(process)


def window(pid, *, marker=None):
    """Find a visible process window or a window with the specified marker."""
    result = []

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def visit(hwnd, _):
        if pid is None or window_pid(hwnd) == pid:
            matches = u.GetPropW(hwnd, marker) if marker else u.IsWindowVisible(hwnd)
            if matches:
                result.append(hwnd)
        return True

    u.EnumWindows(visit, 0)
    return result[0] if result else None
