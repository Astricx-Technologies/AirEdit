#!/usr/bin/env python3
"""Exercise AirEdit's real CLI, recovery and independent window paths with disposable files."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

default = "target/debug/airedit.exe" if sys.platform == "win32" else "target/debug/airedit"
binary = Path(sys.argv[1] if len(sys.argv) > 1 else default).resolve()


@contextmanager
def launch(*flags, data):
    # This intentionally terminates just the child we created after a checkpoint.
    # Never use a real profile or send input to other running windows.
    with (root / "launch.txt").open("wb") as log:
        child = subprocess.Popen(
            [binary, "--profile-startup", *flags], cwd=root, env=environment,
            stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=log)
        try:
            child.stdin.write(data)
            child.stdin.close()
            yield child
        finally:
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=5)
            assert b"panicked at" not in (root / "launch.txt").read_bytes()


def until(child, predicate):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline and child.poll() is None:
        if predicate():
            return
        time.sleep(.05)
    raise RuntimeError("AirEdit did not reach expected state\n" +
                       (root / "launch.txt").read_text(errors="replace"))


def tabs():
    if not state.exists():
        return []
    return json.loads(state.read_text(encoding="utf-8"))["tabs"]


with tempfile.TemporaryDirectory(prefix="airedit-shell-test-") as folder:
    root = Path(folder).resolve()
    state = root / "state" / "session.json"
    environment = dict(os.environ, AIREDIT_STATE_DIR=str(state.parent))
    original = "नमस्ते 👩🏽‍💻\nこんにちは\n"
    literal = root / "-prices and totals.txt"
    literal.write_bytes(b"prices\n")
    with launch("--stdin", "--", literal.name, data=original.replace("\n", "\r\n").encode()) as editor:
        until(editor, lambda: any(row.get("text") == original for row in tabs()) and
              any(row.get("name") == literal.name for row in tabs()))
    print("PASS UTF-8 pipe, normalized CRLF, literal path with spaces and recovery checkpoint")

    # Resume after a forced stop, then add another stdin tab. Both should be recoverable.
    with launch("-", data=b"second input") as editor:
        until(editor, lambda: {original, "second input"} <= {row.get("text") for row in tabs()})
    print("PASS forced-stop recovery and second piped draft")

    # Windows Open With and Linux desktop shortcuts pass an argument
    # separator, followed by literal filenames. Preserve restored drafts
    # even when the shell sends two spellings of the same path.
    unusual = root / "東京 & (plan) 100%.txt"
    unusual.write_bytes("खर्च\n".encode())
    flag = root / "--version"
    flag.write_bytes(b"ordinary file\n")
    with launch("--", unusual, unusual.name, flag.name, data=b"") as editor:
        until(editor, lambda: {unusual.name, flag.name} <= {row.get("name") for row in tabs()})
        rows = tabs()
        assert sum(row.get("name") == unusual.name for row in rows) == 1
        assert {original, "second input"} <= {row.get("text") for row in rows}
        assert unusual.read_bytes() == "खर्च\n".encode() and flag.read_bytes() == b"ordinary file\n"
    print("PASS desktop file arguments, Unicode, duplicate paths and a flag-like filename")
    saved = state.read_bytes()

    for option in ("--new-window", "--wait"):
        with launch(option, "-", data=b"independent scratch text") as editor:
            until(editor, lambda: b"airedit first frame:" in (root / "launch.txt").read_bytes())
            time.sleep(1.5)
            assert editor.poll() is None, f"{option} closed before the user dismissed the tab"
            assert state.read_bytes() == saved, f"{option} changed the primary session"
    assert literal.read_bytes() == b"prices\n"
    print("PASS independent and wait windows stay open and leave primary recovery intact")

    for invalid in (b"binary\x00data", b"\xff"):
        run = subprocess.run([binary, "--stdin"], cwd=root, env=environment,
                             input=invalid, capture_output=True, timeout=10)
        assert run.returncode == 2 and state.read_bytes() == saved
    print("PASS invalid input exits without changing recovery")

    session = json.loads(saved)
    draft = next(row for row in session["tabs"] if row.get("text") == original)
    large = ('नमस्ते, "world" 🌏\t' + 'x' * 51 + '\n') * 50_000
    session.update(active=0, tabs=[dict(draft, text=large, pinned=True)])
    state.write_text(json.dumps(session, ensure_ascii=False), encoding="utf-8")
    # Poll metadata until the atomic checkpoint replaces this fixture. A
    # Windows read handle on the old file can block the rename we are testing.
    before = state.stat()
    with launch("-", data=b"new input") as editor:
        until(editor, lambda: not os.path.samestat(before, state.stat()))
        restored = tabs()
        assert any(row.get("text") == "new input" for row in restored)
        assert len(restored) == 2 and restored[0]["pinned"] and restored[0]["text"] == large
    print("PASS large UTF-8 draft restores exactly alongside new input")

    # A fresh launch must never checkpoint over a damaged recovery file.
    damaged = saved[:len(saved) // 2]
    state.write_bytes(damaged)
    with launch("-", data=b"temporary document") as editor:
        until(editor, lambda: b"airedit first frame:" in (root / "launch.txt").read_bytes())
        time.sleep(1.5)
        assert editor.poll() is None and state.read_bytes() == damaged
    print("PASS damaged recovery file stays untouched after a new edit")

    # Model a restored empty document whose pin and language the user set.
    draft.update(text=None, name="Untitled", pinned=True, language="SQL")
    session.update(active=0, tabs=[draft])
    state.write_text(json.dumps(session), encoding="utf-8")
    with launch("--stdin", data=b"third input") as editor:
        until(editor, lambda: any(row.get("text") == "third input" for row in tabs()))
        assert len(tabs()) == 2 and tabs()[0]["pinned"] and tabs()[0]["language"] == "SQL", (
            "Piped input displaced a restored pinned tab")
    print("PASS piped input preserves a configured empty tab")

    draft.update(pinned=False, language=None)
    draft["format"].update(line_ending="CrLf", encoding="Utf8Bom")
    state.write_text(json.dumps(session), encoding="utf-8")
    with launch("--", literal.name, data=b"") as editor:
        until(editor, lambda: any(row.get("name") == literal.name for row in tabs()))
        assert len(tabs()) == 2 and tabs()[0]["format"] == draft["format"]
    print("PASS opening a file preserves an empty tab with custom encoding and line endings")

    session["tabs"] = [dict(draft, name=f"Tab {i}") for i in range(128)]
    full = json.dumps(session).encode()
    state.write_bytes(full)
    run = subprocess.run([binary, "--stdin"], cwd=root, env=environment,
                         input=b"cannot fit", capture_output=True, timeout=8)
    assert state.read_bytes() == full, "Full session was modified"
    assert b"--new-window" in run.stderr, "Missing recovery guidance"
    assert run.returncode == 2, f"Unexpected exit after refusing piped input: {run.returncode:#x}"
    print("PASS full session refuses piped input without losing restored tabs")
    state.write_bytes(saved)

    if "--native-wait" in sys.argv[2:]:
        other = root / "second.txt"
        other.write_bytes(b"costs\n")
        for theme in ("white", "slate"):
            run = subprocess.run(
                [binary, "--visual-qa", "native-wait", theme, str(root), str(root / "unused"),
                 "--wait", "--", literal.name, other.name],
                cwd=root, env=environment, input=b"", capture_output=True, timeout=17)
            assert run.returncode == 0 and b"panicked at" not in run.stderr, run.stderr
            assert b"closing 1 of 2" in run.stderr and b"closing 2 of 2" in run.stderr, run.stderr
            assert state.read_bytes() == saved
            assert literal.read_bytes() == b"prices\n" and other.read_bytes() == b"costs\n"
            print(f"PASS --wait resumed the caller only after two AppKit closes in {theme}")
