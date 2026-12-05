"""Exercise window choice lifetimes on an inactive desktop with a separate recorder library."""
import argparse
import ctypes as c
from ctypes import wintypes as w
from contextlib import contextmanager
import json
from pathlib import Path

from qa.private_desktop import finish, k, private_desktop, spawn_private
from qa.scoped_engine import ScopedEngine, wait
from qa.windows import u


@contextmanager
def owned_window(title):
    hwnd = u.CreateWindowExW(0x08000080, "Static", title, 0x90000000, 0, 0, 32, 32,
                             None, None, k.GetModuleHandleW(None), None)
    if not hwnd:
        raise c.WinError(c.get_last_error())
    try:
        yield hwnd
    finally:
        assert u.DestroyWindow(hwnd)


def refuses(call, reason):
    try:
        call()
    except ValueError as exc:
        assert reason in str(exc), exc
    else:
        raise AssertionError(f"Expected refusal containing {reason!r}")


def verify(bin_dir):
    lab = ScopedEngine(bin_dir)
    lab.root.mkdir(parents=True)
    file = lab.root / "settings.json"
    initial = dict(target="window:0", **{f"{action}_hotkey": "" for action in
                                         ("save", "session", "bookmark", "screenshot")})
    file.write_text(json.dumps(initial))
    key = f"ClippRS.Capture.{lab.pipe.split('ClippRS-v1-')[1].removesuffix('-' + lab.scope)}.{lab.scope}"
    u.RemovePropW.argtypes = [w.HWND, w.LPCWSTR]
    u.RemovePropW.restype = w.HANDLE
    u.DestroyWindow.argtypes = [w.HWND]
    u.NotifyWinEvent.argtypes = [w.DWORD, w.HWND, w.LONG, w.LONG]
    try:
        with private_desktop(lab.scope) as (desktop, _):
            engine = spawn_private(desktop, [lab.bin / "clipp-engine.exe", "--background"], env=lab.env)
            tray = None
            try:
                wait(lambda: lab.cmd("status")["pid"] == engine.pid)
                tray = wait(lambda: u.FindWindowW("ClippRS.Tray." + lab.scope, None))
                def listed():
                    return {v["label"]: v["id"] for v in lab.cmd("sources")["targets"]}
                def settings():
                    return lab.cmd("status")["settings"]
                def configure(target, **changes):
                    return lab.cmd("configure", settings=dict(settings(), target=target, **changes))
                with owned_window("Game A") as a, owned_window("Game B") as b:
                    with owned_window("Closed before selection"):
                        choices = listed()
                    assert not u.GetPropW(a, key) and not u.GetPropW(b, key)
                    refuses(lambda: configure(choices["Closed before selection"]), "window")
                    # The observer must reject an unbound offer even when all owner IDs still match.
                    u.NotifyWinEvent(0x8001, b, 0, 0)
                    refreshed = listed()
                    assert refreshed["Game B"] != choices["Game B"]
                    refuses(lambda: configure(choices["Game B"]), "window")
                    assert not u.GetPropW(b, key)
                    choices = refreshed
                    configure(choices["Game A"])
                    saved = settings()
                    marker = u.GetPropW(a, key)
                    assert saved["target"] == choices["Game A"] and marker
                    # A blocked settings rename must preserve the previous binding and release the candidate.
                    with file.open("rb"):
                        refuses(lambda: configure(choices["Game B"]), "")
                    assert (lab.root / "settings.tmp").is_file()
                    assert settings() == saved and u.GetPropW(a, key) == marker and not u.GetPropW(b, key)
                    configure(choices["Game B"])
                    assert not u.GetPropW(a, key) and u.GetPropW(b, key)
                    configure(choices["Game A"])
                    saved = settings()
                    marker = u.GetPropW(a, key)
                    assert marker and not u.GetPropW(b, key)
                    # Preserve the numerical HWND, process and thread while simulating its new property list.
                    assert u.RemovePropW(a, key) == marker
                    refuses(lambda: lab.cmd("screenshot"), "Select the window again")
                    refuses(lambda: lab.cmd("start_session"), "Select the window again")
                    refuses(lambda: configure(saved["target"], replay_enabled=True), "Select the window again")
                    configure(f"window:{a}", replay_enabled=False, replay_seconds=17)
                    assert settings()["target"] == saved["target"] and not u.GetPropW(a, key)
                    fresh = listed()["Game A"]
                    assert fresh != saved["target"]
                    configure(fresh)
                    assert u.GetPropW(a, key) and settings()["target"] == fresh
                    configure(f"window:{b}")
                    assert not u.GetPropW(a, key) and u.GetPropW(b, key)
                    configure("window:0")
                    assert not u.GetPropW(b, key)
                    assert not lab.clips() and not list((lab.root / "media").iterdir())
            finally:
                if tray:
                    u.PostMessageW(tray, 0x111, 4, 0)
                assert finish(engine, 8, kill=True) == 0
    finally:
        lab.clean()
    print("Verified read-only offers, stale window rejection, rollback, raw HWNDs, idle edits, and explicit reselection.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    verify(parser.parse_args().bin)
