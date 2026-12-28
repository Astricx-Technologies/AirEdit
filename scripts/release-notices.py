"""Assemble the same notices for the Windows ZIP and the public downloads."""
from pathlib import Path

base = Path(__file__).resolve().parents[1]
output = base / "dist" / "LICENSES.txt"
output.parent.mkdir(exist_ok=True)
parts = [(base / "LICENSE").read_text(encoding="utf-8").strip()]
for name, title in [
    ("Hugeicons", "Hugeicons"),
    ("Material-Icon-Theme", "Material Icon Theme"),
    ("Devicon", "Devicon"),
    ("JetBrains-Mono-OFL", "JetBrains Mono and AirEdit Mono (modified operator shaping)"),
]:
    path = base / "assets" / "licenses" / f"{name}.txt"
    parts.append(title + "\n\n" + path.read_text(encoding="utf-8").strip())
output.write_bytes(("\n\n\n".join(parts) + "\n").encode("utf-8"))
