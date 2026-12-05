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

from qa.windows import NO_WINDOW, process_exited, process_image, u, window, window_pid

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


def running_engine(scope):
    hwnd = u.FindWindowW("ClippRS.Tray." + scope, None)
    pid = window_pid(hwnd) if hwnd else 0
    return (process_image(pid) if pid else None), pid


def engine_ready(bundle, env):
    return subprocess.run(
        [bundle / f"{ENGINE}.exe", "--command", '{"op":"status"}'],
        env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        creationflags=NO_WINDOW, timeout=12, check=False,
    ).returncode == 0


def request_restart(executable, pid, env, reply):
    reply.unlink(missing_ok=True)
    command = json.dumps({"op": "dev_restart", "pid": pid})
    try:
        subprocess.run(
            [executable, "--command", command, "--reply-file", reply],
            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            creationflags=NO_WINDOW, timeout=12, check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return process_exited(pid)
    try:
        response = json.loads(reply.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        # The old process can release its pipe before its acceptance reaches the client.
        return process_exited(pid)
    if "Err" in response:
        return False
    return response.get("Ok", {}).get("accepted") is True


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
    env = dict(env, CLIPP_DEV_WATCHER="1")
    marker = "ClippRS.Dashboard." + scope
    engine_lock = library / "engine.lock"
    bundles = stage / "main"
    bundles.mkdir(exist_ok=True)
    dashboard = None
    observed = attempted = staged = blocked = None
    restarting = None
    starting = None
    with TemporaryDirectory(dir=stage) as pending:
        replacement = Path(pending) / f"{DASHBOARD}.exe"
        reply = Path(pending) / "restart-reply.json"
        while True:
            time.sleep(0.75)
            closed = dashboard is not None and dashboard.poll() is not None
            if closed and not restarting:
                break
            if restarting and not process_exited(restarting):
                continue
            if not restarting or observed is None or (starting is not None and starting.poll() is not None):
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
                if keys != attempted:
                    attempted = keys
                    bundle = bundles / engine_key
                    if stage_build(root, commit, stage, bundle, replacement):
                        staged = keys
                    if main_commit(root) != commit:
                        attempted = None
                        continue
                if staged != keys and not restarting:
                    continue
            bundle = bundles / staged[1]
            executable = bundle / f"{DASHBOARD}.exe"
            if dashboard is None and window(None, marker=marker):
                continue
            if dashboard is not None and dashboard.poll() is not None and not restarting:
                break
            with lease(engine_lock) as idle:
                if not idle:
                    engine, pid = running_engine(scope)
                    if engine != bundle / f"{ENGINE}.exe":
                        if blocked != staged:
                            print("Recorder update staged. Waiting for the recorder to finish its work.",
                                  flush=True)
                            blocked = staged
                        if engine and engine.name == f"{ENGINE}.exe" and engine.parent.parent == bundles:
                            restarting = pid if request_restart(engine, pid, env, reply) else None
                        continue
                    try:
                        if not engine_ready(bundle, env):
                            continue
                    except (OSError, subprocess.TimeoutExpired):
                        continue
            if idle:
                if starting is None or starting.poll() is not None:
                    try:
                        starting = subprocess.Popen([bundle / f"{ENGINE}.exe", "--background"], env=env,
                                                    creationflags=NO_WINDOW)
                    except OSError as exc:
                        observed = None
                        print(f"Could not start the development recorder: {exc}", flush=True)
                continue
            starting = None
            if dashboard is not None:
                if dashboard.poll() is not None:
                    break
                if not close_dashboard(dashboard, marker):
                    print("Could not close the development window. Close its open dialog.", flush=True)
                    continue
                dashboard = None
            try:
                if replacement.is_file():
                    replacement.replace(executable)
                dashboard = subprocess.Popen([executable], env=env)
            except OSError as exc:
                print(f"Could not open the development window: {exc}", flush=True)
                continue
            print(f"Development dashboard PID {dashboard.pid}. Watching local main.", flush=True)
            restarting = None
            staged = None
            for other in bundles.iterdir():
                if other != bundle and other.resolve().parent == bundles.resolve():
                    shutil.rmtree(other, ignore_errors=True)


def stage_build(root, commit, stage, bundle, replacement):
    print(f"Building the development app from local main {commit[:12]}…", flush=True)
    try:
        with TemporaryDirectory(dir=stage) as directory:
            candidate = Path(directory) / "bundle"
            candidate.mkdir()
            if not prepare(root, commit, stage, candidate, bundle):
                return False
            if bundle.is_dir():
                (candidate / replacement.name).replace(replacement)
            else:
                replacement.unlink(missing_ok=True)
                candidate.rename(bundle)
    except (OSError, RuntimeError, subprocess.CalledProcessError) as exc:
        print(f"Build failed: {exc}", flush=True)
        return False
    return True


def main():
    stage = stage_directory(ROOT)
    stage.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CLIPP_SCOPE=SCOPE)
    libraries = Path(env["LOCALAPPDATA"]) / "clipp-rs-tests"
    library = libraries / SCOPE
    library.mkdir(parents=True, exist_ok=True)
    with lease(libraries / f"{SCOPE}.watch.lock") as scoped:
        if not scoped:
            raise SystemExit("The development dashboard watcher is already running.")
        watch(ROOT, stage, library, env)


if __name__ == "__main__":
    main()
