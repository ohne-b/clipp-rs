"""A fresh engine scope with a named pipe and isolated storage."""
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
import time
import uuid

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
    def __init__(self):
        self.scope = "verify-" + uuid.uuid4().hex[:12]
        self.env = dict(os.environ, CLIPP_SCOPE=self.scope)
        self.root = Path(os.environ["LOCALAPPDATA"]) / "clipp-rs-tests" / self.scope
        whoami = sp.check_output(["whoami", "/user", "/fo", "csv", "/nh"], text=True)
        sid = next(csv.reader(whoami.splitlines()))[-1]
        self.pipe = rf"\\.\pipe\ClippRS-v1-{sid}-{self.scope}"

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

    def clean(self):
        if (self.root.exists() and self.root.name == self.scope
                and self.root.resolve().parent == (Path(os.environ["LOCALAPPDATA"]) / "clipp-rs-tests").resolve()):
            shutil.rmtree(self.root)
