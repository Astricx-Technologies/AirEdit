"""Measure idle, editing, file notifications and JSON Compare separately from image capture."""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import sys
import tempfile


def run(binary, output, case, theme, name):
    with tempfile.TemporaryDirectory(prefix="airedit-footprint-") as temp:
        root = Path(temp).resolve()
        env = dict(os.environ, AIREDIT_STATE_DIR=str(root / "state"),
                   AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1")
        env.pop("AIREDIT_QA_COLD_COMPARE_SYNTAX", None)
        args = [binary, "--visual-qa", case, theme, root, root / "client.png"]
        if case == "startup-footprint":
            args.append("--profile-startup")
        if case == "watch-flow":
            env["AIREDIT_QA_WATCH"] = "1"
        result = subprocess.run(args, env=env, capture_output=True, text=True, timeout=40)
        log = result.stderr
        path = output / f"{name}.log"
        path.write_text(log, encoding="utf-8")
        if result.returncode or "panicked at" in log:
            raise SystemExit(f"Failed {case}. See {path}")

    def sample(point):
        record = {}
        for metric in ("Physical footprint", "Resident", "Peak RSS"):
            values = re.findall(rf"^{metric} at {point} (\d+) bytes$", log, re.M)
            if len(values) != 1:
                raise SystemExit(f"Missing or repeated {metric} at {point} in {path}")
            record[metric] = int(values[0])
        return record

    if case == "typing-cache":
        if "PASS local typing fixture closed after styling 100000 numbers" not in log:
            raise SystemExit(f"Incomplete syntax lifetime check. See {path}")
        return {stage: sample(f"{stage} JSON") for stage in ("before", "parsed", "closed")}

    if case == "watch-flow":
        before, start, rest = log.partition("Begin unrelated writes")
        unrelated, end, active = rest.partition("End unrelated writes")
        if not (start and end and "Disk check" in before
                and "PASS atomic replacement detected" in active
                and "PASS background change detected on switch" in active
                and "PASS deleted file detected" in active
                and "PASS file recreation detected and both buffers preserved" in active):
            raise SystemExit(f"Incomplete external change test. See {path}")
        if "Disk check" in unrelated:
            raise SystemExit(f"Unrelated writes triggered a check. See {path}")
        return {"unrelated_writes": 80, "checks_during_writes": 0,
                "checks_after_writes": active.count("Disk check")}

    if case == "startup-footprint":
        if ("PASS blank client" not in log or "Backing scale" in log or
                "PASS 64 edits, 64 scrolls and six resizes without readback" not in log):
            raise SystemExit(f"Incomplete window check or unexpected readback. See {path}")
        stages = (["show"] + [f"idle {i}" for i in range(1, 6)] +
                  ["draft", "typed", "scrolled"] + [f"resize {i}" for i in range(1, 7)] +
                  [f"settled {i}" for i in range(1, 5)])
        report = {"ready": sample("ready")}
        for event in ("editable buffer", "first frame"):
            values = re.findall(rf"^airedit {event}: ([0-9.]+) ms$", log, re.M)
            if len(values) != 1:
                raise SystemExit(f"Missing or repeated {event} timing in {path}")
            report[event.replace(" ", "_") + "_ms"] = float(values[0])
        for stage in stages:
            row = re.findall(rf"^Client at {stage} (\d+) us wall, (\d+) us CPU, (\d+) paints$", log, re.M)
            if len(row) != 1:
                raise SystemExit(f"Missing or repeated {stage} counters in {path}")
            wall, cpu, paints = map(int, row[0])
            report[stage] = dict(sample(stage), wall_us=wall, cpu_us=cpu, paints=paints)
        for interval, last in [("idle", 5), ("settled", 4)]:
            first, final = report[f"{interval} 1"], report[f"{interval} {last}"]
            duration = final["wall_us"] - first["wall_us"]
            report[f"{interval}_cpu_percent"] = 100 * (final["cpu_us"] - first["cpu_us"]) / duration
            report[f"{interval}_paints"] = final["paints"] - first["paints"]
        for first, last in [("draft", "typed"), ("typed", "scrolled")]:
            if report[last]["paints"] <= report[first]["paints"]:
                raise SystemExit(f"No draw during {last}. See {path}")
        return report

    timings = [float(v) for v in re.findall(r"JSON changes worker ([0-9.]+) ms", log)]
    images = case.endswith("bitmaps")
    if (len(timings) != 5 or log.count("Undo verified byte for byte") != 5
            or log.count("Backing scale") != (10 if images else 0)
            or f"PASS 5 cycles of search, transfer and Undo, bitmaps {str(images).lower()}" not in log):
        raise SystemExit(f"Incomplete comparison checks. See {path}")
    return {
        "before_picker": sample("cycle 0 step 0"),
        "picker": sample("cycle 0 step 1"),
        "after_undo": [sample(f"cycle {i} step 5") for i in range(5)],
        "settled": sample("settled"),
        "index_ms": timings,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Use the Mac desktop-qa debug executable")
    binary = args.binary.resolve(strict=True)
    args.output.mkdir(parents=True, exist_ok=True)
    machine = subprocess.check_output(
        ["sysctl", "-n", "hw.memsize", "machdep.cpu.brand_string"], text=True
    ).splitlines()
    summary = {"os": platform.mac_ver()[0], "ram_bytes": int(machine[0]), "cpu": machine[1],
               "units": "Memory in bytes, index time in milliseconds"}
    summary["blank"] = [run(binary, args.output, "startup-footprint", "white",
                            f"blank-{n}") for n in range(1, 4)]
    for theme in ("white", "slate"):
        name = f"syntax-{theme}"
        summary[name] = run(binary, args.output, "typing-cache", theme, name)
        name = f"watch-{theme}"
        summary[name] = run(binary, args.output, "watch-flow", theme, name)
    timings = []
    for mode in ("memory", "bitmaps"):
        for theme in ("white", "slate"):
            name = f"{mode}-{theme}"
            result = run(binary, args.output, f"json-diff-value-{mode}", theme, name)
            summary[name] = result
            if mode == "memory":
                timings.extend(result["index_ms"])
    summary["median_index_ms_without_images"] = statistics.median(timings)
    blanks = summary["blank"]
    # A blank buffer already exists before native rendering allocates window
    # surfaces. Report both, so the smaller pre-paint sample cannot hide them.
    summary["blank_medians"] = {
        "main_to_editable_ms": statistics.median(row["editable_buffer_ms"] for row in blanks),
        "main_to_frame_ms": statistics.median(row["first_frame_ms"] for row in blanks),
        "ready_bytes": statistics.median(row["ready"]["Physical footprint"] for row in blanks),
        "idle_bytes": statistics.median(row["idle 5"]["Physical footprint"] for row in blanks),
        "idle_cpu_percent": statistics.median(row["idle_cpu_percent"] for row in blanks),
    }
    print("Blank window medians", summary["blank_medians"])
    report = args.output / "footprint.json"
    report.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(f"PASS three window cycles, two dense JSON tabs, two folder watches and 20 exact transfers with Undo. See {report}")


if __name__ == "__main__":
    main()
