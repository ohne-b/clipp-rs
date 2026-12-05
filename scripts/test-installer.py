"""Verify the clipp-rs Windows setup on an inactive private desktop."""
import argparse
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import tempfile
import time
import tomllib
import uuid
import winreg

from qa.private_desktop import finish, k, private_desktop, spawn_private
from qa.scoped_engine import REPO, ScopedEngine, sha, wait
from qa.windows import NO_WINDOW, u, window

DIST = REPO / "dist"
PORTABLE = DIST / "clipp-rs"
CURRENT_VERSION = r"Software\Microsoft\Windows\CurrentVersion"
INSTALL_METADATA = {"Uninstall.exe", ".clipp-rs-install.ini"}
POWERSHELL = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"

u.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
WindowVisitor = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
u.EnumWindows.argtypes = [WindowVisitor, w.LPARAM]
u.EnumChildWindows.argtypes = [w.HWND, WindowVisitor, w.LPARAM]
u.GetDlgCtrlID.argtypes = u.IsWindowEnabled.argtypes = [w.HWND]
u.GetParent.argtypes = [w.HWND]
u.GetParent.restype = w.HWND
u.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT,
                                  c.POINTER(c.c_size_t)]
u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
u.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
u.SetThreadDpiAwarenessContext.argtypes = [c.c_void_p]
u.SetThreadDpiAwarenessContext.restype = c.c_void_p
k.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p, w.DWORD, w.DWORD, w.HANDLE]
k.CreateFileW.restype = w.HANDLE
k.GetShortPathNameW.argtypes = [w.LPCWSTR, w.LPWSTR, w.DWORD]
k.GetShortPathNameW.restype = w.DWORD
msi = c.WinDLL("msi", use_last_error=True)
msi.MsiQueryProductStateW.argtypes = [w.LPCWSTR]
msi.MsiGetProductInfoW.argtypes = [w.LPCWSTR, w.LPCWSTR, w.LPWSTR, c.POINTER(w.DWORD)]
gdi = c.WinDLL("gdi32", use_last_error=True)
gdi.CreateCompatibleDC.argtypes = [w.HDC]
gdi.CreateCompatibleDC.restype = w.HDC
gdi.CreateDIBSection.argtypes = [w.HDC, c.c_void_p, w.UINT, c.POINTER(c.c_void_p), w.HANDLE, w.DWORD]
gdi.CreateDIBSection.restype = w.HBITMAP
gdi.SelectObject.argtypes = [w.HDC, w.HANDLE]
gdi.SelectObject.restype = w.HANDLE
gdi.DeleteObject.argtypes = gdi.DeleteDC.argtypes = [w.HANDLE]


def send(hwnd, message, value=0, param=0):
    result = c.c_size_t()
    c.set_last_error(0)
    if not u.SendMessageTimeoutW(hwnd, message, value, param, 2, 2000, c.byref(result)):
        raise OSError(f"Wizard control did not respond to {message:#x} (Win32 {c.get_last_error()})")
    return result.value


def caption(hwnd):
    label = c.create_unicode_buffer(2048)
    send(hwnd, 0xD, len(label), c.addressof(label))  # WM_GETTEXT
    return label.value


def window_class(hwnd):
    name = c.create_unicode_buffer(64)
    u.GetClassNameW(hwnd, name, len(name))
    return name.value


def matching_windows(root, kind, label=None, pid=None):
    matches = []

    @WindowVisitor
    def visit(hwnd, _):
        owner = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if ((pid is None or pid == owner.value) and u.IsWindowVisible(hwnd)
                and window_class(hwnd) == kind):
            matches.append(hwnd)
        return True

    if root is None:
        u.EnumWindows(visit, 0)
    else:
        u.EnumChildWindows(root, visit, 0)
    if label is not None:
        labeled = []
        for hwnd in matches:
            try:
                if label == caption(hwnd).replace("&", ""):
                    labeled.append(hwnd)
            except OSError:
                continue  # The wizard can destroy a page while enumerating its controls.
        return labeled
    return matches


def control(hwnd, kind, label=None, *, timeout=16):
    return wait(lambda: next(iter(matching_windows(hwnd, kind, label)), None), timeout=timeout)


def wizard_window(pid):
    def welcome():
        return next((hwnd for hwnd in matching_windows(None, "#32770", pid=pid)
                     if matching_windows(hwnd, "Button", "Next >")), None)
    return wait(welcome)


def press(hwnd, label):
    button = control(hwnd, "Button", label)
    wait(lambda: u.IsWindowEnabled(button))
    # Post the native button notification to the wizard on its own desktop.
    assert u.PostMessageW(u.GetParent(button), 0x111, u.GetDlgCtrlID(button), button)


def set_folder(edit, folder):
    value = c.create_unicode_buffer(str(folder))
    assert send(edit, 0xC, 0, c.addressof(value))  # WM_SETTEXT
    assert Path(caption(edit)) == folder


def capture(hwnd, path):
    rect = w.RECT()
    dpi = u.SetThreadDpiAwarenessContext(c.c_void_p(-4))
    try:
        assert u.GetWindowRect(hwnd, c.byref(rect))
    finally:
        if dpi:
            u.SetThreadDpiAwarenessContext(dpi)
    width, height = rect.right - rect.left, rect.bottom - rect.top
    assert 400 <= width <= 2400 and 280 <= height <= 1800, (width, height)
    dc = gdi.CreateCompatibleDC(None)
    assert dc
    bits = c.c_void_p()
    header = c.create_string_buffer(struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0))
    bitmap = gdi.CreateDIBSection(dc, header, 0, c.byref(bits), None, 0)
    assert bitmap and bits.value
    previous = gdi.SelectObject(dc, bitmap)
    try:
        # PW_RENDERFULLCONTENT includes the standard non-client window frame.
        assert u.PrintWindow(hwnd, dc, 2)
        pixels = c.string_at(bits, width * height * 4)
        assert len({pixels[pos:pos + 3] for pos in range(0, len(pixels), 116)}) > 16
        sp.run([PORTABLE / "media/ffmpeg.exe", "-loglevel", "error", "-f", "rawvideo",
                "-pixel_format", "bgra", "-video_size", f"{width}x{height}", "-i", "pipe:0",
                "-frames:v", "1", "-pix_fmt", "rgb24", "-y", path],
               input=pixels, check=True, creationflags=NO_WINDOW)
    finally:
        gdi.SelectObject(dc, previous)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(dc)
    return {"file": path.name, "width": width, "height": height}


@contextmanager
def process(desktop, *args, env=None):
    child = spawn_private(desktop, args, env=env)
    try:
        yield child
    finally:
        if child.process:
            finish(child, 1, kill=True)


def exit_code(child, timeout=90):
    code = finish(child, timeout)
    child.process = None
    return code


def quiet(desktop, exe, *flags, destination=None, env=None):
    args = [exe, "/S", *flags]
    if destination:
        # NSIS consumes the unquoted command-line tail as the destination.
        args.extend(("/D=" + str(destination)).split(" "))
    with process(desktop, *args, env=env) as child:
        return exit_code(child)


def powershell(source):
    command = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; " + source
    return sp.check_output([POWERSHELL, "-NoProfile", "-NonInteractive", "-Command", command],
                           creationflags=NO_WINDOW, encoding="utf-8").strip()


def ps_path(path):
    return "'" + str(path).replace("'", "''") + "'"


def registry(key):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, access=winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as handle:
            return dict(winreg.EnumValue(handle, index)[:2] for index in range(winreg.QueryInfoKey(handle)[1]))
    except FileNotFoundError:
        return {}


@contextmanager
def temporary_registry_value(key, name, value):
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key,
                        access=winreg.KEY_READ | winreg.KEY_SET_VALUE | winreg.KEY_WOW64_64KEY) as handle:
        original, kind = winreg.QueryValueEx(handle, name)
        winreg.SetValueEx(handle, name, 0, kind, value)
        try:
            yield
        finally:
            if name in registry(key):
                winreg.SetValueEx(handle, name, 0, kind, original)


def verify_link(path, dashboard):
    assert path.is_file(), path.name
    shortcut = json.loads(powershell(
        "$ErrorActionPreference='Stop'; $s=(New-Object -ComObject WScript.Shell).CreateShortcut("
        + ps_path(path) + "); [ordered]@{target=$s.TargetPath; arguments=$s.Arguments; "
        "workingDirectory=$s.WorkingDirectory} | ConvertTo-Json -Compress"
    ))
    assert Path(shortcut["target"]) == dashboard and not shortcut["arguments"], path.name
    assert Path(shortcut["workingDirectory"]) == dashboard.parent, path.name


def manifest():
    return {name: digest for digest, name in
            (line.split("  ", 1) for line in (PORTABLE / "SHA256SUMS").read_text(encoding="utf-8-sig").splitlines())}


def verify_payload(folder, expected):
    files = {path.relative_to(folder).as_posix() for path in folder.rglob("*") if path.is_file()}
    installed = expected.keys() | INSTALL_METADATA
    assert files == installed, sorted(files.symmetric_difference(installed))
    for name, digest in expected.items():
        assert sha(folder / name) == digest, name


def msi_product_name(product):
    name = c.create_unicode_buffer(256)
    size = w.DWORD(len(name))
    assert msi.MsiGetProductInfoW(product, "InstalledProductName", name, c.byref(size)) == 0
    return name.value


def directory_page(hwnd, *, components=None):
    press(hwnd, "Next >")
    control(hwnd, "SysTreeView32")
    if components:
        components()
    press(hwnd, "Next >")
    return control(hwnd, "Edit")


def browse_parent(hwnd, pid, edit, parent):
    set_folder(edit, parent)
    press(hwnd, "Browse...")
    browser = wait(lambda: next((dialog for dialog in matching_windows(None, "#32770", pid=pid)
                                 if dialog != hwnd and matching_windows(dialog, "SysTreeView32")
                                 and matching_windows(dialog, "Button", "OK")), None))
    press(browser, "OK")
    wait(lambda: not u.IsWindowVisible(browser))
    return Path(caption(edit))


def production_setup(desktop, setup, out, report, default, *, screenshots):
    arp_key = CURRENT_VERSION + r"\Uninstall\clipp-rs"
    run_key = CURRENT_VERSION + r"\Run"
    before = registry(arp_key)
    startup = registry(run_key).get("clipp-rs")
    with tempfile.TemporaryDirectory(prefix="clipp installer ") as temp:
        long_path = Path(temp).resolve()
        short_path = c.create_unicode_buffer(260)
        length = k.GetShortPathNameW(str(long_path), short_path, len(short_path))
        assert 0 < length < len(short_path)
        assert Path(short_path.value).samefile(long_path)
        report["verification_temp_short_alias"] = Path(short_path.value) != long_path
        env = dict(os.environ, TMP=short_path.value, TEMP=short_path.value)
        code = quiet(desktop, setup, "/VERIFYONLY", env=env)
        assert code == 0, f"Setup verification exited with {code}"
        child = long_path / "extraction folder"
        child.mkdir()
        # Deny directory listing on the disposable parent only. Children retain their own ACLs.
        acl = ["icacls.exe", str(long_path)]
        sp.run([*acl, "/deny", "*S-1-1-0:(RD)"], check=True, stdout=sp.DEVNULL)
        try:
            env = dict(os.environ, TMP=str(child), TEMP=str(child))
            code = quiet(desktop, setup, "/VERIFYONLY", env=env)
            assert code == 0, f"Setup verification under a traverse-only parent exited with {code}"
        finally:
            sp.run([*acl, "/remove:d", "*S-1-1-0"], check=True, stdout=sp.DEVNULL)
    assert registry(arp_key) == before and registry(run_key).get("clipp-rs") == startup
    report["checks"].append("The production setup verified its embedded payload.")
    if not screenshots:
        return
    with process(desktop, setup) as child:
        hwnd = wizard_window(child.pid)
        assert "clipp-rs" in caption(hwnd).casefold()
        report["images"].append(capture(hwnd, out / "welcome.png"))
        edit = directory_page(hwnd, components=lambda: report["images"].append(
            capture(hwnd, out / "components.png")
        ))
        assert Path(caption(edit)) == Path(before.get("InstallLocation") or default)
        report["default_program_path"] = r"%LOCALAPPDATA%\Programs\clipp-rs"
        report["default_data_path"] = r"%LOCALAPPDATA%\clipp-rs"
        assert browse_parent(hwnd, child.pid, edit, default.parent) == default
        report["checks"].append("Browse selected the per-user Programs folder and displayed its clipp-rs subfolder.")
        # Keep the window intact while keeping the local account name out of the evidence.
        set_folder(edit, Path(default.anchor) / "Users/Example/AppData/Local/Programs/clipp-rs")
        report["images"].append(capture(hwnd, out / "directory.png"))
        report["directory_image_path"] = "Example path shown after checking the wizard's actual default"
        press(hwnd, "Cancel")
        deadline = time.monotonic() + 10
        while k.WaitForSingleObject(child.process, 50) == 258:
            assert time.monotonic() < deadline, "Setup did not close after Cancel"
            for dialog in matching_windows(None, "#32770", pid=child.pid):
                if dialog != hwnd and matching_windows(dialog, "Button", "Yes"):
                    press(dialog, "Yes")
                    break
        report["production_cancel_exit_code"] = exit_code(child)
    assert report["production_cancel_exit_code"] != 0
    assert registry(arp_key) == before and registry(run_key).get("clipp-rs") == startup
    report["checks"].append("Production welcome, components and directory shown. Cancel left HKCU registration unchanged.")


def install_wizard(desktop, setup, folder, token, *, blocked_by=None, update=False):
    with process(desktop, setup, *(["/UPDATE"] if update else []), env=dict(os.environ, CLIPP_SCOPE=token)) as child:
        hwnd = wizard_window(child.pid)
        if update:
            press(hwnd, "Next >")
            control(hwnd, "SysTreeView32")
            # With no destination to choose, NSIS starts the update from Components.
            press(hwnd, "Install" if matching_windows(hwnd, "Button", "Install") else "Next >")
        else:
            edit = directory_page(hwnd)
            assert Path(caption(edit)) == folder
        if blocked_by:
            with lock_file(blocked_by):
                press(hwnd, "Install")
                retry = wait(lambda: next((dialog for dialog in matching_windows(None, "#32770", pid=child.pid)
                                           if dialog != hwnd and matching_windows(dialog, "Button", "Retry")), None))
            press(retry, "Retry")
        elif not update:
            system_programs = Path(os.environ["ProgramW6432"])
            if c.windll.shell32.IsUserAnAdmin():
                set_folder(edit, system_programs)
                protected = system_programs
            else:
                protected = browse_parent(hwnd, child.pid, edit, system_programs)
                assert protected == system_programs / folder.name and not protected.exists()
            for answer, expected in (("No", protected), ("Yes", folder)):
                press(hwnd, "Install")
                prompt = wait(lambda: next((dialog for dialog in matching_windows(None, "#32770", pid=child.pid)
                                            if dialog != hwnd and matching_windows(dialog, "Button", "Yes")), None))
                assert any(str(folder) in caption(label) for label in matching_windows(prompt, "Static"))
                press(prompt, answer)
                wait(lambda: not u.IsWindowVisible(prompt) and Path(caption(edit)) == expected)
            # Users can also paste the Programs parent directly in the edit box.
            set_folder(edit, folder.parent)
            press(hwnd, "Install")
        control(hwnd, "Button", "Finish", timeout=90)
        # Clear any optional launch checkbox before invoking Finish.
        for button in matching_windows(hwnd, "Button"):
            if send(button, 0xF0):  # BM_GETCHECK
                send(button, 0xF1)  # BM_SETCHECK, BST_UNCHECKED
                assert send(button, 0xF0) == 0
        press(hwnd, "Finish")
        assert exit_code(child) == 0


def smoke_installed(desktop, tray, folder, report):
    lab = ScopedEngine()
    lab.root.mkdir(parents=True)
    try:
        (lab.root / "update-settings.json").write_text('{"auto_check":false}', encoding="utf-8")
        previous_acknowledgements = tray.acknowledgements
        with process(desktop, folder / "clipp-engine.exe", "--background", env=lab.env) as engine:
            status = wait(lambda: lab.cmd("status"))
            engine_tray = u.FindWindowW("ClippRS.Tray." + lab.scope, None)
            owner = w.DWORD()
            assert engine_tray and u.GetWindowThreadProcessId(engine_tray, c.byref(owner))
            assert status["pid"] == engine.pid == owner.value and tray.acknowledgements > previous_acknowledgements
            assert not status["capture"]["active"] and not status["settings"]["replay_enabled"]
            assert not status.get("update", {}).get("auto_check")
            try:
                with process(desktop, folder / "clipp-dashboard.exe", env=lab.env) as dashboard:
                    hwnd = wait(lambda: window(dashboard.pid, marker="ClippRS.Dashboard." + lab.scope))
                    assert u.PostMessageW(hwnd, 0x10, 0, 0)  # WM_CLOSE
                    assert exit_code(dashboard, 15) == 0
                after_close = lab.cmd("status")["pid"]
                assert after_close == engine.pid
            finally:
                assert u.PostMessageW(engine_tray, 0x111, 4, 0)  # WM_COMMAND, tray Quit
                assert exit_code(engine, 15) == 0
    finally:
        lab.clean()
    report["installed_runtime"] = {"scope": lab.scope, "engine_pid": engine.pid,
                                   "engine_pid_after_dashboard_close": after_close}
    report["checks"].append("Installed dashboard connected to the idle scoped engine. Closing it kept the same engine PID until tray Quit.")


@contextmanager
def lock_file(path):
    handle = k.CreateFileW(str(path), 0xC0000000, 0, None, 4, 0x80, None)
    if handle == c.c_void_p(-1).value:
        raise c.WinError(c.get_last_error())
    try:
        yield
    finally:
        k.CloseHandle(handle)


def uninstall(desktop, folder, staging, *flags, tail_flags=()):
    with tempfile.TemporaryDirectory(dir=staging) as work:
        # NSIS normally does this itself before launching a detached uninstaller.
        exe = shutil.copyfile(folder / "Uninstall.exe", Path(work) / "Uninstall.exe")
        tail = ("_?=" + str(folder)).split(" ")
        with process(desktop, exe, "/S", *flags, *tail, *tail_flags) as child:
            return exit_code(child)


def isolated_install(desktop, setup, newer, token, locations, expected, report, *, tray):
    local, desktop_dir, programs = locations
    slug = "clipp-rs-" + token
    folder = local / "Programs" / slug
    data = local / slug
    moved = local / "Programs" / (slug + " moved")
    unrelated = local / "Programs" / (slug + " protected")
    shell = local / "clipp-rs-installer-tests" / slug
    desktop_link = shell / "Desktop" / (slug + ".lnk")
    start_link = shell / "Programs" / (slug + ".lnk")
    real_links = [directory / (slug + ".lnk") for directory in (desktop_dir, programs)]
    shell_key = rf"Software\clipp-rs-installer-tests\{slug}"
    run_key = shell_key + r"\Run"
    setup_key = rf"Software\{slug}"
    pending_key = setup_key + r"\Setup"
    real_run_key = CURRENT_VERSION + r"\Run"
    arp = CURRENT_VERSION + rf"\Uninstall\{slug}"
    checks = report["checks"]
    assert all(not path.exists() for path in (folder, data, moved, unrelated, shell, *real_links))
    assert not registry(arp) and not registry(run_key) and not registry(pending_key)
    assert slug not in registry(real_run_key)

    def inactive_shell():
        assert not any(path.exists() for path in real_links)
        assert slug not in registry(real_run_key)

    def installed(destination, desktop_enabled, startup_enabled, *, version=report["version"]):
        inactive_shell()
        verify_payload(destination, expected)
        entry = registry(arp)
        assert Path(entry["InstallLocation"]) == destination and entry["DisplayVersion"] == version
        assert entry["VersionOrder"]
        assert (entry["Desktop"], entry["Startup"]) == (int(desktop_enabled), int(startup_enabled))
        uninstall_command = f'"{destination / "Uninstall.exe"}"'
        assert entry["UninstallString"] == uninstall_command
        assert entry["QuietUninstallString"] == uninstall_command + " /S"
        assert registry(arp + r"\Files") == {
            name.replace("/", "\\"): 1 for name in expected.keys() | INSTALL_METADATA
        }
        dashboard = destination / "clipp-dashboard.exe"
        verify_link(start_link, dashboard)
        if desktop_enabled:
            verify_link(desktop_link, dashboard)
        else:
            assert not desktop_link.exists()
        run = registry(run_key).get(slug)
        expected_run = f'"{destination / "clipp-engine.exe"}" --background' if startup_enabled else None
        assert run == expected_run, run
        product = entry["ProductCode"]
        assert uuid.UUID(product) != uuid.UUID(int=0)
        assert msi.MsiQueryProductStateW(product) == 5, "Windows Installer did not see the installed product"
        assert msi_product_name(product) == slug
        return product

    def removed(destination, product):
        inactive_shell()
        assert not destination.exists() and not registry(arp)
        assert not start_link.exists(), "The inert Start Menu link survived MSI uninstall"
        assert not desktop_link.exists(), "The inert desktop shortcut survived MSI uninstall"
        assert slug not in registry(run_key), "The inert sign-in entry survived MSI uninstall"
        assert msi.MsiQueryProductStateW(product) != 5, "Windows Installer still sees the uninstalled product"

    try:
        desktop_link.parent.mkdir(parents=True)
        collision = b"An unrelated item using the shortcut filename"
        desktop_link.write_bytes(collision)
        for system_programs in {Path(os.environ["ProgramW6432"]), Path(os.environ["ProgramFiles(x86)"])}:
            assert quiet(desktop, setup, destination=system_programs) == 740
        assert not folder.exists() and not registry(arp)
        checks.append("Selecting a system Program Files root returned the per-user installation error before installing.")
        assert quiet(desktop, setup, "/UPDATE") != 0
        assert not folder.exists() and not registry(arp)
        if tray is not None:
            install_wizard(desktop, setup, folder, token)
        else:
            result = quiet(desktop, setup)
            assert result == 0, f"Fresh silent setup exited with {result}"
        assert desktop_link.read_bytes() == collision
        desktop_link.unlink()
        installed(folder, False, False)
        checks.append("/UPDATE required an existing installation. Setup installed matching files with both options off.")
        if tray is not None:
            smoke_installed(desktop, tray, folder, report)

        marker = data / "media" / "fixture.mp4"
        marker.parent.mkdir(parents=True, exist_ok=True)
        sp.run([PORTABLE / "media/ffmpeg.exe", "-loglevel", "error", "-nostdin", "-f", "lavfi",
                "-i", "testsrc2=s=64x48:r=10", "-t", "0.5", "-c:v", "libx264",
                "-pix_fmt", "yuv420p", "-y", marker],
               creationflags=NO_WINDOW, check=True, timeout=20)
        settings = data / "settings.json"
        settings.write_text('{"installerQA":true}', encoding="utf-8")
        fixture = {path: sha(path) for path in (marker, settings)}

        # A matching target alone does not make a user's shortcut installer-owned.
        shutil.copyfile(start_link, desktop_link)
        foreign_link = sha(desktop_link)
        assert quiet(desktop, setup, "/DESKTOP=1") != 0
        assert sha(desktop_link) == foreign_link and registry(arp)["Desktop"] == 0
        desktop_link.unlink()
        # Match a per-user Desktop that grants inheritable Modify to BUILTIN\Users.
        sp.run(["icacls.exe", desktop_link.parent, "/grant", "*S-1-5-32-545:(OI)(CI)M"],
               creationflags=NO_WINDOW, check=True, capture_output=True, timeout=15)
        desktop_link.write_bytes(collision)
        assert quiet(desktop, setup, "/DESKTOP=1") != 0
        assert registry(arp)["Desktop"] == 0 and desktop_link.read_bytes() == collision
        desktop_link.unlink()
        result = quiet(desktop, setup, "/DESKTOP=1")
        assert result == 0, f"Setup with the writable inert Desktop exited with {result}"
        installed(folder, True, False)
        link_edit = f"$s=(New-Object -ComObject WScript.Shell).CreateShortcut({ps_path(desktop_link)}); "
        powershell(link_edit + "$s.Description='Installer QA customization'; $s.Save()")
        customized_hash = sha(desktop_link)
        assert quiet(desktop, setup, "/STARTUP=1") == 0
        installed(folder, True, True)
        if tray is None:
            assert quiet(desktop, setup, "/UPDATE") == 0
        else:
            install_wizard(desktop, setup, folder, token, update=True)
        installed(folder, True, True)
        assert sha(desktop_link) == customized_hash
        assert quiet(desktop, setup, "/UPDATE", destination=moved) != 0
        assert not moved.exists() and Path(registry(arp)["InstallLocation"]) == folder
        checks.append("Setup preserved an unrelated desktop item, then enabled the shortcut on a Desktop with Users Modify access. Sign-in stayed independent and /UPDATE kept both choices.")

        with lock_file(data / "engine.lock"):
            busy = quiet(desktop, setup, "/UPDATE")
            assert busy != 0
        if tray is not None:
            install_wizard(desktop, setup, folder, token, blocked_by=data / "engine.lock")
            retry = "The wizard's Retry worked"
        else:
            assert quiet(desktop, setup, "/UPDATE") == 0
            retry = "A subsequent silent update worked"
        current = installed(folder, True, True)
        checks.append(f"An exclusive recorder lock blocked silent update (exit {busy}). {retry} after releasing it.")

        unrelated.mkdir()
        unrelated_file = unrelated / "keep.mp4"
        shutil.copyfile(marker, unrelated_file)
        foreign_hash = sha(unrelated_file)
        forbidden_paths = {
            "a folder inside recorder data": data / "nested",
            "a folder inside the installed program": folder / "nested",
            "an unrelated nonempty directory": unrelated,
        }
        for description, forbidden in forbidden_paths.items():
            code = quiet(desktop, setup, destination=forbidden)
            recorded = Path(registry(arp)["InstallLocation"])
            assert code != 0, f"Setup accepted {description}; destination changed: {recorded != folder}"
            assert recorded == folder, description
        assert not (data / "nested").exists() and not (folder / "nested").exists()
        assert set(unrelated.iterdir()) == {unrelated_file} and sha(unrelated_file) == foreign_hash
        checks.append("Setup rejected data, nested, and unrelated nonempty destinations without altering them.")

        locations_key = arp + r"\Locations"
        assert Path(registry(locations_key)[current]) == folder
        with temporary_registry_value(locations_key, current, str(unrelated)):
            for operation in ("/UPDATE", "/UNINSTALL"):
                assert quiet(desktop, setup, operation) != 0, operation
            assert sha(unrelated_file) == foreign_hash
        assert installed(folder, True, True) == current
        checks.append("Setup refused to update or uninstall with a stale MSI location, and the unrelated MP4 was unchanged.")

        for prefix in ("/D=", "_?="):
            tail = (prefix + str(unrelated)).split(" ")
            exit_status = quiet(desktop, setup, "/UNINSTALL", "/REMOVEDATA=1", *tail, "/REMOVEDATA=0")
            assert exit_status != 0, f"Setup accepted conflicting erase options after {prefix}"
        assert uninstall(desktop, folder, setup.parent, "/REMOVEDATA=1", tail_flags=("/REMOVEDATA=0",)) != 0
        assert installed(folder, True, True) == current
        assert sha(unrelated_file) == foreign_hash and all(sha(path) == digest for path, digest in fixture.items())
        checks.append("Conflicting keep-data flags after directory arguments were rejected before uninstall or erase.")

        assert quiet(desktop, setup, destination=moved) == 0
        assert not folder.exists()
        before_upgrade = installed(moved, True, True)
        assert powershell(link_edit + "$s.Description") == "Installer QA customization"
        assert all(sha(path) == digest for path, digest in fixture.items())
        checks.append("Move removed the old program folder, retargeted shortcuts, and preserved the Desktop customization and data.")

        assert quiet(desktop, newer, "/UPDATE") == 0
        new_version = report["upgrade_version"]
        upgraded = installed(moved, True, True, version=new_version)
        assert upgraded != before_upgrade and msi.MsiQueryProductStateW(before_upgrade) != 5
        downgrade = quiet(desktop, setup, "/UPDATE")
        assert downgrade != 0 and installed(moved, True, True, version=new_version) == upgraded
        assert all(sha(path) == digest for path, digest in fixture.items())
        checks.append(f"MSI upgraded to {new_version}, retired the former ProductCode and refused the older setup (exit {downgrade}).")

        assert quiet(desktop, newer, "/DESKTOP=0", "/STARTUP=0") == 0
        disabled = installed(moved, False, False, version=new_version)
        checks.append("Reinstall disabled both optional shell entries.")

        assert uninstall(desktop, moved, setup.parent) == 0
        removed(moved, disabled)
        assert quiet(desktop, newer, "/UNINSTALL", "/REMOVEDATA=1") != 0
        assert all(sha(path) == digest for path, digest in fixture.items())
        checks.append("Default uninstall preserved recordings and settings. Setup refused a new erase request without a registered app.")

        # MSI has finished and the link is gone, but Setup could have exited before clearing its receipt.
        with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, pending_key, access=winreg.KEY_WRITE | winreg.KEY_WOW64_64KEY) as key:
            receipt = f"{disabled}|00000000-0000000000000000|{moved / 'clipp-dashboard.exe'}|{moved}|"
            winreg.SetValueEx(key, "DesktopReceipt", 0, winreg.REG_SZ, receipt)
        assert quiet(desktop, setup, "/UNINSTALL", "/REMOVEDATA=1") != 0
        assert registry(pending_key).get("DesktopReceipt") == receipt
        assert quiet(desktop, setup, "/UNINSTALL") == 0
        assert not registry(pending_key).get("DesktopReceipt")
        assert all(sha(path) == digest for path, digest in fixture.items())
        checks.append("A shortcut-only uninstall retry cleared the pending receipt and preserved the recording and settings.")

        assert quiet(desktop, setup, "/DESKTOP=1", "/STARTUP=1") == 0
        deleting = installed(folder, True, True)
        with lock_file(marker):
            erase = quiet(desktop, setup, "/UNINSTALL", "/REMOVEDATA=1")
            assert erase != 0 and marker.exists()
            assert sha(settings) == fixture[settings]
            removed(folder, deleting)
            intent = registry(pending_key)["EraseIdentity"]
            assert intent.startswith("committed ")
        with temporary_registry_value(pending_key, "EraseIdentity", "armed " + intent.removeprefix("committed ")):
            assert quiet(desktop, setup, "/UNINSTALL") != 0
            assert all(sha(path) == digest for path, digest in fixture.items())
        assert quiet(desktop, setup, "/UNINSTALL") == 0
        assert not data.exists() and not registry(pending_key).get("EraseIdentity")
        assert quiet(desktop, setup, "/UNINSTALL") != 0
        assert sha(unrelated_file) == foreign_hash
        checks.append(f"Opt-in uninstall left the locked MP4 intact (exit {erase}). Retry required committed MSI proof and then erased the authorized data.")
    finally:
        # Only clean locations proven unique before installing.
        leftover = registry(arp)
        if leftover:
            product = leftover["ProductCode"]
            assert msi_product_name(product) == slug
            if quiet(desktop, newer, "/UNINSTALL") != 0:
                # Clean a failed fixture through MSI even if the setup wrapper cannot remove it.
                installer = Path(os.environ["SystemRoot"]) / "System32/msiexec.exe"
                with process(desktop, installer, "/x", product, "/qn", "/norestart") as child:
                    assert exit_code(child) == 0, "Could not remove the isolated MSI after a QA failure"
            assert msi.MsiQueryProductStateW(product) != 5
        if data.exists():
            quiet(desktop, newer, "/UNINSTALL")
        for path in (folder, moved, unrelated, data, shell):
            if path.exists():
                assert path.resolve() == path, f"Unexpected path redirection for {path.name}"
                shutil.rmtree(path)
        for key in (run_key, shell_key, pending_key, setup_key):
            try:
                winreg.DeleteKeyEx(winreg.HKEY_CURRENT_USER, key)
            except FileNotFoundError:
                pass


def main():
    if not __debug__:
        raise RuntimeError("Run installer QA without Python optimization so its assertions are enabled.")
    # Windows PowerShell loads its own modules, even when CI starts Python from PowerShell 7.
    os.environ.pop("PSModulePath", None)
    with (REPO / "Cargo.toml").open("rb") as cargo:
        version = tomllib.load(cargo)["workspace"]["package"]["version"]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--setup", type=Path, default=DIST / f"clipp-rs-{version}-windows-x64-setup.exe",
                        help="production setup executable to verify and capture")
    parser.add_argument("--transactions-only", action="store_true", help="run silent installer transactions for CI")
    parser.add_argument("--out", type=Path, default=REPO / "target/installer-report")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    token = "qa-" + uuid.uuid4().hex[:12]
    work = REPO / "target/installer" / token
    setup = work / "clipp-rs-setup.exe"
    major, minor, patch = (int(part) for part in version.split("-", 1)[0].split("."))
    upgrade_version = f"{major}.{minor}.{patch + 1}"
    newer = work / f"clipp-rs-{upgrade_version}-setup.exe"
    assert not work.exists()
    report = {"version": version, "upgrade_version": upgrade_version, "scope": token,
              "backend": "Windows Installer (MSI)", "desktop": "Inactive Win32 desktop",
              "windows_build": sys.getwindowsversion().build, "checks": [], "images": []}
    try:
        production = args.setup.resolve()
        report["setup_sha256"] = sha(production)
        build = [POWERSHELL, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                 REPO / "scripts/build-setup.ps1", "-QaNamespace", token]
        for command in (build, [*build, "-QaVersion", upgrade_version]):
            result = sp.run(command, cwd=REPO, stdout=sp.PIPE, stderr=sp.STDOUT, creationflags=NO_WINDOW)
            if result.returncode:
                sys.stderr.buffer.write(result.stdout)
                result.check_returncode()
        report["qa_setup_sha256"] = sha(setup)
        report["qa_upgrade_setup_sha256"] = sha(newer)
        local = Path(os.environ["LOCALAPPDATA"]).resolve()
        powershell_locations = powershell(
            "[Environment]::GetFolderPath('DesktopDirectory'); [Environment]::GetFolderPath('Programs')"
        )
        desktop_dir, programs = map(Path, powershell_locations.splitlines())
        expected = manifest()
        expected["SHA256SUMS"] = sha(PORTABLE / "SHA256SUMS")
        assert sha(PORTABLE / "media/ffmpeg.exe") == expected["media/ffmpeg.exe"]
        report["verified_payload_files"] = len(expected)
        with private_desktop("clipp-installer-" + token) as (desktop, tray):
            wizard = not args.transactions_only
            production_setup(desktop, production, args.out, report, local / "Programs" / "clipp-rs",
                             screenshots=wizard)
            isolated_install(desktop, setup, newer, token, (local, desktop_dir, programs), expected, report,
                             tray=tray if wizard else None)
        assert sha(production) == report["setup_sha256"], "Production setup changed during verification"
        report["passed"] = True
    except Exception as error:
        report.update(passed=False, error=repr(error))
        raise
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        if work.exists():
            assert work.resolve() == work, "Unexpected path redirection for the isolated build"
            shutil.rmtree(work)


if __name__ == "__main__":
    main()
