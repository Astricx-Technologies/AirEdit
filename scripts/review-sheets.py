#!/usr/bin/env python3
"""Display paired client captures together for layout review, preserving the originals."""
import argparse
import os
from pathlib import Path
import re
from PIL import Image, ImageDraw

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("gallery", type=Path)
parser.add_argument("destination", type=Path)
args = parser.parse_args()
args.destination.mkdir(parents=True, exist_ok=True)
names = re.findall(r'\]\(([a-z0-9-]+)-white\.png\)', (args.gallery / "index.md").read_text())
if not names:
    raise SystemExit("Generate a paired index first.")
gallery = Path(os.path.relpath(args.gallery, args.destination)).as_posix()
overview = [
    "# AirEdit layout review",
    f"Each of the {len(names)} states appears in White on the left and Slate on the right. "
    f"Use the [full-resolution gallery]({gallery}/index.md) to inspect text and icons.",
    "| Overview | Included views |\n|---|---|",
]
w, h = 392, 246
for first in range(0, len(names), 10):
    views = names[first:first+10]
    sheet = Image.new("RGB", ((w+8)*4, (h+28)*((len(views)+1)//2)), "#d4d6da")
    draw = ImageDraw.Draw(sheet)
    for index, state in enumerate(views):
        x, y = (index % 2)*2*(w+8), (index//2)*(h+28)
        draw.text((x+8, y+4), state, fill="#1a1f26")
        for side, theme in enumerate(("white","slate")):
            with Image.open(args.gallery / f"{state}-{theme}.png") as capture:
                capture.thumbnail((w,h), Image.Resampling.LANCZOS)
                sheet.paste(capture, (x+4+side*(w+8),y+20))
    number = 1 + first // 10
    filename = f"sheet-{number:02}.png"
    sheet.save(args.destination / filename)
    overview[-1] += f"\n| [Sheet {number}]({filename}) | {', '.join(views)} |"
(args.destination / "index.md").write_text("\n\n".join(overview) + "\n", encoding="utf-8")
print(f"Indexed {len(names)} pairs for visual review")
