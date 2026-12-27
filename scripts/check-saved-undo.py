"""Exercise large-file Undo in isolated desktop-qa windows and summarize latency."""

import argparse
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile


def summarize(log):
    samples = re.findall(r"(Undo|Redo) action ([\d.]+) ms flush ([\d.]+) ms", log)
    if len(samples) != 25 or any(
        row[0] != ("Undo" if i % 2 == 0 else "Redo")
        for i, row in enumerate(samples)
    ):
        raise ValueError("Missing or out-of-order Undo and Redo samples")
    # Step 22 starts the extra pixel checks. Those readbacks can disturb
    # the timings of subsequent frames, so keep all earlier steps.
    for name, col in (("Action", 1), ("Through flush", 2)):
        data = sorted(float(row[col]) for row in samples[:21])
        p95 = data[math.ceil(len(data) * 0.95) - 1]
        print(f"{name} (ms, n={len(data)}): median {statistics.median(data):.3f}, p95 {p95:.3f}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="debug executable with desktop-qa")
    parser.add_argument("out", type=Path, help="directory for White and Slate logs")
    parser.add_argument("--report-only", action="store_true", help="summarize existing logs")
    args = parser.parse_args()
    for theme in ("white", "slate"):
        path = args.out / f"{theme}.log"
        if not args.report_only:
            path.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(prefix="airedit-undo-") as tmp, path.open("w") as log:
                env = dict(os.environ, AIREDIT_STATE_DIR=str(Path(tmp) / "state"))
                if sys.platform == "darwin":
                    env.update(AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1")
                subprocess.run(
                    [args.binary.resolve(), "--visual-qa", "saved-undo", theme, tmp,
                     Path(tmp) / "client.png"],
                    env=env,
                    check=True, timeout=120, stdout=log, stderr=subprocess.STDOUT,
                )
        print(path)
        output = path.read_text()
        if not args.report_only and (
            output.count("matches full repaint") != 20
            or "PASS native byte comparisons" not in output
            or "PASS 13 Undo and 12 Redo" not in output
        ):
            raise ValueError(f"Missing verification in {path}")
        summarize(output)


if __name__ == "__main__":
    main()
