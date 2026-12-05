"""Build the native development app from committed local main on Windows."""
from contextlib import contextmanager
import errno
import hashlib
import json
import msvcrt
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import time
import zipfile

from qa.windows import NO_WINDOW, process_image, u, window

ROOT = Path(__file__).resolve().parents[1]
SCOPE = "dev-dashboard"
MAIN = "refs/heads/main^{commit}"
DASHBOARD = "clipp-dashboard"
ENGINE = "clipp-engine"
SHARED = ("crates/protocol", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
          ".cargo", "third-party")
RECORDER = (*SHARED, "apps/engine", "tools", "assets/clipp.ico",
            "assets/clipp.rc", "assets/update-key.pub")
DASHBOARD_INPUTS = (*SHARED, "apps/dashboard", "assets")


def git(root, *args, check=True):
    return subprocess.run(
        ["git", "-C", root, *args], check=check, stdout=subprocess.PIPE,
        creationflags=NO_WINDOW,
    )


def main_commit(root):
    result = git(root, "rev-parse", "--verify", "--quiet", MAIN, check=False)
    if result.returncode != 1:
        result.check_returncode()
    return result.stdout.strip().decode("ascii")


def source_key(root, commit, paths):
    tree = git(root, "ls-tree", "-z", commit, "--", *paths).stdout
    return hashlib.sha256(tree).hexdigest()


def stage_directory(root):
    # All linked checkouts share the original watch.lock, including the old launcher.
    first = git(root, "worktree", "list", "--porcelain", "-z").stdout.split(b"\0", 1)[0]
    return Path(first.removeprefix(b"worktree ").decode("utf-8")).resolve() / "target/dev-dashboard"


@contextmanager
def lease(path):
    with path.open("a+b") as lock:
        lock.seek(0)
        try:
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError as exc:
            if exc.errno != errno.EACCES:
                raise
            yield False
        else:
            yield True


def engine_matches(bundle, scope):
    hwnd = u.FindWindowW("ClippRS.Tray." + scope, None)
    if not hwnd:
        return False
    return process_image(hwnd) == bundle / f"{ENGINE}.exe"


def engine_ready(bundle, env):
    return subprocess.run(
        [bundle / f"{ENGINE}.exe", "--command", '{"op":"status"}'],
        env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        creationflags=NO_WINDOW, timeout=12, check=False,
    ).returncode == 0


def cargo_build(source, target, packages):
    command = ["cargo", "build", "--locked", "--target-dir", target, "--message-format=json"]
    for package in packages:
        command.extend(["-p", package])
    binaries = {}
    with subprocess.Popen(command, cwd=source, creationflags=NO_WINDOW,
                          stdout=subprocess.PIPE, encoding="utf-8", errors="replace") as build:
        for line in build.stdout:
            try:
                message = json.loads(line)
            except json.JSONDecodeError:
                print(line, end="")
                continue
            if message["reason"] == "compiler-message":
                print(message["message"]["rendered"] or "", end="")
            if message["reason"] == "compiler-artifact" and message.get("executable"):
                name = message["target"]["name"]
                if name in packages:
                    binaries[name] = Path(message["executable"])
        if build.wait():
            return None
    if binaries.keys() != set(packages):
        raise RuntimeError("Cargo did not report all development executables")
    return binaries


def prepare(root, commit, stage, candidate, bundle):
    new_engine = not bundle.is_dir()
    packages = (DASHBOARD, ENGINE) if new_engine else (DASHBOARD,)
    # Cargo and rustup also read configuration above their working directory.
    with TemporaryDirectory(prefix="clipp-main-source-") as directory:
        source = Path(directory)
        archive = source / "source.zip"
        git(root, "archive", "--format=zip", "--output", archive, commit)
        with zipfile.ZipFile(archive) as snapshot:
            snapshot.extractall(source)
        archive.unlink()
        binaries = cargo_build(source, stage / "cargo", packages)
        if binaries is None:
            return False
        for name, binary in binaries.items():
            shutil.copy2(binary, candidate / f"{name}.exe")
        if new_engine:
            media = source / "tools/media"
            cached = next((path for path in bundle.parent.glob("*/media") if path.is_dir()), None)
            if cached:
                shutil.copytree(cached, media)
            subprocess.run(
                ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                 source / "tools/fetch-media.ps1"], cwd=source, check=True, creationflags=NO_WINDOW,
            )
            shutil.move(media, candidate / "media")
    return True


def close_dashboard(dashboard, marker):
    hwnd = window(dashboard.pid, marker=marker)
    if not hwnd or not u.PostMessageW(hwnd, 0x10, 0, 0):
        return False
    try:
        dashboard.wait(timeout=10)
    except subprocess.TimeoutExpired:
        return False
    return True


def watch(root, stage, library, env):
    scope = env["CLIPP_SCOPE"]
    marker = "ClippRS.Dashboard." + scope
    engine_lock = library / "engine.lock"
    bundles = stage / "main"
    bundles.mkdir(exist_ok=True)
    dashboard = None
    observed = attempted = blocked = None
    while dashboard is None or dashboard.poll() is None:
        time.sleep(0.75)
        if dashboard is not None and dashboard.poll() is not None:
            break
        commit = main_commit(root)
        if not commit:
            if observed != "":
                print("Waiting for local refs/heads/main.", flush=True)
                observed = ""
            continue
        if commit != observed:
            dashboard_key = source_key(root, commit, DASHBOARD_INPUTS)
            engine_key = source_key(root, commit, RECORDER)
            observed = commit
        keys = (dashboard_key, engine_key)
        if keys == attempted:
            continue
        bundle = bundles / engine_key
        executable = bundle / f"{DASHBOARD}.exe"
        with lease(engine_lock) as idle:
            compatible = idle or engine_matches(bundle, scope)
        if not compatible:
            if blocked != keys:
                print("Recorder update waiting. After recording and saves finish, use the "
                      "development tray's Quit and relaunch the watcher. Replay refills on restart.",
                      flush=True)
                blocked = keys
            continue
        if dashboard is None and window(None, marker=marker):
            continue
        attempted = keys
        print(f"Building the development app from local main {commit[:12]}…", flush=True)
        with TemporaryDirectory(dir=stage) as directory:
            candidate = Path(directory) / "bundle"
            candidate.mkdir()
            try:
                if not prepare(root, commit, stage, candidate, bundle):
                    continue
            except (OSError, RuntimeError, subprocess.CalledProcessError) as exc:
                print(f"Build failed: {exc}", flush=True)
                continue
            if main_commit(root) != commit:
                attempted = None
                continue
            if dashboard is not None and dashboard.poll() is not None:
                break
            with lease(engine_lock) as idle:
                try:
                    ready = idle or (engine_matches(bundle, scope) and engine_ready(bundle, env))
                except (OSError, subprocess.TimeoutExpired):
                    ready = False
                if not ready:
                    attempted = None
                    continue
                if dashboard is None and window(None, marker=marker):
                    attempted = None
                    continue
                if dashboard is not None and not close_dashboard(dashboard, marker):
                    print("Could not close the development window. Next main change will retry.",
                          flush=True)
                    continue
                try:
                    if bundle.is_dir():
                        (candidate / executable.name).replace(executable)
                    else:
                        candidate.rename(bundle)
                except OSError as exc:
                    if dashboard is None or not executable.is_file():
                        raise
                    print(f"Could not replace the development window: {exc}", flush=True)
            dashboard = subprocess.Popen([executable], env=env)
            print(f"Development dashboard PID {dashboard.pid}. Watching local main.", flush=True)
            for other in bundles.iterdir():
                if other != bundle and other.resolve().parent == bundles.resolve():
                    shutil.rmtree(other, ignore_errors=True)


def main():
    stage = stage_directory(ROOT)
    stage.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CLIPP_SCOPE=SCOPE)
    libraries = Path(env["LOCALAPPDATA"]) / "clipp-rs-tests"
    library = libraries / SCOPE
    library.mkdir(parents=True, exist_ok=True)
    with lease(libraries / f"{SCOPE}.watch.lock") as scoped, lease(stage / "watch.lock") as legacy:
        if not scoped or not legacy:
            raise SystemExit("The development dashboard watcher is already running.")
        watch(ROOT, stage, library, env)


if __name__ == "__main__":
    main()
