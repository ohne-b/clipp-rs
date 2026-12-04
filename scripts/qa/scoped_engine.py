"""A fresh engine scope with a named pipe, process handles, and isolated storage."""
import _winapi
import csv
import hashlib
import json
import msvcrt
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import time
import uuid

from qa.windows import NO_WINDOW, u, window
from winmetrics import descendants, processes

REPO = Path(__file__).resolve().parents[2]


def wait(check, timeout=16):
    deadline = time.monotonic() + timeout
    error = None
    while time.monotonic() < deadline:
        try:
            result = check()
            if result:
                return result
        except (FileNotFoundError, OSError) as exc:
            error = exc
        time.sleep(.09)
    raise RuntimeError(f"Timed out waiting for {check.__name__}: {error or ''}")


def sha(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


class ScopedEngine:
    def __init__(self, bin_dir, *, audio=False, short=False):
        self.bin = bin_dir.resolve()
        self.audio = audio
        self.short = short
        self.scope = "verify-" + uuid.uuid4().hex[:12]
        self.env = dict(os.environ, CLIPP_SCOPE=self.scope, CLIPP_FIXTURE_SOUND="1" if audio and short else "0")
        self.root = Path(os.environ["LOCALAPPDATA"]) / "clipp-rs-tests" / self.scope
        whoami = sp.check_output(["whoami", "/user", "/fo", "csv", "/nh"], text=True)
        sid = next(csv.reader(whoami.splitlines()))[-1]
        self.pipe = rf"\\.\pipe\ClippRS-v1-{sid}-{self.scope}"
        self.engine = self.fixture = self.dash = None
        self.title = "clipp-rs signal " + self.scope

    def cmd(self, op, **kwargs):
        data = json.dumps(dict(version=1, body=dict(op=op, **kwargs))).encode()
        deadline = time.monotonic() + 1
        while True:
            try:
                handle = _winapi.CreateFile(
                    self.pipe, _winapi.GENERIC_READ | _winapi.GENERIC_WRITE, 0, 0,
                    _winapi.OPEN_EXISTING, 0, 0,
                )
                break
            except OSError as exc:
                if exc.winerror != _winapi.ERROR_PIPE_BUSY or time.monotonic() >= deadline:
                    raise
                time.sleep(.01)

        fd = msvcrt.open_osfhandle(handle, os.O_BINARY | os.O_RDWR)
        with os.fdopen(fd, "r+b", buffering=0) as pipe:
            pipe.write(struct.pack("<I", len(data)) + data)
            size, = struct.unpack("<I", pipe.read(4))
            if not 0 < size <= 262144:
                raise ValueError(f"Invalid engine reply size: {size}")
            data = bytearray()
            while len(data) < size:
                block = pipe.read(size - len(data))
                if not block:
                    raise EOFError("Engine disconnected")
                data.extend(block)
        reply = json.loads(data)["body"]
        if "Err" in reply:
            raise ValueError(reply["Err"])
        return reply["Ok"]

    def launch(self):
        """Start the engine from bin and wait for it to own this scope's pipe."""
        self.engine = sp.Popen([self.bin / "clipp-engine.exe", "--background"], env=self.env)
        wait(lambda: self.cmd("status")["pid"] == self.engine.pid)

    def make_fixture(self):
        self.fixture = sp.Popen(
            [sys.executable, REPO / "scripts/fixture.py", self.title],
            env=self.env, creationflags=NO_WINDOW,
        )
        return wait(lambda: window(self.fixture.pid))

    def dashboard(self, clip=None):
        command = [self.bin / "clipp-dashboard.exe"]
        if clip:
            command.extend(["--play", clip])
        self.dash = sp.Popen(command, env=self.env)
        return wait(lambda: window(self.dash.pid))

    def close_dash(self, crash=False):
        pid = self.dash.pid
        before = descendants(pid, processes())
        if crash:
            self.dash.kill()
        elif not u.PostMessageW(window(pid), 0x10, 0, 0):
            raise RuntimeError("Could not close the dashboard window")
        self.dash.wait(10)
        time.sleep(.15)
        remaining = sorted(before & processes().keys())
        assert not remaining, remaining
        self.dash = None
        return dict(event="dashboard crash" if crash else "dashboard close", pid=pid, remaining_pids=remaining)

    def configure(self, target, audio=False, enabled=True):
        settings = self.cmd("status")["settings"]
        settings.update(
            target=target, replay_enabled=enabled, replay_seconds=5 if self.short else 30,
            desktop_audio="default" if audio else "", microphone="",
            fps=60, width=1920, height=1080, bitrate_kbps=12000,
            save_hotkey="Ctrl+Alt+Shift+F10", session_hotkey="Ctrl+Alt+Shift+F11",
            bookmark_hotkey="Ctrl+Alt+Shift+F7",
        )
        self.cmd("configure", settings=settings)

    def clips(self, trashed=False):
        return self.cmd("list", trashed=trashed, offset=0, limit=48)

    def ready_clips(self, count):
        items = self.clips()
        if len(items) == count and all(clip["thumbnail"] for clip in items):
            return items
        return None

    def new_clip(self, kind, old, timeout=40):
        return wait(
            lambda: next((clip for clip in self.clips() if clip["kind"] == kind and clip["id"] not in old), None),
            timeout,
        )

    def quit(self):
        """Stop the engine through its tray, leaving the scope available for restart."""
        hwnd = u.FindWindowW("ClippRS.Tray." + self.scope, None)
        if not hwnd or not u.PostMessageW(hwnd, 0x111, 4, 0):
            raise RuntimeError("Could not quit the engine through its tray")
        if self.engine.wait(60) != 0:
            raise RuntimeError("Engine did not exit cleanly")

    def clean(self, keep=False):
        try:
            if self.dash and self.dash.poll() is None:
                try:
                    self.close_dash()
                except Exception:
                    if self.dash and self.dash.poll() is None:
                        self.dash.kill()
                        self.dash.wait()
                    raise
        finally:
            if self.engine and self.engine.poll() is None:
                try:
                    self.quit()
                except Exception:
                    self.engine.kill()
                    self.engine.wait()
            if self.fixture and self.fixture.poll() is None:
                hwnd = window(self.fixture.pid)
                if hwnd:
                    u.PostMessageW(hwnd, 0x10, 0, 0)
                try:
                    self.fixture.wait(3)
                except sp.TimeoutExpired:
                    self.fixture.kill()
                    self.fixture.wait()
            if (not keep and self.root.exists() and self.root.name == self.scope
                    and self.root.parent == Path(os.environ["LOCALAPPDATA"]) / "clipp-rs-tests"):
                shutil.rmtree(self.root)
