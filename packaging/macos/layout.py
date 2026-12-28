"""Set Finder icon positions on the mounted AirEdit image without opening Finder."""
import plistlib
import sys
from pathlib import Path

from ds_store import DSStore
from mac_alias import Alias

root = Path(sys.argv[1]).resolve()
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

# Generate the alias here so the destination volume and file IDs survive conversion.
background = Alias.for_file(str(root / ".background.tiff")).to_bytes()
path = str(root / ".DS_Store")
with DSStore.open(path, "w+") as store:
    folder = store["."]
    folder["vSrn"] = ("long", 1)
    folder["icvl"] = (b"type", b"icnv")
    folder["bwsp"] = {
        "ShowToolbar": False, "ShowStatusBar": False, "ShowTabView": False,
        "ShowSidebar": False, "ShowPathbar": False, "ContainerShowSidebar": False,
        "PreviewPaneVisibility": False, "WindowBounds": "{{140, 120}, {790, 502}}",
    }
    folder["icvp"] = {
        "viewOptionsVersion": 1, "backgroundType": 2, "backgroundImageAlias": background,
        "gridOffsetX": 0.0, "gridOffsetY": 0.0, "gridSpacing": 100.0,
        "arrangeBy": "none", "showIconPreview": False, "showItemInfo": False,
        "labelOnBottom": True, "iconSize": 100.0, "textSize": 13.0,
        "scrollPositionX": 0.0, "scrollPositionY": 0.0,
    }
    for name, point in positions.items():
        store[name]["Iloc"] = point

with DSStore.open(path, "r") as store:
    for name, point in positions.items():
        if store[name]["Iloc"] != point:
            raise ValueError(f"Could not place {name}")
