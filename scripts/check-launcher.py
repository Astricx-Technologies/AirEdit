#!/usr/bin/env python3
"""Test desktop file arguments without installing or changing any file associations."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

# The main window is titled “<document> - AirEdit”, including for restored tabs.
EDITOR_TITLE = r" - AirEdit$"

project = Path(__file__).resolve().parents[1]


def verify(root, inputs, process=None):
    session = root / "state" / "session.json"
    found = []
    deadline = time.monotonic() + 18
    while time.monotonic() < deadline:
        if process is not None and process.poll() is not None:
            raise RuntimeError(f"Editor exited during launch ({process.returncode})")
        if session.exists():
            rows = json.loads(session.read_text(encoding="utf-8"))["tabs"]
            found = [Path(row["path"]).resolve() if row.get("path") else None for row in rows]
            # Windows canonical paths may use the extended-length prefix.
            # Match the actual files and still reject missing or duplicate tabs.
            if len(found) == len(inputs) and all(
                any(path is not None and path.samefile(expected) for path in found)
                for expected in inputs
            ):
                assert all(file.read_bytes() == data for file, data in inputs.items())
                return
        time.sleep(.1)
    raise RuntimeError(f"Expected {list(inputs)}, got {found}")


def windows(binary, root, files, env):
    # Use the actual NSIS command template and the Windows command-line parser.
    # Never register a test app or change the user's selected program.
    installer = (project / "packaging/windows/AirEdit.nsi").read_text(encoding="utf-8")
    template, = re.findall(r"""\\shell\\open\\command" "" '([^']+)'""", installer)
    inputs = {files[0]: files[0].read_bytes()}
    command = template.replace(r"$INSTDIR\AirEdit.exe", str(binary)).replace("%1", str(files[0]))
    editor = subprocess.Popen(command, executable=str(binary), cwd=root, env=env)
    try:
        verify(root, inputs, editor)
        print("PASS Windows Open With command line and Unicode filename")
    finally:
        if editor.poll() is None:
            editor.terminate()
        editor.wait(timeout=5)


def linux(binary, root, files, env):
    # GIO expands %F and invokes the real binary through PATH.
    (root / "airedit").symlink_to(binary)
    env.update(PATH=str(root) + os.pathsep + os.environ["PATH"], HOME=str(root),
               XDG_DATA_HOME=str(root / "share"), XDG_CONFIG_HOME=str(root / "config"),
               XDG_RUNTIME_DIR=str(root), LANG="C.UTF-8")
    launcher = project / "packaging/linux/airedit.desktop"
    inputs = {p: p.read_bytes() for p in files}
    subprocess.run(["gio", "launch", launcher, *files], cwd=root, env=env, check=True, timeout=10)
    verify(root, inputs)
    print("PASS GIO opened every selected file exactly once from the AirEdit desktop entry")

    def quit_window():
        win = subprocess.check_output(
            ["xdotool", "search", "--sync", "--onlyvisible", "--name", EDITOR_TITLE],
            text=True, env=env, timeout=6).splitlines()[0]
        subprocess.run(["xdotool", "windowfocus", "--sync", win, "key", "ctrl+q"],
                       env=env, timeout=5, check=True)
        deadline = time.monotonic() + 6
        while time.monotonic() < deadline:
            check = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", EDITOR_TITLE],
                                   env=env, stdout=subprocess.DEVNULL, timeout=3)
            if check.returncode == 1:
                return
            time.sleep(.1)
        raise RuntimeError("Ctrl+Q did not close the disposable AirEdit window")

    quit_window()
    # Reopen one of the saved files. A fresh checkpoint proves the live
    # session restored the other two without duplicating the requested one.
    another = root / "fourth.txt"
    inputs[another] = b"new tab\n"
    another.write_bytes(inputs[another])
    subprocess.run(["gio", "launch", launcher, files[0], another], cwd=root, env=env,
                   check=True, timeout=10)
    verify(root, inputs)
    quit_window()
    print("PASS Ctrl+Q, desktop relaunch with restored tabs and a duplicate path")


def main():
    if sys.platform not in ("win32", "linux"):
        raise SystemExit("Run on Windows or Linux")
    binary = (project / "target/debug" / ("airedit.exe" if sys.platform == "win32" else "airedit"))
    if len(sys.argv) > 1:
        binary = Path(sys.argv[1]).resolve(strict=True)
    if sys.platform == "linux":
        subprocess.run(["xvfb-run", "-a", sys.executable, "-c",
                        "import runpy,sys; from pathlib import Path; "
                        "runpy.run_path(sys.argv[1])['exercise'](Path(sys.argv[2]))",
                        __file__, binary],
                       env={"PATH": os.environ["PATH"], "LANG": "C.UTF-8"},
                       timeout=60, check=True)
        return
    exercise(binary)


def exercise(binary):
    with tempfile.TemporaryDirectory(prefix="airedit-launch-") as temp:
        root = Path(temp).resolve()
        env = dict(os.environ, AIREDIT_STATE_DIR=str(root / "state"))
        files = [root / name for name in ("東京 & (plan) 100% #1.txt", "--version", "बजट.txt")]
        for i, file in enumerate(files):
            file.write_bytes(f"Price {i} · खर्च\n".encode())
        if sys.platform == "win32":
            windows(binary, root, files, env)
        else:
            linux(binary, root, files, env)


if __name__ == "__main__":
    main()
