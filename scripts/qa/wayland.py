"""Drive the actual recorder and a private PipeWire graph without a compositor."""

from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from gi.repository import GLib
from screencast import DISPLAY, EMBEDDED, HIDDEN, METADATA, WINDOW, ScreenCast

runtime = Path(os.environ["XDG_RUNTIME_DIR"])
if (os.environ.get("CLIPP_SCOPE") != "linux-smoke" or runtime != Path.home() / "run"
        or os.environ.get("PIPEWIRE_RUNTIME_DIR") != str(runtime)
        or os.environ.get("WAYLAND_DISPLAY") != "wayland-test" or "DISPLAY" in os.environ):
    sys.exit("Use scripts/test-wayland.sh to isolate the test session")
engine = Path(sys.argv[1]).resolve() / "clipp-engine"
library = Path(os.environ["XDG_DATA_HOME"]) / "clipp-rs-tests/linux-smoke"


def wait_for(check, reason, timeout=12):
    # Process portal methods and signals even while waiting for an IPC reply.
    context = GLib.MainContext.default()
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        while context.pending():
            context.iteration(False)
        if result := check():
            return result
        time.sleep(0.01)
    raise RuntimeError(reason)


@contextmanager
def process(*args):
    child = sp.Popen(args)
    try:
        yield child
    finally:
        child.terminate()
        try:
            child.wait(timeout=4)
        except sp.TimeoutExpired:
            child.kill()
            child.wait()


def command(op, expect_error=False, **data):
    with tempfile.TemporaryFile() as output:
        with sp.Popen([engine, "--command", json.dumps(dict(op=op, **data))], stdout=output) as client:
            try:
                wait_for(lambda: client.poll() is not None, f"Timed out waiting for {op}")
            finally:
                if client.poll() is None:
                    client.kill()
        output.seek(0)
        response = json.load(output)
    key = "Err" if expect_error else "Ok"
    assert key in response, (op, response)
    return response[key]


def check_cursor_modes(portal):
    # Cancel at Start so we can inspect SelectSources without opening a stream.
    portal.cancel = True
    for modes, show, expected in [
        (EMBEDDED | METADATA, False, METADATA),
        (HIDDEN | METADATA, False, HIDDEN),
        (EMBEDDED, False, None),
        (HIDDEN, True, HIDDEN),
        (EMBEDDED | HIDDEN, True, EMBEDDED),
    ]:
        portal.cursor_modes = modes
        portal.selection = None
        settings = dict(target="portal:window", desktop_audio="", replay_enabled=True,
                        recording_options={"capture_cursor": show})
        error = command("configure", settings=settings, expect_error=True)
        if expected is None:
            assert "hide the cursor" in error and portal.selection is None, error
        else:
            assert "cancelled" in error.lower(), error
            assert portal.selection["cursor_mode"] == expected, (modes, show, portal.selection)
        stopped(portal)
    portal.cancel = False
    print("Cursor requests respect the modes advertised by the desktop")


def video_node():
    for obj in json.loads(sp.check_output(["pw-dump"], timeout=4)):
        if obj["type"] == "PipeWire:Interface:Node":
            props = obj["info"]["props"]
            if props.get("node.name") == "fixture-video":
                return obj["id"], props["object.serial"]


def start(target="portal:window", reject=False):
    settings = dict(target=target, width=640, height=360, fps=30, desktop_audio="",
                    microphone="", encoder="software", replay_enabled=True)
    return command("configure", settings=settings, expect_error=reject)


def stopped(portal):
    wait_for(lambda: not command("status")["capture"]["active"], "Recording survived source loss")
    wait_for(lambda: portal.session.released, "Recorder did not release its ScreenCast session")


def check_rejections(portal):
    check_cursor_modes(portal)
    for kind, cancel, revoke, reason in [
        (WINDOW, True, False, "cancelled"),
        (DISPLAY, False, False, "different source"),
        (None, False, False, "window-only"),
        (WINDOW, False, True, "stopped sharing"),
    ]:
        portal.kind, portal.cancel, portal.revoke = kind, cancel, revoke
        error = start(reject=True)
        assert reason in error.lower(), error
        stopped(portal)
        assert portal.opened == 0
    portal.revoke = False
    # A stale serial must not select the only available video source.
    serial = portal.serial
    portal.serial += 10000
    start(reject=True)
    stopped(portal)
    assert portal.opened == 1
    portal.serial = serial
    print("Cancelled, mismatched, unconfirmed, revoked and stale sources rejected")


def check_selection(portal, video):
    portal.kind = DISPLAY
    previous = None
    for _ in range(2):
        start("display:0")
        assert portal.selection["types"] == DISPLAY
        assert portal.selection.get("restore_token") == previous
        previous = portal.token
        assert command("status")["capture"]["remembered_display"]
        portal.session.Closed({})
        stopped(portal)

    portal.kind = WINDOW
    start()
    assert portal.selection["types"] == WINDOW and not portal.selection["multiple"]
    assert "persist_mode" not in portal.selection and "restore_token" not in portal.selection
    assert (library / "display-token").read_text() == previous
    command("forget_display")
    assert not command("status")["capture"]["remembered_display"]
    wait_for(lambda: command("status")["capture"]["buffered_seconds"] >= 2, "No window replay")
    command("save", seconds=2)
    clip = wait_for(lambda: next(library.rglob("Clip-*.mp4"), None), "Missing replay")
    probe = sp.check_output(["ffprobe", "-v", "error", "-show_streams", "-of", "json", clip], timeout=10)
    stream = json.loads(probe)["streams"][0]
    assert (stream["width"], stream["height"]) == (640, 360) and float(stream["duration"]) > 0.9
    video.terminate()
    stopped(portal)
    print("Display restore, window selection, replay and PipeWire disconnect passed")


with ExitStack() as stack:
    stack.enter_context(process("pipewire"))
    wait_for(lambda: (runtime / "pipewire-0").is_socket(), "Private PipeWire server did not start")
    # The policy profile links virtual nodes without enumerating hardware.
    policy = stack.enter_context(process("wireplumber", "--profile=policy"))
    video = stack.enter_context(process(
        "gst-launch-1.0", "-q", "videotestsrc", "is-live=true", "pattern=ball", "!",
        "video/x-raw,format=BGRx,width=640,height=360,framerate=30/1", "!",
        "pipewiresink", "mode=provide", "stream-properties=props,node.name=fixture-video,media.class=Video/Source",
    ))
    portal = ScreenCast(runtime, *wait_for(video_node, "Missing synthetic PipeWire video source"))
    assert policy.poll() is None, "WirePlumber needs the policy profile"
    recorder = stack.enter_context(process(engine, "--background"))
    wait_for(lambda: (runtime / "clipp-rs-linux-smoke/engine-v1.sock").is_socket(), "Engine did not start")
    assert Path(command("status")["capture"]["library_folder"]) == library
    check_rejections(portal)
    check_selection(portal, video)
    command("quit")
    assert recorder.wait(timeout=6) == 0
