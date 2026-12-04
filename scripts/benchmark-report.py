"""Summarize a verify.py bench report. Run from the checkout root; all values are measured."""

import argparse
import json
from pathlib import Path
from statistics import mean, median
from collections import defaultdict


def summarize(raw):
    groups = defaultdict(list)
    counters = {}
    roles = {
        "Controller": "root",
        "Capture worker": "encoder",
        "Media utilities": "other",
    }
    previous = None
    for sample in raw["samples"]:
        stage = sample["stage"]
        active = sample["capture"]
        if stage not in counters:
            counters[stage] = [
                previous
                if previous and previous.get("encoder_pid") == active.get("encoder_pid")
                else {},
                active,
            ]
        counters[stage][1] = active
        previous = active
        per = defaultdict(list)
        for p in sample["processes"]:
            role = (
                "root"
                if p["pid"] == raw["initial_pid"]
                else "encoder"
                if p["pid"] == active.get("encoder_pid")
                else "other"
            )
            per[role].append(p)
        for role, rows in per.items():
            total = {
                k: sum(r[k] for r in rows) for k in ("commit_mib", "private_ws_mib")
            }
            cpu = [
                r["cpu_machine_pct"] for r in rows if r["cpu_machine_pct"] is not None
            ]
            total["cpu_machine_pct"] = sum(cpu) if cpu else None
            gpu = defaultdict(float)
            for row in rows:
                for k, v in (row["gpu_pct"] or {}).items():
                    gpu[k] += v
            total["gpu_pct"] = gpu
            groups[stage, role].append(total)
    print(
        "| Stage | Process | Samples | Private WS, MiB median [min–max] | Commit, MiB median [min–max] | Mean CPU % | Mean GPU 3D / video encode % |"
    )
    print("| --- | --- | ---: | --- | --- | ---: | --- |")
    for stage in dict.fromkeys(x["stage"] for x in raw["samples"]):
        for label, role in roles.items():
            rows = groups.get((stage, role), [])
            if not rows:
                continue

            def span(k):
                xs = [r[k] for r in rows]
                return f"{median(xs):.2f} [{min(xs):.2f}–{max(xs):.2f}]"

            def gpu(k):
                xs = [r["gpu_pct"][k] for r in rows if k in r["gpu_pct"]]
                return f"{mean(xs):.2f}" if xs else "—"

            cpu = [
                r["cpu_machine_pct"] for r in rows if r["cpu_machine_pct"] is not None
            ]
            cpu_text = f"{mean(cpu):.3f}" if cpu else "—"
            print(
                f"| {stage} | {label} | {len(rows)} | {span('private_ws_mib')} | {span('commit_mib')} | {cpu_text} | {gpu('3D')} / {gpu('VideoEncode')} |"
            )
    print("\n| Stage | Output frames | Superseded arrivals | Repeated surfaces |")
    print("| --- | ---: | ---: | ---: |")
    for stage, (start, end) in counters.items():
        print(
            "| "
            + stage
            + " | "
            + " | ".join(
                str(end.get(k, 0) - start.get(k, 0))
                for k in ["frames", "dropped_frames", "duplicated_frames"]
            )
            + " |"
        )


def dashboard_chart(report, output):
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    from matplotlib.font_manager import FontProperties

    memory = report["memory"]
    labels = ["Dashboard open", "Dashboard closed"]
    values = [
        memory[key]["median_total_mib"]
        for key in ("dashboard_open", "dashboard_closed")
    ]
    font = FontProperties(
        fname=Path(__file__).resolve().parents[1] / "assets/fonts/Manrope.ttf"
    )
    figure, axes = plt.subplots(figsize=(7.2, 1.6), dpi=200)
    figure.patch.set_facecolor("#111213")
    axes.set_facecolor("#111213")
    figure.subplots_adjust(left=0.245, right=0.81, top=0.92, bottom=0.08)
    axes.barh([1, 0], values, height=0.38, color=["#898e94", "#30a46c"])
    top = max(values)
    axes.set(xlim=(0, top * 1.04), ylim=(-0.55, 1.55))
    axes.set_axis_off()
    for y, label, value in zip([1, 0], labels, values):
        axes.annotate(
            label,
            (0, y),
            xytext=(-10, 0),
            textcoords="offset points",
            ha="right",
            va="center",
            color="#e3e5e6",
            fontproperties=font,
            fontsize=11,
        )
        axes.annotate(
            f"{value:.1f} MiB",
            (value, y),
            xytext=(7, 0),
            textcoords="offset points",
            va="center",
            color="#f4f4f5",
            fontproperties=font,
            fontsize=11,
        )
    figure.savefig(output, facecolor=figure.get_facecolor())
    plt.close(figure)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument(
        "--dashboard-chart",
        type=Path,
        metavar="PNG",
        help="plot the open/closed measurements from verify-compatibility.py (requires matplotlib)",
    )
    args = parser.parse_args()
    report = json.loads(args.report.read_text(encoding="utf-8"))
    if args.dashboard_chart:
        dashboard_chart(report, args.dashboard_chart)
    else:
        summarize(report)
