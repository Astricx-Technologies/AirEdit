#!/usr/bin/env python3
"""Measure the same native startup and large-file path in two AirEdit builds."""
from pathlib import Path
import re
import select
import statistics
import subprocess
import sys
import time

baseline, candidate, sample = (Path(arg).resolve() for arg in sys.argv[1:4])
repetitions = 3

def startup(binary):
    with subprocess.Popen([str(binary), "--demo", "--profile-startup"],
                          stderr=subprocess.PIPE, text=True) as event:
        try:
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                ready, _, _ = select.select([event.stderr], [], [], 1)
                if not ready:
                    continue
                line = event.stderr.readline()
                if not line:
                    break
                match = re.search(r"first frame: ([0-9.]+) ms", line)
                if match:
                    time.sleep(0.9)
                    rss = subprocess.check_output(["ps", "-o", "rss=", "-p", str(event.pid)], text=True)
                    return float(match[1]), int(rss.strip()) / 1024
            raise RuntimeError(f"No first-frame measurement from {binary}")
        finally:
            if event.poll() is None:
                event.terminate()
                event.wait(timeout=5)

def large_file(binary):
    output = subprocess.check_output([str(binary), "--benchmark-editor", str(sample)], text=True)
    _, row = output.splitlines()
    file, size, loaded, open_ms, search_ms, matches = row.split("\t")
    return float(open_ms), float(search_ms), int(size), int(loaded), int(matches)

print("| Build | First frame ms | Idle RSS MiB | 100 MiB open ms | 100 MiB find ms |")
print("| --- | ---: | ---: | ---: | ---: |")
for label, binary in [("0.3.0", baseline), ("0.4.0", candidate)]:
    native = [startup(binary) for _ in range(repetitions)]
    files = [large_file(binary) for _ in range(repetitions)]
    medians = [statistics.median(column) for column in [*zip(*native), *list(zip(*files))[:2]]]
    print(f"| {label} | " + " | ".join(f"{metric:.2f}" for metric in medians) + " |")
    print(f"<!-- {label} input={files[0][2]} bytes, resident page text={files[0][3]} bytes, matches={files[0][4]} -->")
