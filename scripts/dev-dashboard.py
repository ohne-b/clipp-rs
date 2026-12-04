"""Build and reload the native dashboard in an isolated Windows recorder scope."""
import json
import msvcrt
import os
from pathlib import Path
import shutil
import subprocess
import time

from qa.windows import NO_WINDOW, u, window

ROOT = Path(__file__).resolve().parents[1]
STAGE = ROOT / "target/dev-dashboard"
SCOPE = "dev-dashboard"


def sources():
    files = [ROOT / "Cargo.toml", ROOT / "Cargo.lock"]
    for folder in ("apps/dashboard", "crates/protocol", "assets"):
        files.extend(path for path in (ROOT / folder).rglob("*") if path.is_file())
    snapshot = {}
    for path in files:
        try:
            snapshot[path] = path.stat().st_mtime_ns
        except FileNotFoundError:
            pass
    return snapshot


def main():
    STAGE.mkdir(parents=True, exist_ok=True)
    with (STAGE / "watch.lock").open("a+b") as lock:
        try:
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            raise SystemExit("The development dashboard watcher is already running.")
        env = dict(os.environ, CLIPP_SCOPE=SCOPE)
        metadata = subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version=1", "--no-deps"], cwd=ROOT,
            creationflags=NO_WINDOW,
        )
        debug = Path(json.loads(metadata)["target_directory"]) / "debug"
        dashboard = None
        previous = None
        while dashboard is None or dashboard.poll() is None:
            inputs = sources()
            if inputs == previous:
                time.sleep(0.75)
                continue
            previous = inputs
            print("Building the development dashboard…", flush=True)
            build = ["cargo", "build", "--locked", "-p", "clipp-dashboard"]
            if dashboard is None:
                build.extend(["-p", "clipp-engine"])
            if subprocess.run(build, cwd=ROOT, creationflags=NO_WINDOW).returncode:
                continue
            if dashboard is None:
                if not u.FindWindowW("ClippRS.Tray." + SCOPE, None):
                    subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                                    ROOT / "tools/fetch-media.ps1"], cwd=ROOT, check=True, creationflags=NO_WINDOW)
                    try:
                        shutil.copy2(debug / "clipp-engine.exe", STAGE / "clipp-engine.exe")
                    except PermissionError:
                        if not u.FindWindowW("ClippRS.Tray." + SCOPE, None):
                            raise
            else:
                if dashboard.poll() is not None:
                    break
                hwnd = window(dashboard.pid, marker="ClippRS.Dashboard." + SCOPE)
                if not hwnd or not u.PostMessageW(hwnd, 0x10, 0, 0):
                    print("Could not close the development window. Next edit will retry.", flush=True)
                    continue
                try:
                    dashboard.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    print("Close the development window's open dialog to reload.", flush=True)
                    continue
            executable = STAGE / "clipp-dashboard.exe"
            shutil.copy2(debug / executable.name, executable)
            dashboard = subprocess.Popen([executable], env=env)
            print(f"Development dashboard PID {dashboard.pid}. Watching source edits.", flush=True)


if __name__ == "__main__":
    main()
