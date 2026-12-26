"""Synthetic inputs and track checks for the isolated Linux smoke test."""

from array import array
from cmath import exp
from contextlib import contextmanager
from math import sin, tau
import os
from pathlib import Path
import subprocess as sp
import tempfile


@contextmanager
def tone(sink, frequency):
    # A finite file bounds playback even if the test runner exits unexpectedly.
    second = array("h", (int(4000 * sin(tau * frequency * i / 48000)) for i in range(48000)))
    with tempfile.TemporaryFile() as samples:
        for _ in range(120):
            samples.write(second)
        samples.seek(0)
        with sp.Popen(["pacat", "--playback", "--raw", "--rate=48000", "--channels=1",
                       "--format=s16le", "--latency-msec=50", "--device", sink], stdin=samples) as player:
            try:
                yield
            finally:
                player.terminate()


@contextmanager
def private_audio():
    socket = Path.home() / "pulse/native"
    if os.environ.get("PULSE_SERVER") != f"unix:{socket}" or not socket.is_socket():
        raise RuntimeError("Expected a private PulseAudio server")
    sp.run(["pactl", "set-default-sink", "test"], check=True)
    with tone("test", 400), tone("voice", 1200):
        yield


def check_monitor_rejected(command, settings):
    sp.run(["pactl", "set-default-source", "test.monitor"], check=True)
    try:
        assert sp.check_output(["pactl", "get-default-source"], text=True).strip() == "test.monitor"
        for source in ("default", "test.monitor"):
            try:
                command("configure", settings=dict(settings, desktop_audio="", microphone=source))
            except RuntimeError as error:
                assert "Microphone unavailable" in str(error), error
            else:
                raise AssertionError("An output monitor was accepted as a microphone")
            assert not command("status")["capture"]["active"]
    finally:
        sp.run(["pactl", "set-default-source", "mic"], check=True)


def check_disconnect(command, settings, wait_for):
    # A rescue policy may otherwise reroute this microphone to the monitor.
    sp.run(["pactl", "set-default-source", "test.monitor"], check=True)
    assert command("status")["capture"]["active"]
    sp.run(["pactl", "unload-module", "module-remap-source"], check=True)
    wait_for(lambda: not command("status")["capture"]["active"], "Recording followed a missing microphone")
    assert "audio" in command("status")["last_event"].lower()
    sp.run(["pactl", "load-module", "module-remap-source", "master=voice.monitor",
            "source_name=mic"], check=True, stdout=sp.DEVNULL)
    sp.run(["pactl", "set-default-source", "mic"], check=True)
    command("configure", settings=settings)
    assert command("status")["capture"]["active"]
    print("Capture stopped on microphone loss and restarted with the replacement")


def peak(samples, frequency):
    # Measure 50 ms blocks so asynchronous resampling cannot cancel a tone
    # over the duration of a recording.
    basis = [exp(-1j * tau * frequency * i / 8000) for i in range(400)]
    return max(abs(sum(x * y for x, y in zip(samples[start:start + 400], basis))) / 200
               for start in range(0, len(samples) - 399, 400))


def check_tracks(video, off=None):
    levels = []
    for index, name in enumerate(("mix", "desktop_audio", "microphone")):
        raw = sp.check_output([
            "ffmpeg", "-v", "error", "-nostdin", "-i", video, "-map", f"0:a:{index}",
            "-t", "8", "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1",
        ], timeout=15)
        samples = array("h", raw)
        assert len(samples) >= 400, (video.name, index)
        if name == off:
            assert max(map(abs, samples)) <= 1, f"Unexpected signal on disabled {name} track"
        levels.append([round(peak(samples, frequency)) for frequency in (400, 1200)])
    mix, system, mic = levels
    if off != "desktop_audio":
        assert mix[0] > 400 and system[0] > max(400, 8 * system[1]), levels
    else:
        assert mix[0] * 8 < mix[1], levels
    if off != "microphone":
        assert mix[1] > 400 and mic[1] > max(400, 8 * mic[0]), levels
    else:
        assert mix[1] * 8 < mix[0], levels
    print(f"{video.name.split('-')[0]} track levels at 400 and 1200 Hz: {levels}")
