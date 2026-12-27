#!/usr/bin/env python3
"""Compare the editor client areas represented in the supplied screenshots."""
from pathlib import Path
import argparse
import numpy as np
from PIL import Image, ImageDraw

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("root", type=Path, help="Directory containing the references folder")
parser.add_argument("--captures", type=Path, help="Override the source of current client captures")
parser.add_argument("--output", type=Path, help="Keep the original comparison archive unchanged")
args = parser.parse_args()
root = args.root
captures = args.captures or root / "captures"
output = args.output or root
(output / "comparisons").mkdir(parents=True, exist_ok=True)
missing = []
# Only the reference is cropped to remove the surrounding chat and OS title bar.
# Raw captures and raw references stay in their original directories.
areas = {
    "editor-white": (353, 287, 2173, 1374),
    "editor-slate": (567, 283, 1959, 1223),
    "compare-white": (29, 112, 2194, 1481),
    "history-white": (29, 112, 2194, 1482),
    "palette-white": (29, 112, 2194, 1482),
    "changes-white": (265, 99, 2085, 1185),
    "find-files-white": (29, 112, 2194, 1483),
    "split-white": (29, 111, 2194, 1481),
    "settings-white": (1, 122, 2194, 1490),
    "json-white": (343, 102, 1923, 1044),
}

def blocks(image):
    pixels = np.asarray(image.convert("L"), dtype=np.float64)
    h, w = pixels.shape
    return pixels[: h // 8 * 8, : w // 8 * 8].reshape(h // 8, 8, w // 8, 8)

def ssim(left, right):
    a, b = blocks(left), blocks(right)
    am = a.mean(axis=(1, 3))
    bm = b.mean(axis=(1, 3))
    da = a - am[:, None, :, None]
    db = b - bm[:, None, :, None]
    av, bv, ab = (v.mean(axis=(1, 3)) for v in (da * da, db * db, da * db))
    c1, c2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    return ((2 * am * bm + c1) * (2 * ab + c2) /
            ((am * am + bm * bm + c1) * (av + bv + c2))).mean()

report = ["# Reference comparison", "",
          "SSIM is computed on 8×8 luminance blocks after matching the reference client-area dimensions.",
          "The references vary in crop, sample content, and exact viewport. No pixels inside the matched client region are masked.",
          "The three bands use the full width of each capture. The top 36 points include the tab row, "
          "and the bottom 28 points cover the status area. The middle spans the rest of the client.",
          "The 0.95 target applies only to comparable static regions. Different toolbars, overlays, text, "
          "and source aspect ratios also affect these bands.",
          "", "| View | Whole client | Tabs | Middle | Status |", "| --- | ---: | ---: | ---: | ---: |"]
for name, area in areas.items():
    ref_file = root / "references" / f"{name}.png"
    cap_file = captures / f"{name}.png"
    if not (ref_file.is_file() and cap_file.is_file()):
        missing.append(name)
        report.append(f"| {name} | Missing image | | | |")
        continue
    capture = Image.open(cap_file).convert("RGB")
    reference = Image.open(ref_file).convert("RGB").crop(area)
    matched = reference.resize(capture.size, Image.Resampling.LANCZOS)
    score = ssim(capture, matched)
    width, height = capture.size
    scale = height / 740
    edges = [0, round(36 * scale), height - round(28 * scale), height]
    scores = []
    for top, bottom in zip(edges, edges[1:]):
        region = (0, top, width, bottom)
        scores.append(ssim(capture.crop(region), matched.crop(region)))
    report.append(f"| [{name}](comparisons/{name}.png) | {score:.3f} | " +
                  " | ".join(f"{value:.3f}" for value in scores) + " |")
    canvas = Image.new("RGB", (width * 2 + 16, height + 27), "#eef0f4")
    canvas.paste(matched, (0, 27))
    canvas.paste(capture, (width + 16, 27))
    labels = ImageDraw.Draw(canvas)
    labels.text((8, 7), "Approved reference area (rescaled to capture dimensions)", fill="#151923")
    labels.text((width + 24, 7), "Unmodified AirEdit client capture", fill="#151923")
    canvas.save(output / "comparisons" / f"{name}.png")
(output / "results.md").write_text("\n".join(report) + "\n", encoding="utf-8")

if missing:
    raise SystemExit("Missing comparison images for " + ", ".join(missing))
print(f"Compared {len(areas)} reference areas with the current client captures")
