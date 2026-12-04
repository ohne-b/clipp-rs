"""Check update settings on an inactive Windows desktop using a scoped recorder fixture."""
import _winapi as api
import argparse
import ctypes as c
from ctypes import wintypes as w
import importlib.util
import json
import os
from pathlib import Path
import struct
import shutil
import tempfile
import threading

root = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("shell", root / "scripts/verify-shell-private.py")
shell = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shell)
from qa.private_desktop import finish, private_desktop, spawn_private, k
from qa.scoped_engine import ScopedEngine, sha, wait
from qa.windows import u, window

k.FlushFileBuffers.argtypes = k.DisconnectNamedPipe.argtypes = [w.HANDLE]
u.GetDlgItem.argtypes = [w.HWND, c.c_int]
u.GetDlgItem.restype = w.HWND
visit_child = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
u.EnumChildWindows.argtypes = [w.HWND, visit_child, w.LPARAM]



class Fixture:
    def __init__(self, *, auto=True, installed=True, configured=True, matches=True):
        self.lab = ScopedEngine(staged)
        place = staged if matches else staged.parent
        self.status = dict(
            phase="idle", version=None, downloaded=0, total=None, message="",
            installed=installed, install_dir=("\\\\?\\" + str(place.resolve())) if installed else None,
            can_install=installed and configured, auto_check=auto, allow_prereleases=False,
        )
        self.recording = False
        self.offline = False
        self.commands = []
        self.reject = False
        self.error = None
        self.pipe = api.CreateNamedPipe(self.lab.pipe, api.PIPE_ACCESS_DUPLEX, api.PIPE_WAIT | 8,
                                       api.PIPE_UNLIMITED_INSTANCES, 8192, 8192, 0, 0)
        self.thread = threading.Thread(target=self.serve, daemon=True)
        self.thread.start()

    def serve(self):
        try:
            while True:
                try:
                    api.ConnectNamedPipe(self.pipe)
                except OSError as error:
                    if error.winerror != api.ERROR_PIPE_CONNECTED:
                        raise
                try:
                    data, code = api.ReadFile(self.pipe, 4)
                    size, = struct.unpack("<I", data)
                    data = bytearray()
                    while len(data) < size:
                        chunk, code = api.ReadFile(self.pipe, size - len(data))
                        assert not code
                        data.extend(chunk)
                    command = json.loads(data)["body"]
                    response = self.reply(command)
                    data = json.dumps(dict(version=1, body=response)).encode()
                    api.WriteFile(self.pipe, struct.pack("<I", len(data)) + data)
                    k.FlushFileBuffers(self.pipe)
                finally:
                    k.DisconnectNamedPipe(self.pipe)
        except Exception as error:
            self.error = error

    def reply(self, command):
        op = command["op"]
        if op == "status":
            if self.offline:
                return {"Err": "The fixture recorder is offline"}
            return {"Ok": dict(pid=os.getpid(), settings={}, capture={"recording": self.recording},
                               last_event="Ready", library_revision=0, jobs=0, update=self.status)}
        if op == "sources":
            return {"Ok": {"targets": [], "desktop_audio": [], "microphones": []}}
        if op == "browse":
            return {"Ok": {"clips": [], "total": 0}}
        self.commands.append(command.copy())
        if op == "check_for_updates":
            if self.reject:
                self.reject = False
                return {"Err": "The fixture rejected the update check"}
            if self.status["phase"] == "idle":
                self.status.update(phase="up_to_date")
            else:
                self.status.update(phase="available", version="0.2.0-beta.3", message="")
        elif op == "set_auto_update_check":
            self.status.update(auto_check=command["enabled"])
        elif op == "set_update_channel":
            self.status.update(allow_prereleases=command["allow_prereleases"], phase="idle", version=None)
        elif op == "download_update":
            self.status.update(phase="downloading", downloaded=2 * 1024**2, total=None, message="")
        elif op == "cancel_update":
            self.status.update(phase="cancelled")
        elif op == "install_update":
            self.status.update(phase="installing")
        else:
            raise AssertionError(command)
        return {"Ok": None}

    def count(self, op):
        return sum(command["op"] == op for command in self.commands)


def click(desk, hwnd, label):
    shell.inspect(desk, hwnd, label)


def toggle(desk, hwnd, label):
    rows = shell.inspect(desk, hwnd)
    control = next(row for row in rows if row["name"] == label and row["enabled"] and
                   not row["kind"].endswith(".Text"))
    shell.posted_click(desk, hwnd, label, control["kind"])


def modal(hwnd, title, action):
    dialog = wait(lambda: u.FindWindowW("#32770", title))
    owner = w.DWORD()
    u.GetWindowThreadProcessId(dialog, c.byref(owner))
    expected = w.DWORD()
    u.GetWindowThreadProcessId(hwnd, c.byref(expected))
    assert owner.value == expected.value
    labels = []

    @visit_child
    def find_text(child, _):
        label = c.create_unicode_buffer(512)
        written = c.c_size_t()
        if u.SendMessageTimeoutW(child, 0xD, len(label), c.addressof(label), 2, 1000, c.byref(written)):
            labels.append(label.value)
        return True

    u.EnumChildWindows(dialog, find_text, 0)
    control = u.GetDlgItem(dialog, action)
    assert control and u.PostMessageW(dialog, 0x111, action, control)
    return labels


def launch(desk, fixture, *, settings=True):
    process = spawn_private(desk, [app], env=fixture.lab.env)
    try:
        hwnd = wait(lambda: window(process.pid, marker="ClippRS.Dashboard." + fixture.lab.scope))
        if settings:
            shell.wait_names(desk, hwnd, "Settings", "Record session")
            click(desk, hwnd, "Settings")
            shell.wait_names(desk, hwnd, "Capture settings")
        return process, hwnd
    except BaseException:
        finish(process, 0, kill=True)
        raise


def close(process, hwnd):
    posted = u.PostMessageW(hwnd, 0x10, 0, 0)
    code = finish(process, 6 if posted else 0, kill=True)
    assert posted and code == 0, f"Dashboard close returned {code}"


def go_to_updates(desk, hwnd):
    shell.wait_names(desk, hwnd, "Updates & installation")
    click(desk, hwnd, "Updates & installation")
    shell.wait_names(desk, hwnd, "UPDATES", "Installation", "Uninstall…",
                     "Check for updates on launch", "Include prereleases")


def installed(desk, report):
    fixture = Fixture()
    process, hwnd = launch(desk, fixture)
    try:
        go_to_updates(desk, hwnd)
        shell.wait_names(desk, hwnd, "You're up to date")
        assert fixture.count("check_for_updates") == 1
        report["images"].append(shell.capture(hwnd, local / "installed-current.png"))
        click(desk, hwnd, "Go back")
        shell.wait_names(desk, hwnd, "Capture target")
        click(desk, hwnd, "Go forward")
        shell.wait_names(desk, hwnd, "Uninstall…")
        toggle(desk, hwnd, "Check for updates on launch")
        wait(lambda: not fixture.status["auto_check"])
        toggle(desk, hwnd, "Include prereleases")
        wait(lambda: fixture.status["allow_prereleases"])
        assert fixture.count("check_for_updates") == 1
        report["checks"].append("One startup check, history, and both update preferences")

        fixture.reject = True
        click(desk, hwnd, "Check for updates")
        shell.wait_names(desk, hwnd, "The fixture rejected the update check")
        click(desk, hwnd, "Check for updates")
        shell.wait_names(desk, hwnd, "You're up to date")
        click(desk, hwnd, "Check for updates")
        shell.wait_names(desk, hwnd, "Download", "v0.2.0-beta.3 is available")
        click(desk, hwnd, "Download")
        shell.wait_names(desk, hwnd, "Cancel download", "2.0 MiB downloaded")
        fixture.status.update(downloaded=4 * 1024**2, total=8 * 1024**2)
        shell.wait_names(desk, hwnd, "4.0 / 8.0 MiB (50%)")
        report["images"].append(shell.capture(hwnd, local / "installed-downloading.png"))
        size = w.RECT()
        assert u.GetWindowRect(hwnd, c.byref(size))
        flags = 0x16  # SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE
        scale = u.GetDpiForWindow(hwnd) / 96
        assert u.SetWindowPos(hwnd, None, 0, 0, round(910 * scale), size.bottom - size.top, flags)
        shell.wait_names(desk, hwnd, "Cancel download", "4.0 / 8.0 MiB (50%)", "Uninstall…")
        report["images"].append(shell.capture(hwnd, local / "installed-downloading-minimum.png"))
        assert u.SetWindowPos(hwnd, None, 0, 0, size.right - size.left, size.bottom - size.top, flags)
        click(desk, hwnd, "Cancel download")
        shell.wait_names(desk, hwnd, "Retry download", "Update cancelled")
        click(desk, hwnd, "Retry download")
        shell.wait_names(desk, hwnd, "Cancel download")
        fixture.status.update(phase="error", message="The download timed out")
        shell.wait_names(desk, hwnd, "Retry download", "The download timed out")
        report["images"].append(shell.capture(hwnd, local / "installed-error.png"))
        click(desk, hwnd, "Retry download")
        shell.wait_names(desk, hwnd, "Cancel download")
        fixture.status.update(phase="ready")
        fixture.recording = True
        shell.wait_names(desk, hwnd, "Install and restart", "Ready to install v0.2.0-beta.3", "Stop recording")
        report["images"].append(shell.capture(hwnd, local / "installed-ready.png"))
        report["checks"].append("Manual check, IPC error, known/unknown progress, cancel and retry")

        click(desk, hwnd, "Uninstall…")
        text = modal(hwnd, "Open clipp-rs uninstaller", 2)
        assert any("Quit clipp-rs from the system tray" in line for line in text), text
        click(desk, hwnd, "Uninstall…")
        modal(hwnd, "Open clipp-rs uninstaller", 1)
        shell.wait_names(desk, hwnd, "Could not verify the registered clipp-rs installation")
        click(desk, hwnd, "Install and restart")
        text = modal(hwnd, "Install update and restart", 2)
        assert any("finish any recordings in progress" in line for line in text), text
        assert fixture.count("install_update") == 0
        click(desk, hwnd, "Install and restart")
        modal(hwnd, "Install update and restart", 1)
        wait(lambda: fixture.count("install_update") == 1)
        shell.wait_names(desk, hwnd, "Preparing to install and restart…")
        assert fixture.recording
        report["checks"].append("Tray Quit reminder and explicit recording-aware installation confirmation")
        assert not fixture.error, fixture.error
    finally:
        close(process, hwnd)


def other_copies(desk, report):
    for fixture, shows_updates in (
        (Fixture(installed=False), False), (Fixture(matches=False), False),
        (Fixture(configured=False), True), (Fixture(auto=False), True),
    ):
        process, hwnd = launch(desk, fixture)
        try:
            rows = shell.inspect(desk, hwnd)
            if not shows_updates:
                click(desk, hwnd, "Updates & installation")
                rows = shell.wait_names(desk, hwnd, "UPDATES", "Release notes", "Check for updates")
                assert not any(row["name"] == "Uninstall…" for row in rows)
                assert not next(row["enabled"] for row in rows if row["name"] == "Check for updates")
            elif not fixture.status["can_install"]:
                go_to_updates(desk, hwnd)
                rows = shell.wait_names(desk, hwnd, "Update checking is unavailable")
                assert not next(row["enabled"] for row in rows if row["name"] == "Check for updates")
                assert next(row["enabled"] for row in rows if row["name"] == "Uninstall…")
                report["images"].append(shell.capture(hwnd, local / "installed-unconfigured.png"))
            else:
                go_to_updates(desk, hwnd)
                shell.wait_names(desk, hwnd, "Ready to check for updates")
            assert fixture.count("check_for_updates") == 0
            assert not fixture.error, fixture.error
        finally:
            close(process, hwnd)
    report["checks"].append("Portable and mismatched copies show manual updates; unsigned installs keep Uninstall; opted-out launches skip checking")


def activation(desk, report):
    assert not (staged / "clipp-engine.exe").exists()
    fixture = Fixture()
    fixture.offline = True
    fixture.status.update(phase="up_to_date")
    process, hwnd = launch(desk, fixture, settings=False)
    try:
        rows = shell.wait_names(desk, hwnd, "Connect recorder")
        assert next(row["enabled"] for row in rows if row["name"] == "Connect recorder")
        assert fixture.count("check_for_updates") == 0
        fixture.offline = False
        duplicate = spawn_private(desk, [app], env=fixture.lab.env)
        assert finish(duplicate, 5, kill=True) == 0
        shell.wait_names(desk, hwnd, "Capture source")
        wait(lambda: fixture.count("check_for_updates") == 1)
        click(desk, hwnd, "Settings")
        go_to_updates(desk, hwnd)
        shell.wait_names(desk, hwnd, "v0.2.0-beta.3 is available")
        assert fixture.count("check_for_updates") == 1
        assert not fixture.error, fixture.error
    finally:
        close(process, hwnd)
    report["checks"].append("Reopening an offline dashboard reconnects and checks once from UpToDate")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run dashboard verification without Python optimization.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dashboard", type=Path, default=root / "dist/clipp-rs/clipp-dashboard.exe")
    parser.add_argument("--out", type=Path, default=root / "target/update-settings")
    args = parser.parse_args()
    local = args.out.resolve()
    local.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clipp-update-view-") as scratch:
        staged = Path(scratch)
        app = staged / "clipp-dashboard.exe"
        shutil.copyfile(args.dashboard, app)
        report = {
            "checks": [], "images": [], "transport": "scoped named pipe fixture",
            "desktop": "inactive Win32", "dashboard_sha256": sha(app),
        }
        with private_desktop("clipp-updates-" + str(os.getpid())) as (desk, _):
            try:
                installed(desk, report)
                other_copies(desk, report)
                activation(desk, report)
                report["passed"] = True
            finally:
                (local / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
