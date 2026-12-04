"""Compare Freedoom DEMO2 throughput with the dashboard closed and replay on or off."""
import argparse
import json
import os
from pathlib import Path
import re
import statistics
import subprocess

from qa.scoped_engine import REPO, ScopedEngine, sha, wait
from qa.windows import NO_WINDOW


def timedemo(exe, wad, lab):
    command = [exe, "-iwad", wad, "-timedemo", "demo2", "-nogui", "-nosound",
               "-nomouse", "-nograbmouse", "-window", "-geometry", "1280x960",
               "-config", lab.root/"game.cfg", "-extraconfig", lab.root/"extra.cfg"]
    result = subprocess.run(command, cwd=lab.root, capture_output=True, timeout=100,
                            creationflags=NO_WINDOW, env=dict(os.environ, SDL_AUDIODRIVER="dummy"))
    output = (result.stdout + result.stderr).decode(errors="replace")
    match = re.search(r"timed (\d+) gametics in (\d+) realtics \(([\d.]+) fps\)", output)
    if not match:
        raise RuntimeError(f"No timedemo result. Game exited {result.returncode}. {output[-1800:]}")
    return dict(game_ticks=int(match[1]),elapsed_35hz_ticks=int(match[2]),fps=float(match[3]))


def measure(lab, exe, wad):
    lab.launch()
    gate = lab.root/"still.flag"
    gate.touch()
    lab.env["CLIPP_FIXTURE_GATE"] = str(gate)
    lab.make_fixture()
    lab.configure("display:0", enabled=False)
    warmup = timedemo(exe, wad, lab)
    rows = []
    for enabled in (False,True,True,False,False,True):
        state = lab.cmd("status")["capture"]
        if state["active"] != enabled:
            lab.configure("display:0", enabled=enabled)
        if enabled:
            wait(lambda:lab.cmd("status")["capture"]["buffered_seconds"]>=2)
        result = timedemo(exe, wad, lab)
        capture = lab.cmd("status")["capture"]
        assert capture["active"] == enabled and result["game_ticks"] == warmup["game_ticks"]
        rows.append(dict(replay=enabled,capture=capture,**result))
    baseline = statistics.median(r["fps"] for r in rows if not r["replay"])
    replay = statistics.median(r["fps"] for r in rows if r["replay"])
    return dict(passed=True,warmup=warmup,runs=rows,median_fps_replay_off=baseline,
                median_fps_replay_on=replay,median_change_percent=100*(replay/baseline-1),
                game_sha256=sha(exe),wad_sha256=sha(wad),initial_pid=lab.engine.pid,
                binaries={n:sha(lab.bin/n) for n in ("clipp-engine.exe","clipp-dashboard.exe")})


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game",type=Path,required=True)
    parser.add_argument("--wad",type=Path,required=True)
    parser.add_argument("--bin",type=Path,default=REPO/"dist/clipp-rs")
    parser.add_argument("--report",type=Path,required=True)
    args=parser.parse_args()
    lab=ScopedEngine(args.bin)
    try:
        report=measure(lab,args.game.resolve(strict=True),args.wad.resolve(strict=True))
        args.report.parent.mkdir(parents=True,exist_ok=True)
        args.report.write_text(json.dumps(report,indent=2),encoding="utf-8")
    finally:
        lab.clean(False)
