#!/usr/bin/env python3
"""Check the AirEdit name and the folded ribbon at each bundled resolution."""
import argparse
from pathlib import Path
import math
import plistlib
import re
import xml.etree.ElementTree as ET
import struct
import subprocess
import sys
import tempfile

from PIL import Image

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--windows-resources", type=Path,
                    help="raw .rsrc section from the linked Windows executable")
args = parser.parse_args()
base = Path("assets/app-icon")
mac = plistlib.loads(Path("packaging/macos/Info.plist").read_bytes())
assert mac["CFBundleName"] == mac["CFBundleDisplayName"] == "AirEdit"
assert mac["CFBundleExecutable"] == "airedit"
assert mac["CFBundleIconFile"] == "AirEdit.icns"
icns = base / mac["CFBundleIconFile"]


def check_icon(image, label, expected):
    image.load()
    assert image.size == (expected, expected), label
    last = expected - 1
    for corner in ((0, 0), (0, last), (last, 0), (last, last)):
        assert image.getpixel(corner)[3] == 0, (label, corner)
    # All four central pixels should show the white tile, even at 16 px.
    for x in (expected // 2 - 1, expected // 2):
        for y in (expected // 2 - 1, expected // 2):
            r, g, b, a = image.getpixel((x, y))
            assert min(r, g, b) > 225 and a > 245, (label, x, y)
    # At desktop sizes, check the actual opening. A tiny white dot, a
    # shifted fold, or a circle would also pass the four-pixel check.
    if expected >= 128:
        radii = []
        for step in range(12):
            angle = step * math.pi / 6
            for radius in range(1, expected // 5):
                x = int(expected / 2 + radius * math.cos(angle))
                y = int(expected / 2 + radius * math.sin(angle))
                red, _, blue, _ = image.getpixel((x, y))
                if blue - red >= 25:
                    radii.append(radius / expected)
                    break
        assert len(radii) == 12, (label, "missing fold")
        for i in range(6):
            diameter = radii[i] + radii[i + 6]
            assert abs(radii[i] - radii[i + 6]) < .025, (label, "center", radii)
            lower, upper = (.185, .22) if i % 2 else (.16, .19)
            assert lower <= diameter <= upper, (label, "opening", radii)
        assert sum(radii[1::2]) > 1.06 * sum(radii[::2]), (label, "hexagon", radii)
    # Look within the arms away from crease shadows and antialiased edges.
    for x, y in ((.29, .39), (.5, .28), (.71, .39), (.71, .61), (.5, .72), (.29, .61)):
        r, g, b, a = image.getpixel((int(x * expected), int(y * expected)))
        assert b - r > 55 and b > g and a > 235, (label, x, y)


with Image.open(base / "source.png") as master:
    assert master.width >= 1024
    check_icon(master, "source", master.width)

for width in (48, 64, 128, 256):
    with Image.open(base / f"airedit-{width}.png") as icon:
        check_icon(icon, "Linux", width)
print("PASS master and four Linux icons")

with Image.open(base / "AirEdit.ico") as ico:
    for width in (16, 24, 32, 48, 64, 128, 256):
        size = (width, width)
        assert size in ico.info["sizes"], size
        check_icon(ico.ico.getimage(size), "Windows", width)
print("PASS seven Windows icon sizes")

# An .ico can be valid even when the linker dropped the resource object.
# Test the linked bytes separately from the source artwork.
if args.windows_resources:
    resources = args.windows_resources.read_bytes()
    raw = (base / "AirEdit.ico").read_bytes()
    count = struct.unpack_from("<H", raw, 4)[0]
    assert count == 7
    for index in range(count):
        width, height, length, offset = struct.unpack_from("<BB6xII", raw, 6 + 16 * index)
        assert length and offset + length <= len(raw)
        assert raw[offset:offset + length] in resources, f"missing linked icon {width or 256}"
        print("PASS embedded icon", width or 256, height or 256)
    metadata = Path("packaging/windows/AirEdit.rc").read_text()
    entries = re.findall(r'VALUE "(\w+)", "([^"]+)\\0"', metadata)
    assert len(entries) == 7
    for key, value in entries:
        # String values start on a DWORD boundary after the UTF-16 key.
        name = (key + "\0").encode("utf-16le")
        expected = (value + "\0").encode("utf-16le")
        start = resources.find(name)
        assert start >= 0, f"missing {key}"
        value_at = (start + len(name) + 3) & ~3
        assert resources.startswith(expected, value_at), f"incorrect {key}"
        print("PASS Windows resource", key, value)

if sys.platform == "darwin":
    # Pillow omits the ARGB ic04 and ic05 entries. Read them with iconutil.
    with tempfile.TemporaryDirectory() as directory:
        folder = Path(directory) / "AirEdit.iconset"
        subprocess.run(["iconutil", "--convert", "iconset", "--output", folder, icns], check=True)
        for width in (16, 32, 128, 256, 512):
            for suffix, scale in (("", 1), ("@2x", 2)):
                name = f"icon_{width}x{width}{suffix}.png"
                with Image.open(folder / name) as icon:
                    check_icon(icon, name, width * scale)
    print("PASS ten macOS renditions at 1x and 2x")
else:
    with Image.open(icns) as icon:
        check_icon(icon, "macOS", 1024)
    print("PASS macOS master. Full iconset verification requires iconutil.")

for file, terms in (
    ("packaging/linux/airedit.desktop", ["Name=AirEdit", "Icon=airedit", "Exec=airedit -- %F"]),
    ("packaging/windows/AirEdit.rc", ["AirEdit.ico"]),
    ("packaging/windows/AirEdit.nsi", ['Name "AirEdit"', "AirEdit.exe", "AirEdit.ico"]),
    ("packaging/macos/bundle.sh", ["AirEdit.icns"]),
):
    source = Path(file).read_text(encoding="utf-8")
    assert all(term in source for term in terms), file
print("PASS platform names, icons and desktop launcher references")

# Check launch declarations without installing anything or modifying a
# user's preferred handlers. Desktop shell behavior needs its own OS run.
assert mac["CFBundleIdentifier"] == "app.rustypad.editor"
assert any(entry["CFBundleTypeRole"] == "Editor" and entry["LSHandlerRank"] == "Alternate"
           and {"public.plain-text", "public.source-code"} <= set(entry["LSItemContentTypes"])
           for entry in mac["CFBundleDocumentTypes"])
desktop = Path("packaging/linux/airedit.desktop").read_text().splitlines()
assert "Exec=airedit -- %F" in desktop and "StartupWMClass=AirEdit" in desktop
assert any(row.startswith("MimeType=") and "text/plain;" in row for row in desktop)
installer = Path("packaging/windows/AirEdit.nsi").read_text()
assert 'RequestExecutionLevel user' in installer
assert r'!define AppKey "Software\Classes\Applications\AirEdit.exe"' in installer
assert r'WriteRegStr HKCU "${AppKey}\shell\open\command" "" ' + r"""'"$INSTDIR\AirEdit.exe" -- "%1"'""" in installer
assert 'DeleteRegKey HKCU "${AppKey}"' in installer and 'UserChoice' not in installer
formats = re.findall(r"^\s*!insertmacro Accept (\w+)$", installer, re.M)
assert len(formats) == len(set(formats))
assert {"bat", "cmd", "txt", "md", "log", "json", "xml", "csv", "tsv", "rs", "java", "py"} <= set(formats)
print(f"PASS launch declarations and {len(formats)} Windows Open With extensions (source only)")

# Every shipped UI asset must be local, registered and covered by the
# license text included in the application. Check both directions.
registry = Path("src/icons.rs").read_text(encoding="utf-8")
file_block = registry.partition("file_icons! {")[2].partition("}")[0]
hugeicons = set(re.findall(r'hugeicon!\("([\w-]+)"\)', registry))
material = set(re.findall(r'=> "([\w-]+)"', file_block))
material.update(re.findall(r'icons/material/([\w-]+)\.svg', registry))
for family, expected, license_name in (
    ("hugeicons", hugeicons, "Hugeicons"),
    ("material", material, "Material-Icon-Theme"),
    ("devicon", set(re.findall(r'icons/devicon/([a-z]+)\.svg', registry)), "Devicon"),
):
    directory = Path("assets/icons") / family
    registered = {p.stem for p in directory.glob("*.svg")}
    assert registered == expected and registered, (family, registered ^ expected)
    license_path = Path("assets/licenses") / f"{license_name}.txt"
    assert f'include_str!("../{license_path.as_posix()}")' in registry
    assert "Permission is hereby granted" in license_path.read_text(encoding="utf-8")
    for name in registered:
        path = directory / f"{name}.svg"
        icon = ET.parse(path).getroot()
        assert icon.tag.rsplit("}", 1)[-1] == "svg" and len(icon), path
        for element in icon.iter():
            assert element.tag.rsplit("}", 1)[-1] not in {"script", "foreignObject"}, path
            for key, value in element.attrib.items():
                if key.rsplit("}", 1)[-1] == "href":
                    assert value.startswith("#"), path
    print(f"PASS {len(registered)} {family} SVGs and bundled license")

font_source = Path("src/fonts.rs").read_text(encoding="utf-8")
embedded_fonts = set(re.findall(r'include_bytes!\("\.\./assets/fonts/([^"]+)"\)', font_source))
assert embedded_fonts == {"AirEditMono-Regular.ttf", "JetBrainsMonoNL-Regular.ttf"}, embedded_fonts
assert all((Path("assets/fonts") / filename).is_file() for filename in embedded_fonts)
assert 'include_str!("../assets/licenses/JetBrains-Mono-OFL.txt")' in registry
assert "AirEdit Mono" in registry
print("PASS two embedded editor faces and font license")
