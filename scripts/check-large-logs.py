#!/usr/bin/env python3
"""Measure paged open and whole-disk Find separately. See docs/performance.md."""
import argparse
import json
import math
from pathlib import Path
import platform
import shutil
from statistics import median
import subprocess
import tempfile

ROW = 128
BLOCK = 8192
GB = 1_000_000_000
HEADER = "file\tfile_bytes\tloaded_text_bytes\topen_ms\tsearch_ms\tmatches"


def write_log(path, size):
    """Write real rows in 1 MiB batches, with one match near each end and the middle."""
    count, extra = divmod(size, ROW)
    if extra or count < 3:
        raise ValueError("Expected at least three complete rows")
    normal = b"INFO service=photos request=received".ljust(ROW - 1) + b"\n"
    marker = b"WARN service=photos tail-marker".ljust(ROW - 1) + b"\n"
    block = normal * BLOCK
    with path.open("xb") as output:
        cursor = 0
        for index in (0, count // 2, count - 1):
            while index - cursor >= BLOCK:
                output.write(block)
                cursor += BLOCK
            output.write(block[:(index - cursor) * ROW])
            output.write(marker)
            cursor = index + 1


def result(stdout, path, size):
    header, data = stdout.splitlines()
    name, length, loaded, opening, search, matches = data.split("\t")
    if (header != HEADER or name != path.name or int(length) != size
            or not 0 < int(loaded) <= min(size, 192 * 1024) or int(matches) != 3):
        raise ValueError(f"Unexpected benchmark output {data!r}")
    times = [float(opening), float(search)]
    if not all(math.isfinite(t) and t >= 0 for t in times):
        raise ValueError("Invalid timing")
    return dict(open_ms=times[0], search_ms=times[1], loaded_bytes=int(loaded), matches=3)


def self_test():
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "events.log"
        size = ROW * 7
        write_log(path, size)
        lines = path.read_bytes().splitlines(keepends=True)
        assert len(lines) == 7 and all(len(line) == ROW for line in lines)
        assert [i for i, line in enumerate(lines) if b"tail-marker" in line] == [0, 3, 6]
        sample = f"{HEADER}\n{path.name}\t{size}\t{size}\t1.25\t4.50\t3\n"
        assert result(sample, path, size)["search_ms"] == 4.5
        try:
            result(sample.replace("\t3\n", "\t2\n"), path, size)
        except ValueError:
            return
        raise AssertionError("An incomplete scan should fail")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, nargs="?")
    parser.add_argument("--gb", type=int, choices=(1, 5, 10), nargs="+")
    parser.add_argument("--runs", type=int, default=5, choices=range(1, 21))
    parser.add_argument("--directory", type=Path, help="Temporary log volume")
    parser.add_argument("--self-test", action="store_true", help="Only check the recipe and parser")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        print("Log fixture and result parser passed")
        return
    if not args.binary or not args.gb:
        parser.error("provide a binary and explicitly select --gb 1, 5 or 10")
    binary = args.binary.resolve(strict=True)
    version = subprocess.check_output([binary, "--version"], text=True).strip()
    for gb in args.gb:
        size = gb * GB
        with tempfile.TemporaryDirectory(dir=args.directory) as folder:
            if shutil.disk_usage(folder).free < size + 2 * GB:
                raise SystemExit(f"Need at least {gb + 2} GB free including headroom")
            path = Path(folder) / "events.log"
            write_log(path, size)
            samples = []
            for _ in range(args.runs):
                raw = subprocess.check_output([binary, "--benchmark-editor", path], text=True)
                samples.append(result(raw, path, size))
            print(json.dumps(dict(version=version, platform=platform.platform(),
                                  machine=platform.machine(), file_bytes=size,
                                  open_median_ms=median(r["open_ms"] for r in samples),
                                  search_median_ms=median(r["search_ms"] for r in samples),
                                  samples=samples)), flush=True)


if __name__ == "__main__":
    main()
