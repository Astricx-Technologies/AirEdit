#!/usr/bin/env python3
"""Check AirEdit file reader throughput on identical text with three line endings.

Uses the local --benchmark-editor path. Times exclude UI, search and startup.
"""
import argparse
import json
from pathlib import Path
import statistics
import subprocess
import tempfile

ROWS = 131072
ROW = "A12345  Server log रिपोर्ट まとめ 🙂".encode().ljust(126, b".")
TAIL = b"tail-marker"


def measure(binary, directory):
    paths = []
    for name, ending in [("lf", b"\n"), ("crlf", b"\r\n"), ("cr", b"\r")]:
        path = directory / f"{name}.txt"
        path.write_bytes((ROW + ending) * ROWS + TAIL)
        paths.append(path)
    samples = {p.name: [] for p in paths}
    expected = (len(ROW) + 1) * ROWS + len(TAIL)
    for _ in range(6):
        output = subprocess.check_output(
            [binary, "--benchmark-editor", *paths], text=True, timeout=30
        )
        lines = output.splitlines()[1:]
        if len(lines) != len(paths):
            raise SystemExit("Missing benchmark results")
        for line, path in zip(lines, paths):
            name, size, loaded, elapsed, _, hits = line.split("\t")
            if (name != path.name or int(size) != path.stat().st_size
                    or int(loaded) != expected or hits != "1"):
                raise SystemExit(f"Incorrect decode or search result for {path.name}")
            samples[name].append(float(elapsed))
    return {name: {"first": times[0], "warm": times[1:],
                   "median": statistics.median(times[1:])}
            for name, times in samples.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="airedit-endings-") as temp:
        report = measure(args.binary.resolve(), Path(temp))
    data = json.dumps(report, indent=2) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(data)
    print(data, end="")


if __name__ == "__main__":
    main()
