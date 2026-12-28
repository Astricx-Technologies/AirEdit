"""Set Finder icon positions on the mounted AirEdit image without opening Finder."""
import argparse
import plistlib
from pathlib import Path

from ds_store import DSStore
from mac_alias import Alias

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("volume", type=Path)
parser.add_argument("--verify", action="store_true", help="Check the mounted final image without writing")
args = parser.parse_args()
root = args.volume.resolve()
if not root.is_mount() or (root / "Applications").readlink() != Path("/Applications"):
    raise ValueError("Expected the mounted installer")
shortcut = "Privacy & Security.inetloc"
with (root / shortcut).open("rb") as f:
    if plistlib.load(f) != {"URL": "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension"}:
        raise ValueError("Unexpected System Settings destination")
positions = {
    "AirEdit.app": (245, 178),
    "Applications": (545, 178),
    shortcut: (537, 362),
    "First Open.pdf": (685, 362),
}
for name in positions:
    if not (root / name).exists():
        raise ValueError(f"Missing {name}")

artwork = root / ".background.tiff"
path = str(root / ".DS_Store")
if not args.verify:
    # Store the normal Finder mount path, never the build machine's temporary directory.
    alias = Alias.for_file(str(artwork))
    alias.volume.posix_path = b"/Volumes/AirEdit"
    alias.target.folder_name = b"AirEdit"
    background = alias.to_bytes()
    with DSStore.open(path, "w+") as store:
        folder = store["."]
        folder["vSrn"] = ("long", 1)
        folder["icvl"] = (b"type", b"icnv")
        folder["bwsp"] = {
            "ShowToolbar": False, "ShowStatusBar": False, "ShowTabView": False,
            "ShowSidebar": False, "ShowPathbar": False, "ContainerShowSidebar": False,
            # The 502 pt canvas needs room for the title, path and status bars.
            # Finder can keep those bars visible regardless of this folder's preferences.
            "PreviewPaneVisibility": False, "WindowBounds": "{{140, 120}, {790, 590}}",
        }
        folder["icvp"] = {
            "viewOptionsVersion": 1, "backgroundType": 2, "backgroundImageAlias": background,
            # Without all three color components Finder can discard the icon view,
            # even for a picture background, and fall back to a blank white window.
            "backgroundColorRed": 1.0, "backgroundColorGreen": 1.0, "backgroundColorBlue": 1.0,
            "gridOffsetX": 0.0, "gridOffsetY": 0.0, "gridSpacing": 100.0,
            "arrangeBy": "none", "showIconPreview": True, "showItemInfo": False,
            "labelOnBottom": True, "iconSize": 92.0, "textSize": 12.0,
            "scrollPositionX": 0.0, "scrollPositionY": 0.0,
        }
        for name, point in positions.items():
            store[name]["Iloc"] = point

# Reopen on disk. Icon positions alone can survive a rejected Finder view.
with DSStore.open(path, "r") as store:
    folder = store["."]
    view = folder["icvp"]
    if folder["icvl"] != (b"type", b"icnv") or view.get("arrangeBy") != "none":
        raise ValueError("Installer must use manually positioned icons")
    if view.get("backgroundType") != 2 or not all(
        isinstance(view.get("backgroundColor" + key), float) for key in ("Red", "Green", "Blue")
    ):
        raise ValueError("Incomplete Finder picture background settings")
    if folder["bwsp"]["WindowBounds"] != "{{140, 120}, {790, 590}}":
        raise ValueError("Incorrect window size for the installation artwork")
    saved = Alias.from_bytes(view["backgroundImageAlias"])
    if (saved.volume.name != "AirEdit" or saved.volume.posix_path != "/Volumes/AirEdit"
            or saved.target.posix_path != "/.background.tiff"
            or saved.target.cnid != artwork.stat().st_ino or not artwork.stat().st_size):
        raise ValueError("Background alias does not reference the packaged artwork")
    for name, point in positions.items():
        if store[name]["Iloc"] != point:
            raise ValueError(f"Could not place {name}")
