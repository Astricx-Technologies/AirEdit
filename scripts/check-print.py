#!/usr/bin/env python3
"""macOS, debug only. Build the isolated print harness with AirEdit's locked dependencies."""
from pathlib import Path
import json
import subprocess
import sys
import tempfile

if sys.platform != "darwin":
    raise SystemExit("The native PDF check requires macOS and PDFKit.")


def run(*args):
    subprocess.run(args, check=True)


# Ask Cargo for the exact headers and rlibs. No hardcoded target layout.
build = subprocess.check_output([
    "cargo", "build", "--locked", "--offline", "--features", "desktop-qa",
    "--message-format=json",
], text=True)
include = None
arguments = []
paths = set()
for event in map(json.loads, build.splitlines()):
    if "fltk-sys" in event.get("package_id", "") and "out_dir" in event:
        include = Path(event["out_dir"]) / "include"
    for file in event.get("filenames", []):
        if file.endswith((".rlib", ".dylib")):
            paths.add(Path(file).parent)
        if file.endswith(".rlib") and event["target"]["name"] in {"fltk", "unicode_segmentation", "tempfile"}:
            arguments += ["--extern", event["target"]["name"] + "=" + file]
if include is None or not (include / "FL/Fl_PDF_File_Surface.H").is_file():
    raise SystemExit("The local fltk-sys build did not provide the FLTK PDF headers.")
for folder in sorted(paths):
    arguments += ["-L", "dependency=" + str(folder)]

with tempfile.TemporaryDirectory(prefix="airedit-print-") as scratch:
    obj = Path(scratch) / "pdf.o"
    test = Path(scratch) / "check"
    pdf = Path(scratch) / "printed.pdf"
    native = Path(scratch) / "core_text.o"
    direct = Path(scratch) / "export.pdf"
    run("c++", "-std=c++17", "-I", include, "-c", "src/print/surface.cpp", "-o", obj)
    run("c++", "-std=c++17", "-c", "src/print/core_text.cpp", "-o", native)
    run("rustc", "--edition=2024", "--cfg", "fltk_pdf", "scripts/print-check.rs", *arguments,
        "-C", "link-arg=" + str(obj), "-C", "link-arg=" + str(native), "-l", "c++", "-o", test)
    run(test, pdf, direct)
    output = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("dist/airedit-preview/current")
    output.mkdir(parents=True, exist_ok=True)
    for item, name in [(pdf, "print.pdf"), (direct, "export.pdf")]:
        print(name, flush=True)
        run("swift", "-module-cache-path", Path(scratch) / "swift", "scripts/check-print.swift", item)
        (output / name).write_bytes(item.read_bytes())
