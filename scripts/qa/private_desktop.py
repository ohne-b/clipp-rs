"""An inactive Win32 desktop, a tray receiver, and processes launched on it."""
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import subprocess as sp
import threading

from qa.scoped_engine import REPO
from qa.windows import NO_WINDOW, u

k = c.WinDLL("kernel32", use_last_error=True)
u.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, c.c_void_p, w.DWORD, w.DWORD, c.c_void_p]
u.CreateDesktopW.restype = w.HANDLE
u.SetThreadDesktop.argtypes = u.CloseDesktop.argtypes = [w.HANDLE]
u.GetThreadDesktop.argtypes = [w.DWORD]
u.GetThreadDesktop.restype = w.HANDLE
k.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
k.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
k.CloseHandle.argtypes = [w.HANDLE]
k.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
k.GetModuleHandleW.argtypes = [w.LPCWSTR]
k.GetModuleHandleW.restype = w.HMODULE


class StartupInfo(c.Structure):
    _fields_ = [
        ("cb", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR),
        *((name, w.DWORD) for name in ("x", "y", "cx", "cy", "xc", "yc", "fill", "flags")),
        ("show", w.WORD), ("reserved2", w.WORD), ("reserved3", c.c_void_p),
        ("stdin", w.HANDLE), ("stdout", w.HANDLE), ("stderr", w.HANDLE),
    ]


class ProcessInfo(c.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


WindowProcedure = c.WINFUNCTYPE(w.LPARAM, w.HWND, w.UINT, w.WPARAM, w.LPARAM)


class WindowClass(c.Structure):
    _fields_ = [
        ("style", w.UINT), ("proc", WindowProcedure), ("class_extra", c.c_int), ("window_extra", c.c_int),
        ("instance", w.HINSTANCE), ("icon", w.HICON), ("cursor", w.HANDLE), ("brush", w.HBRUSH),
        ("menu", w.LPCWSTR), ("name", w.LPCWSTR),
    ]


k.CreateProcessW.argtypes = [
    w.LPCWSTR, w.LPWSTR, c.c_void_p, c.c_void_p, w.BOOL, w.DWORD, c.c_void_p,
    w.LPCWSTR, c.POINTER(StartupInfo), c.POINTER(ProcessInfo),
]
u.RegisterClassW.argtypes = [c.POINTER(WindowClass)]
u.UnregisterClassW.argtypes = [w.LPCWSTR, w.HINSTANCE]
u.CreateWindowExW.argtypes = [w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD, *([c.c_int] * 4),
                              w.HWND, w.HMENU, w.HINSTANCE, c.c_void_p]
u.CreateWindowExW.restype = w.HWND
u.DefWindowProcW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.DefWindowProcW.restype = w.LPARAM


class PrivateTray:
    """A hidden receiver for Shell_NotifyIcon on the desktop without Explorer."""
    def __init__(self, desktop):
        self.ready = threading.Event()
        self.hwnd = None
        self.error = None
        self.acknowledgements = 0
        self.thread = threading.Thread(target=self.pump, args=(desktop,), daemon=True)
        self.thread.start()
        if not self.ready.wait(4) or self.error:
            raise RuntimeError(f"Could not start the private tray receiver: {self.error}")

    def pump(self, desktop):
        @WindowProcedure
        def procedure(hwnd, message, wparam, lparam):
            if message == 0x4A:
                self.acknowledgements += 1
                return 1
            if message == 2:
                u.PostQuitMessage(0)
                return 0
            return u.DefWindowProcW(hwnd, message, wparam, lparam)

        instance = k.GetModuleHandleW(None)
        name = "Shell_TrayWnd"
        window_class = WindowClass(0, procedure, 0, 0, instance, None, None, None, None, name)
        registered = False
        try:
            if not u.SetThreadDesktop(desktop) or not u.RegisterClassW(c.byref(window_class)):
                raise c.WinError(c.get_last_error())
            registered = True
            self.hwnd = u.CreateWindowExW(0, name, "clipp private QA notification receiver",
                                          0x80000000, 0, 0, 1, 1, None, None, instance, None)
            if not self.hwnd:
                raise c.WinError(c.get_last_error())
            self.ready.set()
            message = w.MSG()
            while u.GetMessageW(c.byref(message), None, 0, 0) > 0:
                u.TranslateMessage(c.byref(message))
                u.DispatchMessageW(c.byref(message))
        except Exception as error:
            self.error = repr(error)
        finally:
            self.ready.set()
            if registered:
                u.UnregisterClassW(name, instance)

    def close(self):
        if self.hwnd:
            u.PostMessageW(self.hwnd, 0x10, 0, 0)
        self.thread.join(3)


def spawn_private(desktop, args, *, env=None):
    argv = [str(arg) for arg in args]
    startup = StartupInfo()
    startup.cb = c.sizeof(startup)
    startup.desktop = desktop
    info = ProcessInfo()
    flags = NO_WINDOW
    environment = None
    if env is not None:
        entries = [f"{key}={env[key]}" for key in sorted(env, key=str.upper)]
        # The buffer supplies the second NUL required by CreateProcessW.
        environment = c.create_unicode_buffer("\0".join(entries) + "\0")
        flags |= 0x400  # CREATE_UNICODE_ENVIRONMENT
    ok = k.CreateProcessW(argv[0], c.create_unicode_buffer(sp.list2cmdline(argv)), None, None, False,
                          flags, environment, str(REPO), c.byref(startup), c.byref(info))
    if not ok:
        raise c.WinError(c.get_last_error())
    k.CloseHandle(info.thread)
    return info


def finish(info, timeout, kill=False):
    if k.WaitForSingleObject(info.process, round(timeout * 1000)) != 0:
        if kill:
            k.TerminateProcess(info.process, 1)
            k.WaitForSingleObject(info.process, 3000)
        else:
            raise TimeoutError(f"Private process {info.pid} did not exit")
    code = w.DWORD()
    k.GetExitCodeProcess(info.process, c.byref(code))
    k.CloseHandle(info.process)
    return code.value


@contextmanager
def private_desktop(name):
    """Attach this thread to an inactive desktop until its tray and callers finish."""
    first_desktop = u.GetThreadDesktop(k.GetCurrentThreadId())
    desktop = u.CreateDesktopW(name, None, None, 0, 0x1FF, None)
    if not desktop:
        raise c.WinError(c.get_last_error())
    tray = None
    try:
        if not u.SetThreadDesktop(desktop):
            raise c.WinError(c.get_last_error())
        tray = PrivateTray(desktop)
        yield "WinSta0\\" + name, tray
    finally:
        try:
            if tray:
                tray.close()
        finally:
            u.SetThreadDesktop(first_desktop)
            u.CloseDesktop(desktop)
