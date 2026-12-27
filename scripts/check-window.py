#!/usr/bin/env python3
"""Check native Mac resize, minimize and restore on disposable AirEdit windows."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

from PIL import Image, ImageChops

STATES = ("window-panes", "window-wide", "window-editor", "window-split", "window-settings", "window-json")
SIZES = ((1340, 820), (790, 425), (1180, 740))


def compare(first, settled, size, scale):
    with Image.open(first) as a, Image.open(settled) as b:
        expected = tuple(int(n * scale) for n in size)
        if a.size != expected or b.size != expected:
            return f"expected {expected}, got {a.size} and {b.size}"
        left = a.convert("RGB")
        if max(hi - lo for lo, hi in left.getextrema()) < 60:
            return "blank client"
        box = ImageChops.difference(left, b.convert("RGB")).getbbox()
        if box:
            return f"different pixels in {box}"
    return "Pass"


def check_case(binary, root, output, state, theme, report):
    name = f"{state}-{theme}"
    case = root.parent / name
    case.mkdir()
    env = dict(os.environ, AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1",
               AIREDIT_STATE_DIR=str(case / "state"))
    result = subprocess.run([binary, "--visual-qa", state, theme, root, case / f"{name}.png"],
                            capture_output=True, text=True, env=env, timeout=30)
    log = result.stdout + result.stderr
    (output / f"{name}.log").write_text(log)
    for path in case.glob(f"{name}*.png"):
        shutil.copyfile(path, output / path.name)
    required = ("PASS inactive, invisible window", "PASS observed NSWindow miniaturized",
                "PASS after restore matches full repaint",
                f"PASS native window restored {state} focus and content")
    if result.returncode or "panicked at" in log or not all(mark in log for mark in required):
        raise ValueError(f"Native window check failed. See [{name}.log]({name}.log)")

    def frame(suffix):
        return case / f"{name}{suffix}.png"

    with Image.open(frame(".before")) as image:
        scale = image.width / SIZES[-1][0]
    if scale not in (1, 2):
        raise ValueError(f"Unexpected display scale {scale}")

    # A stable pair of frames can still be missing both buttons. Check the
    # Save or Close glyphs after caret motion, before resize forces a redraw.
    if state in ("window-panes", "window-wide", "window-split"):
        y, centers = (91, (550, 1160)) if state != "window-split" else (52, (573, 1163))
        with Image.open(frame(".before")) as image:
            for x in centers:
                box = tuple(int(v * scale) for v in (x - 9, y - 9, x + 9, y + 9))
                lo, hi = image.crop(box).convert("L").getextrema()
                if hi - lo < 60:
                    raise ValueError(f"Pane action missing at ({x}, {y}) in {name}.before.png")

    pairs = [(f".resize-{i}-first", f".resize-{i}-settled", size)
             for i, size in enumerate(SIZES)]
    pairs.extend([(".before", ".resize-2-settled", SIZES[-1]),
                  (".resize-2-settled", "", SIZES[-1]),
                  ("", ".settled", SIZES[-1])])
    failures = 0
    for first, settled, size in pairs:
        a, b = frame(first), frame(settled)
        verdict = compare(a, b, size, scale)
        failures += verdict != "Pass"
        report.append(f"| [{a.stem}]({a.name}) | [{b.stem}]({b.name}) | {verdict} |")
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="Debug AirEdit compiled with desktop-qa")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("These checks require AppKit")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    report = ["# AirEdit native window checks", "",
              "Each run uses an inactive, transparent window and an isolated profile. "
              "Images are AppKit client captures. The restore frame is the first sample "
              "after the window returns. The final sample follows a full repaint.", ""]
    failed = []
    with TemporaryDirectory(prefix="airedit-window-") as temp:
        root = Path(temp).resolve() / "audit-app"
        subprocess.run([sys.executable, Path(__file__).with_name("visual-fixtures.py"), root],
                       check=True)
        for theme in ("white", "slate"):
            for state in STATES:
                name = f"{state}-{theme}"
                report.extend([f"## [{name}]({name}.log)", "",
                               "| First image | Reference | RGB match |", "|---|---|---|"])
                try:
                    errors = check_case(args.binary.resolve(), root, output, state, theme, report)
                except (ValueError, OSError, subprocess.TimeoutExpired) as error:
                    report.extend(["", str(error)])
                    errors = 1
                    print(error, flush=True)
                if errors:
                    failed.append(name)
                print(name, "FAILED" if errors else "6/6 passed", flush=True)
                report.append("")
    (output / "results.md").write_text("\n".join(report))
    if failed:
        raise SystemExit("Failed window checks for " + ", ".join(failed))


if __name__ == "__main__":
    main()
