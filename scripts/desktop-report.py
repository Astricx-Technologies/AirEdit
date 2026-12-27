#!/usr/bin/env python3
"""Report comparable debug runs and optional paired AppKit logs as local Markdown."""
import argparse
import json
import math
from pathlib import Path
import re
import statistics


# Internal marks share a clock. Parent observations include startup and polling,
# so they must stay separate from the durations computed here.
WARM_PHASES = (
    ("Entry through session setup and toolkit initialization", None, "toolkit init"),
    ("↳ Schedule session loading", None, "session scheduled"),
    ("↳ Initialize toolkit", "session scheduled", "toolkit init"),
    ("Fonts, editor and menus", "toolkit init", "menu"),
    ("Show window", "menu", "window shown"),
    ("Window shown to editor ready", "window shown", "editor ready"),
    ("Editor ready to first draw", "editor ready", "first frame"),
    ("↳ Initialize editor view", "editor ready", "initial update"),
    ("↳ From initial update to first draw", "initial update", "first frame"),
)


def warm_duration(samples, start, finish):
    if any(finish not in row or (start and start not in row) for row in samples):
        return "unmeasured"
    durations = [row[finish] - (row[start] if start else 0) for row in samples]
    if any(not math.isfinite(t) or t < 0 for t in durations):
        raise ValueError(f"Invalid startup interval ending at {finish}")
    return f"{statistics.median(durations):.2f} ms"


def blank_report(machine, reports, runs):
    """Keep individual ordinary launches separate from full workload runs."""
    ram = machine.get("ram_bytes", 0) / (1 << 30)
    lines = [
        "# AirEdit blank window measurements", "",
        f"{machine['os']} · {machine['cpu']} · {ram:g} GiB RAM", "",
        "Each ordinary debug launch has a separate temporary profile. The parent polls "
        "every 2 ms. The first observation has uncontrolled caches. Draw is the window "
        "callback and excludes display presentation. CPU is sampled from seconds two to eight.",
    ]
    for path, run in zip(reports, runs):
        if "first_cache_uncontrolled" not in run or len(run.get("repeat", [])) != 2:
            raise ValueError("Expected three blank launches. Report full workloads separately.")
        samples = [run["first_cache_uncontrolled"], *run["repeat"]]
        lines.extend(["", f"## {path.stem}", "",
                      "| Measurement | Initial | Repeat 1 | Repeat 2 |",
                      "|---|---:|---:|---:|"])
        for row in samples:
            ready, draw = row["launch to editor ready"], row["launch to first frame"]
            if not (0 <= ready <= draw < math.inf):
                raise ValueError("Invalid process launch order.")
        for key, label in (("launch to editor ready", "Launch to ready"),
                           ("launch to first frame", "Launch to draw")):
            lines.append(f"| {label} | " + " | ".join(f"{r[key]:.2f} ms" for r in samples) + " |")
        for key in ("idle CPU %", "macOS physical footprint", "macOS peak footprint",
                    "macOS IOSurface resident", "macOS IOSurface dirty", "RSS MiB", "working set MiB"):
            if any(key in r for r in samples):
                lines.append(f"| {key} | " + " | ".join(str(r.get(key, "unavailable")) for r in samples) + " |")
        lines.extend(["", "Internal timings exclude process creation and parent polling. "
                      "Indented rows subdivide the preceding interval.", "",
                      "| Phase | Initial | Repeat 1 | Repeat 2 |", "|---|---:|---:|---:|"])
        for label, start, finish in WARM_PHASES:
            values = [warm_duration([r], start, finish) for r in samples]
            lines.append(f"| {label} | " + " | ".join(values) + " |")
    return "\n".join(lines) + "\n"


def summarize(reports, native=None):
    runs = [json.loads(p.read_text(encoding="utf-8")) for p in reports]
    machine = runs[0]["hardware"]
    if any(run["hardware"] != machine for run in runs):
        raise ValueError("Choose measurements from the same test machine and OS.")
    if any("repeat" in run for run in runs):
        if native:
            raise ValueError("Use --native with full workload reports.")
        return blank_report(machine, reports, runs)
    for run in runs:
        for group in ("warm", "restore_4mb"):
            for phase in ("launch to editor ready", "launch to first frame"):
                value = statistics.median(row[phase] for row in run[group])
                if value != run[group + "_median"][phase]:
                    raise ValueError(f"Inconsistent median for {group} {phase}")
        if any(row["launch to editor ready"] > row["launch to first frame"]
               for row in [*run["warm"], *run["restore_4mb"], run["first_cache_uncontrolled"]]):
            raise ValueError("The reported editor-ready time follows the first frame.")
    ram = machine.get("ram_bytes", 0) / (1 << 30)
    lines = [
        "# AirEdit desktop measurements", "",
        f"{machine['os']} · {machine['cpu']} · {ram:g} GiB RAM",
        "", "Each column uses a separate ordinary debug run with a disposable profile. "
        "The launch timer begins in the parent process and polls at 2 ms intervals. "
        "Ready means the editor has initialized. Drawing and flushing can finish later.",
        "", "| Measurement | " + " | ".join(p.stem for p in reports) + " | Target |",
        "|---|" + "---:|" * len(reports) + "---|",
    ]

    def record(label, values, target=""):
        lines.append(f"| {label} | " + " | ".join(map(str, values)) + f" | {target} |")

    def phase(label, section, metric, target=""):
        record(label, [f"{r[section][metric]:.2f} ms" for r in runs], target)

    first = [r["first_cache_uncontrolled"] for r in runs]
    phase("First observed launch to ready", "first_cache_uncontrolled", "launch to editor ready",
          "Cold start under 200 ms remains unverified")
    phase("First observed launch to draw", "first_cache_uncontrolled", "launch to first frame")
    phase("Warm launch to ready, median", "warm_median", "launch to editor ready", "Under 100 ms")
    phase("Warm launch to draw, median", "warm_median", "launch to first frame")
    if any("launch to main" in run["warm_median"] for run in runs):
        for section, label in [("first_cache_uncontrolled", "Initial"), ("warm_median", "Warm median")]:
            for key, field in [("launch to main", "entry to main"),
                               ("shared clock to editor ready", "editor ready"),
                               ("shared clock to first frame", "first draw")]:
                values = [r[section].get(key) for r in runs]
                record(f"{label} from process launch to {field}, shared clock",
                       [f"{v:.2f} ms" if v is not None else "unmeasured" for v in values])
    phase("4 MB draft to ready, median", "restore_4mb_median", "launch to editor ready")
    phase("4 MB draft to draw, median", "restore_4mb_median", "launch to first frame")
    phase("1 GB log to first page flush", "fresh_log_1gb", "launch to paged flush", "Under 500 ms")
    record("Blank window idle CPU", [f"{s['idle CPU %']:.3f}%" for s in first], "Under 0.5%")
    for key in ("macOS physical footprint", "macOS peak footprint", "RSS MiB", "working set MiB"):
        if any(key in s for s in first):
            record(key, [s.get(key, "unavailable") for s in first],
                   "Under 60 MB at rest" if key == "macOS physical footprint" else "")

    def timing(label, group, metric=None):
        samples = []
        for run in runs:
            value = run["synthetic_flush"].get(group, {})
            if metric:
                value = value.get(metric, {})
            samples.append(f"{value['p95_ms']:.3f} ms" if "p95_ms" in value else "unmeasured")
        record(label, samples)

    timing("Styled edits, p95", "styled", "styled")
    timing("Linked Compare scrolling, p95", "compare-motion")
    for mode, label in [("plain", "off"), ("ligatures", "on")]:
        for metric in ("typing", "scrolling"):
            timing(f"Two 15 MiB panes, {metric}, ligatures {label}, p95",
                   f"interaction-{mode}", metric)

    lines.extend(["", "The first launch uses uncontrolled caches. The log was freshly written. "
                  "Five warm launches and three draft launches contribute to each median. "
                  "CPU sampling covers about six seconds. Physical footprint, peak footprint, "
                  "resident memory and working set measure different things."])
    lines.extend(["", "## Warm launch breakdown", "",
                  "Each row takes the median of durations measured inside the same launch. "
                  "These intervals exclude process creation and parent polling. "
                  "Indented rows split the preceding interval where timestamps are available. "
                  "Medians need not add up to the median launch time.", "",
                  "| Phase | " + " | ".join(p.stem for p in reports) + " |",
                  "|---|" + "---:|" * len(reports)])
    for label, start, finish in WARM_PHASES:
        values = [warm_duration(r["warm"], start, finish) for r in runs]
        lines.append(f"| {label} | " + " | ".join(values) + " |")
    if native:
        lines.extend(["", "## Mac keyboard timings", "",
                      "This additional debug executable enables AppKit event injection. "
                      "The table uses the 95th percentile of 40 keys after five warmups.",
                      "", "| Ligatures | White | Slate |", "|---|---:|---:|"])
        for name, label in [("native-typing", "Off"), ("native-typing-ligatures", "On")]:
            times = []
            for theme in ("white", "slate"):
                source = (native / f"{name}-{theme}.log").read_text(encoding="utf-8")
                match = re.search(r"PASS AppKit queue through editor flush, 40 samples, .*p95 ([\d.]+) ms", source)
                if not match or "PASS typing matches full repaint" not in source:
                    raise ValueError(f"Incomplete timing or repaint check for {name} {theme}")
                times.append(match[1] + " ms")
            lines.append(f"| {label} | {times[0]} | {times[1]} |")
    lines.extend(["", "The key-to-visible target is under 20 ms at p95. A 60 Hz frame allows "
                  "16.67 ms and a 120 Hz frame allows 8.33 ms. Input tests end at toolkit flush. "
                  "Physical input, compositor delay, presented frame rate and screen latency remain unmeasured."])
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", type=Path, nargs="+")
    parser.add_argument("--native", type=Path, help="Folder with matching White and Slate AppKit logs")
    args = parser.parse_args()
    print(summarize(args.reports, args.native), end="")
