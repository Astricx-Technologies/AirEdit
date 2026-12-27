#!/usr/bin/env python3
"""Validate both themes of a background Mac typing run and print a Markdown table."""
import argparse
from pathlib import Path
import re

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("run", type=Path, help="Output directory of visual-capture.py")
parser.add_argument("--direct-baseline", type=Path)
parser.add_argument("--queue-baseline", type=Path)
args = parser.parse_args()


def read(folder, test, theme, *checks):
    path = folder / f"{test}-{theme}.log"
    log = path.read_text()
    for check in checks:
        if check not in log:
            raise SystemExit(f"{path} missing {check}")
    return log


def timing(folder, test, theme):
    if test.startswith("queued"):
        log = read(folder, test, theme, "PASS typing matches full repaint",
                   "PASS Toolkit queue through editor flush, 40 samples")
        frames = re.findall(r"^frame (\d+) .*? total ([\d.]+)", log, re.M)
        if [int(i) for i, _ in frames] != list(range(1, 46)):
            raise SystemExit(f"{test} {theme} missing queued frames")
        ms = sorted(float(value) for _, value in frames[5:])
        return ms[37], max(ms)
    log = read(folder, test, theme, "PASS text input matches full repaint",
               "PASS inactive, invisible window", "50 exact insertions and caret positions")
    match = re.search(r"^total: median [\d.]+ ms, p95 ([\d.]+) ms, max ([\d.]+) ms$", log, re.M)
    if not match:
        raise SystemExit(f"{test} {theme} missing total time")
    return tuple(map(float, match.groups()))


print("# Typing through frame flush\n")
print("Times in milliseconds for 40 edits per row. Direct tests exclude ten warmup edits. "
      "The toolkit queue includes the event loop and drops the first five edits. "
      "Each baseline covers only its own input path. These measurements end before display presentation.\n")
print("| Input | Theme | Ligatures | Baseline p95 | Current p95 | Current max |")
print("|---|---|---|---:|---:|---:|")
for theme in ("white", "slate"):
    read(args.run, "tab-motion", theme, "PASS moving tab strip matches full repaint",
         "PASS reordered tab strip matches full repaint", "PASS tab motion, interrupted reorder")
    for suffix in ("", "-ligatures"):
        read(args.run, "typing-edge" + suffix, theme, "PASS horizontal edge matches full repaint",
             "PASS composition matches full repaint", "PASS wrap boundary matches full repaint",
             "PASS local typing across horizontal edge, selection replacement, composition and wrapping")
        for source in ("typing-code", "typing-log", "typing-code-palette",
                       "typing-log-palette", "queued-typing"):
            case = source + suffix
            old = args.queue_baseline if source == "queued-typing" else args.direct_baseline
            before = f"{timing(old, case, theme)[0]:.3f}" if old else "—"
            now, peak = timing(args.run, case, theme)
            print(f"| [{source}]({args.run.name}/{case}-{theme}.log) | {theme.title()} "
                  f"| {'On' if suffix else 'Off'} | {before} | {now:.3f} | {peak:.3f} |")
