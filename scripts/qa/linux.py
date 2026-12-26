"""Run through scripts/test-linux.sh, never on a user's display."""

import fcntl
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess as sp
import sys
import time

from linux_audio import check_disconnect, check_monitor_rejected, check_tracks, private_audio

if os.environ.get("CLIPP_SCOPE") != "linux-smoke" or Path.home() / "run" != Path(os.environ["XDG_RUNTIME_DIR"]):
    sys.exit("Use scripts/test-linux.sh to create the isolated session")

binaries = Path(sys.argv[1]).resolve()
engine = binaries / "clipp-engine"
dashboard = Path(sys.argv[2]).resolve() if sys.argv[2] else binaries / "clipp-dashboard"
engine_only = sys.argv[3] == "engine"
runtime = Path(os.environ["XDG_RUNTIME_DIR"]) / "clipp-rs-linux-smoke"
library = Path(os.environ["XDG_DATA_HOME"]) / "clipp-rs-tests/linux-smoke"


def wait_for(check, reason, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if result := check():
            return result
        time.sleep(0.15)
    raise RuntimeError(reason)


def command(op, **data):
    result = sp.run([engine, "--command", json.dumps(dict(op=op, **data))],
                    capture_output=True, text=True, timeout=65)
    response = json.loads(result.stdout)
    if "Err" in response:
        raise RuntimeError(f"{op} failed. {response['Err']}")
    return response["Ok"]


def check_monitor_order():
    # RandR 1.5 virtual monitors need no physical outputs.
    def displays():
        return [s for s in command("sources")["targets"] if s["id"].startswith("display:")]

    def monitor(width):
        return next(s["id"] for s in displays() if f"{width} × 800" in s["label"])

    try:
        sp.run(["xrandr", "--setmonitor", "right", "780/204x800/205+500+0", "none"], check=True)
    except FileNotFoundError:
        print("Skipping virtual monitor checks. Install x11-xserver-utils for xrandr.")
        return
    try:
        selected = monitor(780)
        command("configure", settings=dict(target=selected, replay_enabled=False))
        sp.run(["xrandr", "--setmonitor", "left", "500/160x800/205+0+0", "none"], check=True)
        try:
            assert monitor(780) == selected, "Reordering displays changed the selected monitor"
            left = monitor(500)
            command("configure", settings=dict(target=left, replay_enabled=False))
        finally:
            sp.run(["xrandr", "--delmonitor", "left"], check=True)
        try:
            command("screenshot")
        except RuntimeError as error:
            assert "disconnected" in str(error), error
        else:
            raise AssertionError("A different monitor replaced the missing screenshot source")
        assert command("status")["settings"]["target"] == left
        error = reject_switch(dict(target=left, desktop_audio="", microphone=""), replay_enabled=True)
        assert "disconnected" in error, error
        assert not command("status")["capture"]["active"]
    finally:
        sp.run(["xrandr", "--delmonitor", "right"], check=True)
    print("X11 monitor selections survive reordering and reject disconnected displays")


def check_missing_display_at_startup():
    path = library / "settings.json"
    saved = json.loads(path.read_text())
    # A previous login selected a RandR monitor named "missing".
    path.write_text(json.dumps({**saved, "target": "display:x11:bWlzc2luZw",
                                "replay_enabled": True, "microphone": "", "desktop_audio": ""}))
    with sp.Popen([engine, "--background"]) as child:
        try:
            state = wait_for(lambda: recorder_ready(child), "Recorder did not start")
            assert not state["capture"]["active"] and not state["settings"]["replay_enabled"]
            assert not json.loads(path.read_text())["replay_enabled"]
            command("quit")
            assert child.wait(timeout=10) == 0
        finally:
            if child.poll() is None:
                child.terminate()
    print("A missing display at startup leaves Replay off on disk")


def offered_window(title):
    return next((t["id"] for t in command("sources")["targets"]
                 if t["label"] == title and t["id"].startswith("window:")), None)


def recorder_ready(process):
    # A previous recorder can leave its socket on disk until the next bind.
    if process.poll() is not None:
        raise RuntimeError(f"Recorder exited with {process.returncode}")
    try:
        status = command("status")
    except RuntimeError:
        return None
    return status if status["pid"] == process.pid else None


def check_window_tickets():
    previous = None
    for title in ("First window", "Replacement window"):
        with sp.Popen(["xmessage", "-title", title, "Synthetic"]) as window:
            recorder = sp.Popen([engine, "--background"])
            try:
                state = wait_for(lambda: recorder_ready(recorder), "Recorder did not start")
                current = wait_for(lambda: offered_window(title), "Missing X11 window")
                assert offered_window(title) == current
                if previous is not None:
                    saved = state["settings"]
                    assert saved["target"] == "window:0" and not saved["replay_enabled"]
                    assert previous != current
                    try:
                        command("configure", settings=dict(target=previous))
                    except RuntimeError as error:
                        assert "Refresh the window list" in str(error), error
                    else:
                        raise AssertionError("A previous recorder's window ticket was accepted")
                command("configure", settings=dict(target=current))
                previous = current
            finally:
                window.terminate()
                try:
                    if (runtime / "engine-v1.sock").is_socket():
                        command("quit")
                    assert recorder.wait(timeout=10) == 0
                finally:
                    if recorder.poll() is None:
                        recorder.terminate()
                        recorder.wait(timeout=5)
    print("Window choices survive refresh and expire on recorder restart")


def media(pattern):
    return wait_for(lambda: next(library.rglob(pattern), None), f"Missing {pattern}")


def probe(path):
    return json.loads(sp.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-of", "json", path,
    ]))["streams"]


def reject_switch(settings, **change):
    try:
        command("configure", settings={**settings, **change})
    except RuntimeError as error:
        return str(error)
    raise AssertionError(f"Unexpectedly accepted {change}")


def check_source_switches(settings):
    # A missing display fails when opening the input. A stale window fails
    # earlier, when resolving the picker entry. Neither may re-arm the desktop.
    for change in (dict(target="display:99"), dict(target="window:999999"),
                   dict(microphone="missing-mic")):
        assert command("status")["capture"]["active"]
        error = reject_switch(settings, **change)
        status = command("status")
        assert "Replay paused" in error, error
        assert not status["capture"]["active"], (change, error, status["capture"])
        assert not status["settings"]["replay_enabled"], error
        saved = json.loads((library / "settings.json").read_text())
        assert not saved["replay_enabled"], saved
        assert all(saved[key] == settings[key] for key in change), saved
        command("configure", settings=settings)
    print("Failed source switches leave replay off until explicitly resumed")


def check_game_presets():
    # Give two synthetic windows distinct executables, as a window manager
    # would report them to the recorder. Both stay open during preset changes.
    games = []
    try:
        for name in ("First", "Second"):
            exe = shutil.copy(shutil.which("xmessage"), Path.home() / name)
            window = sp.Popen([exe, "-title", name, "-geometry", "320x240", "Game"])
            games.append(window)
            wait_for(lambda: offered_window(name), f"Missing {name} window")
            xid = sp.check_output(["xdotool", "search", "--name", f"^{name}$"], text=True).strip()
            sp.run(["xprop", "-id", xid, "-f", "_NET_WM_PID", "32c", "-set",
                    "_NET_WM_PID", str(window.pid)], check=True)
            command("register_game", path=str(exe), name=name)

        def preset(name, mode):
            command("save_game_preset", preset=dict(executable=str(Path.home() / name),
                                                     name=name, mode=mode))

        def recording(name):
            capture = command("status")["capture"]
            return capture["active"] and capture.get("game") == name

        preset("First", "off")
        settings = dict(target="game:auto", replay_enabled=True, width=640, height=360,
                        encoder="software", fps=24, desktop_audio="", microphone="")
        command("configure", settings=settings)
        wait_for(lambda: recording("Second"), "Disabled game blocked automatic capture")
        preset("First", "clips")
        wait_for(lambda: recording("Second"), "An unrelated preset displaced the active game")
        preset("Second", "off")
        wait_for(lambda: recording("First"), "Disabling the active game blocked the next one")
        command("configure", settings={**settings, "replay_enabled": False})
    finally:
        for window in games:
            window.terminate()
            window.wait(timeout=5)
    print("Automatic capture skips disabled games and follows preset changes")


def exercise():
    app = sp.Popen([engine, "--background"] if engine_only else [dashboard, "--software-rendering"])
    try:
        wait_for(lambda: (runtime / "engine-v1.sock").is_socket(), "Engine did not start")
        assert Path(command("status")["capture"]["library_folder"]) == library
        if not engine_only:
            wait_for(lambda: (runtime / "dashboard.sock").is_socket(), "Dashboard did not start")
            sp.run([dashboard], check=True, timeout=15)
            assert app.poll() is None
        check_monitor_order()
        settings = dict(target="display:0", width=640, height=360, fps=30,
                        replay_enabled=True, encoder="software", desktop_audio="default",
                        microphone="mic", preferences={"separate_tracks": True})
        check_monitor_rejected(command, settings)
        command("configure", settings=settings)
        settings["target"] = command("status")["settings"]["target"]
        assert settings["target"].startswith("display:x11:")

        def replay():
            status = command("status")
            if not status["capture"]["active"]:
                raise RuntimeError(f"Capture was stopped. {status['last_event']}")
            return status["capture"]["buffered_seconds"] >= 2

        wait_for(replay, "No replay")
        command("save", seconds=2)
        command("start_session")
        assert "Stop the current session" in reject_switch(settings, target="display:99")
        if not engine_only:
            with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as sender:
                sender.sendto(b"quit", str(runtime / "dashboard.sock"))
            assert app.wait(timeout=10) == 0
            print("Dashboard activation and exit passed")
        assert command("status")["capture"]["recording"]
        time.sleep(1)
        command("bookmark")
        time.sleep(2)
        command("stop_session")
        check_disconnect(command, settings, wait_for)
        for video in [media("Clip-*.mp4"), media("Session-*.mp4")]:
            streams = probe(video)
            assert [s["codec_name"] for s in streams] == ["h264", "aac", "aac", "aac"], streams
            assert float(streams[0]["duration"]) > 0.9
            assert (streams[0]["width"], streams[0]["height"]) == (640, 360)
            check_tracks(video)

        # A single live input still exports all three tracks. Exercise the
        # fragmented MP4 encoder too when this FFmpeg build supports it.
        encoders = sp.check_output(["ffmpeg", "-hide_banner", "-encoders"], text=True)
        for off in ("desktop_audio", "microphone"):
            single = {**settings, off: ""}
            if off == "microphone" and "libx265" in encoders:
                single.update(encoding={"format": "hevc", "performance": True}, fps=24)
            command("configure", settings=single)
            wait_for(replay, "Single input stalled")
            previous = set(library.rglob("Clip-*.mp4"))
            command("save", seconds=2)
            clip = wait_for(lambda: next(iter(set(library.rglob("Clip-*.mp4")) - previous), None),
                            "Missing single-input clip")
            check_tracks(clip, off)
        command("configure", settings=settings)
        assert json.loads(media("Session-*.bookmarks.json").read_text())
        check_source_switches(settings)

        with sp.Popen(["xmessage", "-borderwidth", "0", "-geometry", "480x320", "-title", "Fixture", "Synthetic"]) as window:
            try:
                settings.update(target=wait_for(lambda: offered_window("Fixture"), "Missing X11 window"),
                                desktop_audio="", microphone="", replay_enabled=False)
                command("configure", settings=settings)
                command("screenshot")
                image = probe(media("Screenshot-*.png"))[0]
                assert (image["width"], image["height"]) == (480, 320), image

                # Exercise the lowest supported rate on a small raw input.
                # Waiting to probe several frames used to time out here.
                settings.update(replay_enabled=True, fps=1)
                command("configure", settings=settings)
                wait_for(replay, "No window replay")
                # XComposite leaves the old pixmap readable after a resize.
                # A stale image must never turn into a frozen recording.
                xid = sp.check_output(["xdotool", "search", "--name", "^Fixture$"], text=True).strip()
                sp.run(["xdotool", "windowsize", xid, "560", "360"], check=True)
                wait_for(lambda: not command("status")["capture"]["active"], "Stale window recording")
                after_loss = command("status")
                assert "Window size changed" in after_loss["last_event"]
                assert not after_loss["settings"]["replay_enabled"]
                assert not json.loads((library / "settings.json").read_text())["replay_enabled"]
            finally:
                window.terminate()
        assert all(t["id"] != settings["target"] for t in command("sources")["targets"])
        print("Replay, session, bookmark, audio tracks and XComposite passed")
        check_game_presets()
    finally:
        endpoint = runtime / "engine-v1.sock"
        if endpoint.is_socket():
            # Hold an incomplete frame open through shutdown. The recorder must
            # still acknowledge Quit and release the endpoint promptly.
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as slow:
                slow.connect(str(endpoint))
                slow.sendall(b"\x08")
                reply = command("quit")
                assert reply["accepted"]
                wait_for(lambda: not endpoint.exists(), "Stale recorder socket", timeout=2)
            def stopped():
                with (runtime / "engine-v1.lock").open() as lock:
                    try:
                        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        return True
                    except BlockingIOError:
                        return False
            wait_for(stopped, "Engine did not stop")
            if engine_only:
                assert app.wait(timeout=10) == 0
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


audio = ["pulseaudio", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1",
         "--log-level=error", "-n", "-L", "module-native-protocol-unix",
         "-L", "module-null-sink sink_name=test rate=48000",
         "-L", "module-null-sink sink_name=voice rate=48000",
         "-L", "module-remap-source master=voice.monitor source_name=mic"]
with sp.Popen(audio) as server:
    try:
        wait_for(lambda: (Path(os.environ["PULSE_RUNTIME_PATH"]) / "native").is_socket(),
                 "Private audio server did not start")
        with private_audio():
            exercise()
    finally:
        server.terminate()

check_missing_display_at_startup()
check_window_tickets()
