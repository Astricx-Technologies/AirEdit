#!/usr/bin/env python3
"""Check paired 10,000-order desktop runs and summarize actual wheel-to-flush samples."""
import argparse
import re
import statistics
from pathlib import Path


def read_run(log, precise=False):
    text = log.read_text(encoding="utf-8")
    checks = {
        "PASS price rows matches full repaint": 2,
        "PASS shorter price counter matches full repaint": 1,
        "PASS concurrent font and price scroll matches full repaint": 1,
        "PASS 40 partial price scrolls, counter reversal and concurrent font layout": 1,
        "PASS 10000 orders in 1667 blocks, three adjacent prices and one separate": 1,
    }
    if precise:
        checks.update({
            "PASS precise linked scroll matches full repaint": 5,
            "PASS 40 precise price steps, both panes, counter and reversal": 1,
        })
    lines = text.splitlines()
    if ("panicked at" in text or "PASS inactive, invisible window" not in lines
            or any(lines.count(key) != count for key, count in checks.items())):
        raise ValueError(f"{log} is missing a successful inactive window check")

    def fields(pattern):
        hits = re.findall("^" + pattern + "$", text, re.MULTILINE)
        if len(hits) != 1:
            raise ValueError(f"Expected one complete measurement in {log} matching {pattern}")
        return hits[0]

    if precise:
        median, p95, peak, slow120, slow60 = fields(
            r"Precise price steps through flush: median (\d+\.\d+) ms, p95 (\d+\.\d+) ms, max (\d+\.\d+) ms, over 8\.33 ms (\d+), over 16\.67 ms (\d+)")
        median, p95 = float(median), float(p95)
    else:
        median, p95 = map(float, fields(
            r"Price scrolling through flush: median (\d+\.\d+) ms, p95 (\d+\.\d+) ms"))
        slow120, slow60, peak = fields(
            r"Price scrolls through flush over 8\.33 ms: (\d+) of 40, over 16\.67 ms: (\d+) of 40, slowest (\d+\.\d+) ms")
    peak, slow120, slow60 = float(peak), int(slow120), int(slow60)
    if not (0 < median <= p95 <= peak and 0 <= slow60 <= slow120 <= 40):
        raise ValueError(f"Inconsistent timings or sample counts in {log}")
    for hz, over in [(120, slow120), (60, slow60)]:
        # Times are printed to a microsecond. The counters use unrounded values.
        # The native driver reports sorted samples 39, 37 and 20 (zero based).
        for ms, rank in ((peak, 1), (p95, 3), (median, 20)):
            if (ms > 1000 / hz + .0005 and over < rank) or (ms < 1000 / hz - .0005 and over >= rank):
                raise ValueError(f"Timings disagree with the {hz} Hz count in {log}")
    return median, p95, peak, slow120, slow60


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+", help="Folders produced by visual-capture.py for compare-prices")
    parser.add_argument("--require-hz", type=int, choices=[60, 120],
                        help="Fail if any toolkit flush exceeds this frame interval")
    parser.add_argument("--precise", action="store_true",
                        help="Check partial-row gestures through the linked Mac panes")
    args = parser.parse_args()
    files = [root / f"compare-prices-{theme}.log" for root in args.runs for theme in ("white", "slate")]
    if len({file.resolve() for file in files}) != len(files):
        parser.error("Each run must come from a different log")
    try:
        rows = [read_run(path, args.precise) for path in files]
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print("# AirEdit Compare scroll checks\n")
    if args.precise:
        print("Each run measures 20 partial-row steps down the right pane and 20 back up the left, starting with the first movement.")
    else:
        print("Each run measures 40 wheel events after five warm-ups.")
    print("Times include the toolkit flush and use the upper median. "
          "Bitmap capture, display timing and physical input are outside the measurement.\n")
    print("| Run | Median (ms) | p95 (ms) | Slowest (ms) | Over 8.33 ms | Over 16.67 ms |")
    print("|---|---:|---:|---:|---:|---:|")
    for file, (median, p95, peak, count120, count60) in zip(files, rows):
        print(f"| {file.parent.name} · {file.stem.split('-')[-1].title()} "
              f"| {median:.3f} | {p95:.3f} | {peak:.3f} | {count120} | {count60} |")
    medians, _, peaks, counts120, counts60 = zip(*rows)
    print(f"\n{40*len(rows)} measured steps. The median of the run medians was "
          f"{statistics.median(medians):.3f} ms. The slowest step took {max(peaks):.3f} ms. "
          f"{sum(counts120)} exceeded 8.33 ms and {sum(counts60)} exceeded 16.67 ms.")
    if args.require_hz and any(counts120 if args.require_hz == 120 else counts60):
        raise SystemExit(f"Some scroll steps exceeded the {args.require_hz} Hz interval.")


if __name__ == "__main__":
    main()
