"""Run through scripts/test-linux.sh, never on a user's display."""

import fcntl
import json
import os
from pathlib import Path
import socket
import subprocess as sp
import sys
import time

if os.environ.get("CLIPP_SCOPE") != "linux-smoke" or Path.home() / "run" != Path(os.environ["XDG_RUNTIME_DIR"]):
    sys.exit("Use scripts/test-linux.sh to create the isolated session")

binaries = Path(sys.argv[1]).resolve()
engine = binaries / "clipp-engine"
dashboard = Path(sys.argv[2]).resolve() if sys.argv[2] else binaries / "clipp-dashboard"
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


def media(pattern):
    return wait_for(lambda: next(library.rglob(pattern), None), f"Missing {pattern}")


def probe(path):
    return json.loads(sp.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-of", "json", path,
    ]))["streams"]


def exercise():
    app = sp.Popen([dashboard, "--software-rendering"])
    try:
        wait_for(lambda: (runtime / "dashboard.sock").is_socket(), "Dashboard did not start")
        wait_for(lambda: (runtime / "engine-v1.sock").is_socket(), "Engine did not start")
        assert Path(command("status")["capture"]["library_folder"]) == library
        sp.run([dashboard], check=True, timeout=15)
        assert app.poll() is None
        settings = dict(target="display:0", width=640, height=360, fps=30,
                        replay_enabled=True, encoder="software", desktop_audio="default",
                        microphone="mic", preferences={"separate_tracks": True})
        command("configure", settings=settings)
        def replay():
            status = command("status")
            if not status["capture"]["active"]:
                raise RuntimeError(f"Capture was stopped. {status['last_event']}")
            return status["capture"]["buffered_seconds"] >= 2

        wait_for(replay, "No replay")
        command("save", seconds=2)
        command("start_session")
        with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as sender:
            sender.sendto(b"quit", str(runtime / "dashboard.sock"))
        assert app.wait(timeout=10) == 0
        assert command("status")["capture"]["recording"]
        time.sleep(1)
        command("bookmark")
        time.sleep(2)
        command("stop_session")
        for video in [media("Clip-*.mp4"), media("Session-*.mp4")]:
            streams = probe(video)
            assert [s["codec_name"] for s in streams] == ["h264", "aac", "aac", "aac"], streams
            assert float(streams[0]["duration"]) > 0.9
            assert (streams[0]["width"], streams[0]["height"]) == (640, 360)
        assert json.loads(media("Session-*.bookmarks.json").read_text())

        with sp.Popen(["xmessage", "-borderwidth", "0", "-geometry", "480x320", "-title", "Fixture", "Synthetic"]) as window:
            try:
                def offered():
                    return next((t["id"] for t in command("sources")["targets"]
                                 if t["label"] == "Fixture" and t["id"].startswith("window:")), None)

                settings.update(target=wait_for(offered, "Missing X11 window"),
                                desktop_audio="", microphone="", replay_enabled=False)
                command("configure", settings=settings)
                command("screenshot")
                image = probe(media("Screenshot-*.png"))[0]
                assert (image["width"], image["height"]) == (480, 320), image

                # XComposite leaves the old pixmap readable after a resize.
                # A stale image must never turn into a frozen recording.
                settings["replay_enabled"] = True
                command("configure", settings=settings)
                wait_for(replay, "No window replay")
                xid = sp.check_output(["xdotool", "search", "--name", "^Fixture$"], text=True).strip()
                sp.run(["xdotool", "windowsize", xid, "560", "360"], check=True)
                wait_for(lambda: not command("status")["capture"]["active"], "Stale window recording")
                assert "Window size changed" in command("status")["last_event"]
            finally:
                window.terminate()
        assert all(t["id"] != settings["target"] for t in command("sources")["targets"])
        print("Dashboard activation and exit, replay, session, bookmark, audio tracks and XComposite passed")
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
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


audio = ["pulseaudio", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1",
         "--log-level=error", "-n", "-L", "module-native-protocol-unix",
         "-L", "module-null-sink sink_name=test rate=48000",
         "-L", "module-remap-source master=test.monitor source_name=mic"]
with sp.Popen(audio) as server:
    try:
        wait_for(lambda: (Path(os.environ["PULSE_RUNTIME_PATH"]) / "native").is_socket(),
                 "Private audio server did not start")
        exercise()
    finally:
        server.terminate()
