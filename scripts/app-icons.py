#!/usr/bin/env python3
"""Regenerate AirEdit's platform icon assets from the supplied artwork."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from PIL import Image

assets = Path(__file__).resolve().parents[1] / "assets" / "app-icon"
with Image.open(assets / "source.png") as source:
    image = source.convert("RGBA")

if image.width != image.height:
    raise ValueError("The app icon source must be square")


def resized(size):
    return image.resize((size, size), Image.Resampling.LANCZOS)


for size in (48, 64, 128, 256):
    resized(size).save(assets / f"airedit-{size}.png", optimize=True)

windows_sizes = (16, 24, 32, 48, 64, 128, 256)
frames = [resized(size) for size in windows_sizes]
frames[-1].save(
    assets / "AirEdit.ico",
    append_images=frames[:-1],
    sizes=[frame.size for frame in frames],
    bitmap_format="bmp",
)

with TemporaryDirectory() as staging:
    iconset = Path(staging) / "AirEdit.iconset"
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        resized(size).save(iconset / f"icon_{size}x{size}.png", optimize=True)
        resized(2 * size).save(iconset / f"icon_{size}x{size}@2x.png", optimize=True)
    subprocess.run(
        ["iconutil", "--convert", "icns", "--output", assets / "AirEdit.icns", iconset],
        check=True,
    )
