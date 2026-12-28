#!/usr/bin/env python3
"""Measure debug startup through the first edit without taking Mac focus.

Uses AppKit bitmap rendering, not display presentation. Requires desktop-qa.
Only disposable profiles. The parent measures launch through rendering when
fixture preparation happens before launch. Other tests reset the timer after setup.
"""
import argparse
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile
import threading
import time

from PIL import Image, ImageChops


def launch(args, env, timeout, view=None):
    # CLOCK_UPTIME_RAW is shared by both processes. Keep observer timings
    # separately so a slow reader cannot be mistaken for slow editor startup.
    events = {}
    lines = []

    def collect(stderr):
        for line in stderr:
            elapsed_ms = (uptime() - origin) / 1_000_000
            lines.append(line)
            if line.startswith("airedit "):
                events[line[8:].split(":", 1)[0]] = round(elapsed_ms, 2)

    def uptime():
        return time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)

    origin = uptime()
    with subprocess.Popen(args, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                          stdin=subprocess.PIPE if view else subprocess.DEVNULL, text=True) as proc:
        if view:
            # New Window sends the caller's current settings over a short pipe.
            with proc.stdin:
                proc.stdin.write(json.dumps(view))
        observer = threading.Thread(target=collect, args=(proc.stderr,))
        observer.start()
        timed_out = False
        try:
            proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
            observer.join()
    log = "".join(lines)
    if timed_out:
        raise SystemExit("Startup timed out\n" + log[-2000:])
    if proc.returncode == 0:
        entry = re.search(r"^AirEdit main entry uptime: (\d+) ns$", log, re.M)
        if not entry or not origin <= int(entry[1]) <= uptime():
            raise SystemExit(f"Missing or invalid process entry timestamp. Rebuild with desktop-qa.\n{log}")
        events["main entry"] = (int(entry[1]) - origin) / 1_000_000
    return proc.returncode, log, events


def verify_edit(root, frame, capture, fixture):
    # The fixture starts at column 1 in the first or second row. Inspect
    # actual glyph pixels, excluding the gutter, tab marker and status bar.
    with Image.open(root / "state" / "initial.png") as initial, Image.open(frame) as edited:
        if min(initial.size) < 300 or initial.size != edited.size:
            raise SystemExit("Missing or mismatched startup bitmaps")
        scale = initial.width / 1180
        top = 37 if fixture in {"blank", "secondary", "inherited"} else 58
        area = tuple(round(c * scale) for c in (80, top, 137, top + 20))
        old = initial.crop(area).convert("L")
        new = edited.crop(area).convert("L")
        diff = ImageChops.difference(old, new)
        changed = sum(diff.histogram()[48:])
        if changed < 48 * scale**2 or sum(new.histogram()[:150]) < 25 * scale**2:
            raise SystemExit(f"First edit is not visible in the {fixture} editor")
        if capture:
            initial.save(capture.with_name("initial.png"))
            edited.save(capture)


def make_draft(path, mib, settings=None):
    # Match the compact checkpoint writer without building a giant string.
    row = 'Review 東京 · हिन्दी\tpriority="high" \\path 📝\n'
    count = (mib << 20) // len(row.encode())
    escaped = json.dumps(row, ensure_ascii=False)[1:-1].encode()
    chunk = escaped * 8192
    with path.open("xb") as out:
        out.write(b'{"tabs":[{"name":"Big draft.txt","text":"Plan\\n')
        for _ in range(count // 8192):
            out.write(chunk)
        out.write(escaped * (count % 8192))
        out.write(b'","cursor":5,"bookmarks":[2,5],"format":{"encoding":"Utf8",'
                  b'"line_ending":"Lf","mixed":false}}],"active":0,"editor_size":16')
        for key, value in (settings or {}).items():
            out.write(f',{json.dumps(key)}:{json.dumps(value)}'.encode())
        out.write(b'}')


def make_logs(root, crowded=False):
    # Each file fits below the ordinary 4 MiB read threshold. Together
    # these exceed the 16 MiB copy budget, like a session of daily logs.
    tabs = []
    count, rows, active = (127, 2048, 127) if crowded else (12, 8192 * 3, 3)
    for i in range(count):
        path = root / f"events-{i:02}.log"
        line = f"event {i:02}  status=ok  दिल्ली 東京  ".encode().ljust(126, b".") + b"\r\n"
        with path.open("xb") as f:
            f.write(line * rows)
        tabs.append(dict(name=path.name, path=str(path), cursor=127, bookmarks=[2, 4],
                         format=dict(encoding="Utf8", line_ending="CrLf", mixed=False),
                         pinned=i == 0, read_only=i == 1))
    tabs.insert(active, dict(name="Notes.txt", text="Plan\nReview 東京 and दिल्ली\n", cursor=5,
                        format=dict(encoding="Utf8", line_ending="Lf", mixed=False)))
    (root / "fixture.json").write_text(json.dumps(dict(tabs=tabs, active=active, editor_size=16)))


def make_pages(root):
    # Exercise the normal startup path including process launch. The large
    # files are sparse. Only the saved pages and their boundaries are read.
    page = 192 * 1024
    tabs = []
    for i in range(12):
        path = root / f"sensor-{i:02}.log"
        index = 173 + i
        row = f"node-{i:02} 東京\r\n".encode()
        with path.open("xb") as f:
            f.write(row)
            f.seek(index * page - 2)
            f.write(b"\r\n")
            f.write(row * (page // len(row)))
            f.write(row)
        tabs.append(dict(name=path.name, path=str(path), cursor=15, large_page=index,
                         format=dict(encoding="Utf8", line_ending="CrLf", mixed=False),
                         pinned=i == 0, read_only=i == 1))
    tabs.insert(3, dict(name="Notes.txt", text="Plan\nReview 東京 and दिल्ली\n", cursor=5,
                        format=dict(encoding="Utf8", line_ending="Lf", mixed=False)))
    (root / "fixture.json").write_text(json.dumps(dict(tabs=tabs, active=3, editor_size=16)))


def make_log(path):
    # Same 80-byte rows as the foreground test. Write a real file once per
    # batch, outside the measured interval. No eviction of the user's caches.
    row = b"2026-01-01 10:00:00 INFO Request completed".ljust(79) + b"\n"
    chunk = row * 12_500
    with path.open("xb") as out:
        for _ in range(1000):
            out.write(chunk)
    if path.stat().st_size != 1_000_000_000:
        raise SystemExit("Wrong log size")


def verify_log(frame, capture):
    with Image.open(frame) as image:
        scale = image.width / 1180
        # The active line alone used to be visible while the tab was
        # expanding. Require text in the label and ink at its close target.
        for name, area, required in (("label", (38, 6, 95, 30), 55),
                                     ("close", (105, 6, 133, 30), 6)):
            box = tuple(round(c * scale) for c in area)
            if sum(image.crop(box).convert("L").histogram()[:165]) < required * scale**2:
                raise SystemExit(f"The first log frame lacks the tab {name}")
        # Check for runs of actual log text well below the tab strip and
        # outside the gutter. A painted loading message must not pass.
        rows = 0
        for top in range(150, 550, 40):
            area = tuple(round(c * scale) for c in (105, top, 310, top + 40))
            if sum(image.crop(area).convert("L").histogram()[:155]) >= 100 * scale**2:
                rows += 1
        if rows < 9:
            raise SystemExit("The rendered log page is missing text")
        if capture:
            image.save(capture)


def sample(binary, capture, fixture, source, *, cache=None, expected=None):
    with tempfile.TemporaryDirectory(prefix="airedit-start-") as temp:
        root = Path(temp).resolve()
        frame = root / "edit.png"
        paged = fixture == "log"
        secondary = fixture in {"secondary", "inherited"}
        view = None
        if secondary:
            settings = dict(editor_size=16, profile="Notepad", ligatures=False,
                            shortcuts=[["New Window", "⌘7"]])
            session = dict(editor_size=24, profile="Native", recent_files=["primary.txt"],
                           tabs=[dict(name="Recovery", text="Only in the primary window", cursor=0,
                                      format=dict(encoding="Utf8", line_ending="Lf", mixed=False))])
            originals = {"window.json": json.dumps(settings), "session.json": json.dumps(session)}
            for name, data in originals.items():
                (root / name).write_text(data)
            if fixture == "inherited":
                view = dict(editor_size=17, profile="Sublime", ligatures=True,
                            shortcuts=[["New Window", "⌘8"]])
        if fixture in {"midsize", "crowded"}:
            make_logs(root, fixture == "crowded")
        elif fixture == "pages":
            make_pages(root)
        elif paged:
            os.link(source, root / "fixture.log")
        elif fixture in {"large", "draft"}:
            os.link(source, root / "fixture.json")
            if cache is not None:
                (root / "fixture-window.json").write_text(cache)
        env = dict(os.environ, AIREDIT_STATE_DIR=str(root / "state"),
                   AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1")
        code, log, events = launch(
            [binary, "--visual-qa", f"startup-{fixture}", "white", root, frame, "--profile-startup"],
            env=env, timeout=30 if fixture == "large" else 15, view=view,
        )
        if secondary:
            state = root / "state"
            if ("PASS independent window, shortcut profile" not in log
                    or "PASS independent checkpoint, private tab and temporary status" not in log
                    or (state / "session.lock").exists()
                    or not (state / "window-1/session.json").is_file()
                    or any((state / k).read_text() != v for k, v in originals.items())):
                raise SystemExit(f"Independent window changed recovery or preferences\n{log}")
        if (code or "panicked at" in log or log.count("PASS inactive, invisible window") != (1 if paged else 2)
                or (fixture == "pages" and (
                    "PASS 12 saved log pages" not in log or "Prepared 12 disk tabs" not in log))
                or (fixture == "codecs" and (
                    "PASS mixed encodings, all 12 files round-trip byte for byte" not in log
                    or "Prepared 12 disk tabs" not in log))
                or (fixture == "crowded" and (
                    "PASS visible last draft and close target" not in log
                    or "PASS restored 127 CRLF files" not in log
                    or "Prepared 127 disk tabs" not in log
                    or log.count("PASS recovered file retained its allocation") != 127))
                or (fixture == "midsize" and (
                    "(36 MiB on disk)" not in log or "Prepared 12 disk tabs" not in log
                    or log.count("PASS recovered file retained its allocation") != 12))
                or (fixture in {"restored", "collection", "midsize"} and "PASS restored 12 CRLF files" not in log)
                or (fixture in {"draft", "large"} and (
                    "first edit, Undo and Redo" not in log
                    or "PASS recovered draft retained its allocation" not in log))
                or (fixture == "collection" and (
                    "(96 MiB on disk)" not in log or "Prepared 12 disk tabs" not in log))
                or (fixture == "draft" and "PASS 24 MiB draft" not in log)
                or (fixture == "large" and "PASS 64 MiB draft" not in log)
                or ("PASS first page of 1 GB log" if paged else "PASS startup and initial input") not in log):
            raise SystemExit(f"Startup check failed\n{log}")
        if expected and f"PASS draft face {expected}\n" not in log:
            raise SystemExit(f"Wrong restored font, expected {expected}\n{log}")
        times = {k: float(v) for k, v in re.findall(r"^airedit (.+?): ([0-9.]+) ms$", log, re.M)}
        phases = ["session scheduled", "preview application", "toolkit init", "display opened",
                  "toolkit", "controls", "state", "menu", "window shown",
                  "editor ready", "initial update"]
        phases.extend(["paged flush", "page bitmap"] if paged else
                      ["editable buffer", "client bitmap", "first edit", "edited bitmap"])
        if fixture in {"draft", "large"} and "draft blocks decoded" not in times:
            raise SystemExit(f"Draft recovery unexpectedly bypassed block decoding\n{log}")
        if "first frame" not in times or any(key not in times for key in phases):
            raise SystemExit(f"Missing startup phase\n{log}")
        values = [times[k] for k in phases]
        if values != sorted(values):
            raise SystemExit(f"Missing or out-of-order startup phases\n{log}")
        observed = ()
        if paged:
            if not (times.get("initial file handled", float("inf")) <= times["first frame"] <= times["page bitmap"]):
                raise SystemExit(f"First draw preceded CLI document attachment\n{log}")
            verify_log(frame, capture)
            observed = ("initial file handled", "first frame", "paged flush", "page bitmap")
        else:
            verify_edit(root, frame, capture, fixture)
            if secondary or fixture in {"blank", "draft", "large", "pages", "midsize", "crowded"}:
                if not times["editable buffer"] <= times["first frame"] <= times["client bitmap"]:
                    raise SystemExit(f"First draw outside the editable capture interval\n{log}")
                # Pair milestones within each launch before taking the median.
                times["editable to first frame"] = round(times["first frame"] - times["editable buffer"], 2)
                observed = ("editable buffer", "first frame", "client bitmap", "edited bitmap")
        times["launch to main"] = round(events["main entry"], 2)
        # Only these fixtures retain the timer from main. Other cases reset
        # it after generating the workspace and cannot use this calculation.
        for phase in observed:
            elapsed = round(events["main entry"] + times[phase], 2)
            if elapsed > events[phase] + 0.1:
                raise SystemExit(f"Inconsistent clock or timing origin for {phase}\n{log}")
            times[f"launch to {phase}"] = elapsed
            times[f"observed {phase}"] = events[phase]
        memory = {}
        for key, label in (("peak_rss_bytes_through_ready", "Peak RSS"),
                           ("resident_bytes_at_ready", "Resident"),
                           ("physical_footprint_bytes_at_ready", "Physical footprint")):
            reading = re.search(rf"^{label} at ready (\d+) bytes$", log, re.M)
            if not reading or int(reading[1]) <= 0:
                raise SystemExit(f"Missing {label} at editor readiness")
            memory[key] = int(reading[1])
        if not paged:
            for key, label in (("resident_bytes_after_edit", "Resident"),
                               ("physical_footprint_bytes_after_edit", "Physical footprint")):
                reading = re.search(rf"^{label} at edited (\d+) bytes$", log, re.M)
                if not reading or int(reading[1]) <= 0:
                    raise SystemExit(f"Missing {label} after the first edit")
                memory[key] = int(reading[1])
        if fixture in {"midsize", "crowded"}:
            times["attach restored buffers"] = round(times["restored buffers"] - times["controls"], 2)
        if capture and (secondary or fixture in {"midsize", "crowded"}):
            capture.with_name("first-run.log").write_text(log)
        return times, memory


def check_restored_saves(binary, output, fixture):
    crowded = fixture == "crowded"
    logs = fixture != "codecs"
    selected = {0, 1, 2, 3, 4, 5, 6, 63, 64, 98, 125, 126} if crowded else set(range(12))
    codecs = ("utf-16-le", "utf-16-be", "latin-1", "shift_jis", "cp1252", "utf-8-sig")
    for theme in ("white", "slate"):
        with tempfile.TemporaryDirectory(prefix="airedit-encodings-") as folder:
            root = Path(folder).resolve()
            if logs:
                make_logs(root, crowded)
                original = {path: path.read_bytes() for path in root.glob("events-*.log")}
                if len(original) != (127 if crowded else 12):
                    raise SystemExit("Incomplete fixture")
            env = dict(os.environ, AIREDIT_STATE_DIR=str(root / "state"),
                       AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1", AIREDIT_QA_CODEC_SAVES="1")
            code, log, _ = launch(
                [binary, "--visual-qa", f"startup-{fixture}", theme, root, root / "edit.png", "--profile-startup"],
                env=env, timeout=30,
            )
            (output / f"{theme}.log").write_text(log)
            for index in (2, max(selected) if logs else 6):
                path = root / f"saved-{index}.png"
                if not path.is_file():
                    raise SystemExit(f"Missing capture {path.name} in {theme}\n{log[-550:]}")
                (output / f"saved-{index}-{theme}.png").write_bytes(path.read_bytes())
            if code or "PASS reopened 11 saved files" not in log or log.count("PASS inactive, invisible window") != 4:
                raise SystemExit(f"Save check failed in {theme}\n{log[-550:]}")
            if logs:
                for path, content in original.items():
                    i = int(path.stem.split("-")[1])
                    if i in selected and i != 1:
                        content = content[:128] + b"reviewed " + content[128:]
                    if path.read_bytes() != content:
                        raise SystemExit(f"Unexpected bytes in {path.name} after saving")
                print(f"PASS {theme} edited, undid, redid and saved 11 files, checked all {len(original)} files byte for byte")
                continue
            for i in range(12):
                data = (root / f"state/docs/events-{i:02}.log").read_bytes()
                codec = codecs[i % len(codecs)]
                body = data.decode(codec)
                if (body.startswith("\ufeff") != (i < 2) or data != body.encode(codec)
                        or body.count("\r\n") != 8192 or body.count("reviewed ") != int(i != 1)):
                    raise SystemExit(f"Unexpected saved bytes for file {i} with {codec}")
            print(f"PASS {theme} saved edits and reopened all 12 tabs with original encodings")


def check_paths(binary, output, finder=False):
    # Use only disposable profiles. File contents intentionally differ from
    # the recovery version to catch reloads that erase unsaved work.
    # Initial file reads and reused tabs, including aliases in the same batch.
    cases = {
        "file": (1, 0), "typing": (1, 0), "many": (3, 1), "burst": (25, 0),
        "async": (0, 0), "pair": (0, 0),
        "select": (1, 0), "close": (1, 0),
        "wait": (2, 0), "mixed": (1, 0), "folder": (0, 0), "medium": (1, 0),
        "reopen": (0, 1), "font": (0, 1), "ligatures": (0, 1),
        "alongside": (1, 0), "switch": (0, 1),
    }
    if finder:
        cases = {name: cases[name] for name in
                 ("file", "many", "folder", "mixed", "switch", "reopen", "alongside", "burst", "pair")}
        cases["combined"] = cases["mixed"]
    for case, (reads, reused) in cases.items():
        kind = "mixed" if case == "combined" else case
        with tempfile.TemporaryDirectory(prefix="airedit-path-") as temp:
            root = Path(temp).resolve()
            folder = root / "Workspace" if kind in {"folder", "mixed"} else root
            if folder != root:
                folder.mkdir()
            note = folder / "-first note.txt"
            original = b"Disk version\r\nNext line\r\n"
            if kind == "medium":
                original = (b"0123456789abcdef" * 8 + b"\r\n") * 240_000
            note.write_bytes(original)
            if kind in {"wait", "pair", "close", "select"}:
                (root / "last.txt").write_text("last.txt", encoding="utf-8")
            if kind in {"many", "burst"}:
                names = ["東京.txt"] if kind == "many" else [f"part-{n:02}.txt" for n in range(24)]
                for name in [*names, "last.txt"]:
                    (root/name).write_text(name, encoding="utf-8")
                if kind == "many":
                    (root/"alias.txt").symlink_to(note)
            frame = root / "capture.png"
            env = dict(os.environ, AIREDIT_STATE_DIR=str(root / "state"),
                       AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1")
            if finder:
                env["AIREDIT_QA_FINDER"] = "combined" if case == "combined" else "1"
            else:
                env.pop("AIREDIT_QA_FINDER", None)
            code, log, _ = launch(
                [binary, "--visual-qa", f"startup-{kind}", "white", root, frame, "--profile-startup"],
                env=env, timeout=18,
            )
            (output / f"{case}.log").write_text(log)
            if kind in {"alongside", "switch", "medium", "many", "burst"} and (root / "first.png").exists():
                with Image.open(root / "first.png") as image:
                    image.save(output / f"{kind}-first.png")
            if (code or "panicked at" in log or f"PASS startup-{kind}" not in log
                    or (finder and "PASS AppKit accepted" not in log)
                    or (finder and kind != "pair" and "AppKit before finishLaunching" not in log)
                    or (case == "combined" and "PASS AppKit accepted 1 paths" not in log)
                    or "PASS inactive, invisible window" not in log or note.read_bytes() != original
                    or (kind in {"reopen", "font", "ligatures"} and "PASS restored font" not in log)
                    or (kind in {"alongside", "switch"} and "PASS retained other draft" not in log)
                    or (kind == "burst" and not re.search(r"First yield batch tabs=[1-8]$", log, re.M))
                    or (kind in {"alongside", "switch", "medium", "many"} and
                        ("First yield requested=true" not in log or not (root / "first.png").is_file()))
                    or log.count("initial file handled") != reads
                    or log.count("existing tab handled") != reused):
                raise SystemExit(f"Unexpected {kind} startup result\n{log}")
            phases = {name: float(ms) for name, ms in
                      re.findall(r"^airedit (.+?): ([\d.]+) ms$", log, re.M)}
            # A burst deliberately yields with work outstanding. Other opens
            # can also be pending on slow disks. When the app explicitly
            # submits the first window, all initial reads must already be bound.
            if finder and kind == "pair" and not (
                    phases["first frame"] <= phases["AppKit after first draw"]):
                raise SystemExit(f"Delayed opens did not use the live delegate\n{log}")
            if "submitting window" in phases:
                submitted = phases["submitting window"]
                if kind in {"folder", "mixed"} and "PASS Files and editor aligned" not in log:
                    raise SystemExit(f"First frame missed the Files layout\n{log}")
                if (kind == "burst"
                        or not submitted <= phases["first frame"] <= phases["initial transaction"]
                        or any(phases.get(event, 0) > submitted
                               for event in ("initial file handled", "existing tab handled"))):
                    raise SystemExit(f"Premature first window for {kind}\n{log}")
            elif kind in {"async", "pair"}:
                raise SystemExit(f"Missing first window submission for {kind}\n{log}")
            with Image.open(frame) as image:
                image.save(output / f"{case}.png")
                if kind in {"alongside", "switch", "medium", "many"}:
                    with Image.open(root / "first.png") as first:
                        delta = ImageChops.difference(first.convert("RGB"), image.convert("RGB"))
                        # An inactive AppKit window can lose its blinking caret.
                        # No tab movement, lost highlight or text shift is expected.
                        bounds = delta.getbbox()
                        if bounds and (bounds[2] - bounds[0] > 4 or bounds[3] - bounds[1] > 48):
                            raise SystemExit(f"{kind} moved between first and settled images at {bounds}")
            print("PASS", "AppKit" if finder else "CLI", case)


def check_project(binary, output, warm):
    """Measure a real file-open with a large .editorconfig and check its status."""
    base = "root=true\n"
    final = "[*.txt]\nindent_style=space\nindent_size=3\n"
    patterns = ("*.format{}", "tree{}/**/*.{rs,ts}", "*.{rs,ts,go,java,swift,py}",
                "run{1..5000000}.ext{}")
    sections = "".join(
        f"[{patterns[i % len(patterns)].replace('{}', str(i))}]\nindent_size=4\n"
        for i in range(511)
    )
    cases = {"default": base, "simple": base + final, "project": base + sections + final}
    reference = {}
    samples = []
    for kind, config in cases.items():
        for index in range(1 + (warm if kind == "project" else 0)):
            with tempfile.TemporaryDirectory(prefix="airedit-project-") as temp:
                root = Path(temp).resolve()
                note = root / "-first note.txt"
                original = b"Disk version\r\nNext line\r\n"
                note.write_bytes(original)
                rules = root / ".editorconfig"
                rules.write_text(config, encoding="utf-8")
                frame = root / "capture.png"
                env = dict(os.environ, AIREDIT_STATE_DIR=str(root / "state"),
                           AIREDIT_QA_BACKGROUND="1", AIREDIT_CAPTURE_NATIVE="1")
                code, log, events = launch(
                    [binary, "--visual-qa", "startup-file", "white", root, frame, "--profile-startup"],
                    env=env, timeout=18,
                )
                if (code or "PASS startup-file" not in log or "PASS inactive, invisible window" not in log
                        or note.read_bytes() != original or rules.read_text(encoding="utf-8") != config):
                    raise SystemExit(f"Project startup failed\n{log}")
                phases = {k: float(v) for k, v in re.findall(r"^airedit ([^:]+): ([0-9.]+) ms$", log, re.M)}
                if not phases.get("initial file handled", float("inf")) <= phases["first frame"]:
                    raise SystemExit(f"Project file did not reach the first frame\n{log}")
                # Read the indentation control only. Compare with a one-rule
                # project and require a difference from an unconfigured launch.
                with Image.open(frame) as image:
                    scale = image.width / 1180
                    bounds = tuple(round(v * scale) for v in (990, 715, 1074, 738))
                    pixels = image.crop(bounds).tobytes()
                if index == 0:
                    (output / f"{kind}.png").write_bytes(frame.read_bytes())
                    (output / f"{kind}.log").write_text(log)
                    reference[kind] = pixels
                if kind == "project":
                    if pixels != reference["simple"] or pixels == reference["default"]:
                        raise SystemExit("Project indentation is missing or inconsistent")
                    samples.append({k: round(events["main entry"] + phases[k], 2)
                                    for k in ("initial file handled", "first frame")})
    medians = {k: statistics.median(s[k] for s in samples[1:]) for k in samples[0]}
    report = {"sections": 512, "first": samples[0], "warm": samples[1:], "median_ms": medians}
    (output / "project.json").write_text(json.dumps(report, indent=2) + "\n")
    print("PASS project indentation across 512 sections, launch median ms", medians)


def check_font_cache(binary, output):
    cases = [
        ("missing", {"ligatures": True}, None, "AirEdit Mono, ligatures true"),
        ("stale-on", {}, '{"ligatures":true}', "JetBrains Mono, ligatures false"),
        ("stale-off", {"ligatures": True}, '{}', "AirEdit Mono, ligatures true"),
        ("current", {"ligatures": True}, '{"ligatures":true}', "AirEdit Mono, ligatures true"),
        ("custom", {"editor_font": "Monaco"}, '{}', "Monaco, ligatures false"),
        ("damaged", {}, '{"ligatures":', "JetBrains Mono, ligatures false"),
        ("too-big", {}, " " * (512 * 1024 + 1), "JetBrains Mono, ligatures false"),
    ]
    for name, settings, cache, expected in cases:
        with tempfile.TemporaryDirectory(prefix="airedit-font-") as temp:
            source = Path(temp) / "fixture.json"
            make_draft(source, 64, settings)
            dest = output / name
            dest.mkdir(exist_ok=True)
            sample(binary, dest / "edit.png", "large", source, cache=cache, expected=expected)
            print(f"PASS {name} cache, {expected}, draft edit and Undo/Redo")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    sessions = parser.add_mutually_exclusive_group()
    sessions.add_argument("--secondary", action="store_true", help="Open an independent window with cached settings")
    sessions.add_argument("--inherited", action="store_true", help="Open an independent window with the parent window's settings")
    sessions.add_argument("--draft", action="store_true", help="Restore a large multilingual unsaved draft")
    sessions.add_argument("--pages", action="store_true", help="Restore 12 paged logs alongside an unsaved draft")
    sessions.add_argument("--crowded", action="store_true", help="Restore 127 logs and a draft in the final tab")
    sessions.add_argument("--midsize", action="store_true", help="Restore twelve 3 MiB Windows files with a recovered draft")
    sessions.add_argument("--collection", action="store_true", help="Reopen twelve 8 MiB Windows files and edit an unsaved draft")
    sessions.add_argument("--log-saves", choices=("midsize", "crowded"), help="Edit and save files in a restored session")
    sessions.add_argument("--codec-saves", action="store_true", help="Edit and save the mixed-encoding workspace in both themes")
    sessions.add_argument("--codecs", action="store_true", help="Restore 12 mixed-encoding files with an editable draft")
    sessions.add_argument("--restore", action="store_true", help="Open twelve 1 MiB Windows files and edit a recovered draft")
    sessions.add_argument("--large", action="store_true", help="Restore a 64 MiB draft beyond the read buffer limit")
    sessions.add_argument("--log", action="store_true", help="Open the first page of a fresh 1 GB log")
    sessions.add_argument("--font-cache", action="store_true", help="Check draft font recovery with stale or invalid preference caches")
    sessions.add_argument("--project", action="store_true", help="Check 512 EditorConfig sections on open")
    sessions.add_argument("--paths", action="store_true", help="Test file, folder and recovery handoff")
    sessions.add_argument("--finder", action="store_true", help="Exercise FLTK's AppKit open delegate during launch")
    parser.add_argument("--warm", type=int, default=5, choices=range(1, 21))
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires macOS and the desktop-qa debug executable")
    args.output.mkdir(parents=True, exist_ok=True)
    if args.codec_saves or args.log_saves:
        check_restored_saves(args.binary.resolve(), args.output, args.log_saves or "codecs")
        return
    if args.font_cache:
        check_font_cache(args.binary.resolve(), args.output)
        return
    if args.project:
        check_project(args.binary.resolve(), args.output, args.warm)
        return
    if args.paths or args.finder:
        check_paths(args.binary.resolve(), args.output, args.finder)
        return
    fixture = next((case for case in ("secondary", "inherited", "codecs", "pages", "midsize", "crowded", "collection", "large", "draft")
                    if getattr(args, case)), "restored" if args.restore else "blank")
    with tempfile.TemporaryDirectory(prefix="airedit-fixture-") as temp:
        source = Path(temp) / "fixture.log"
        if args.log:
            fixture = "log"
            make_log(source)
        elif fixture in {"draft", "large"}:
            source = Path(temp) / "fixture.json"
            make_draft(source, 64 if args.large else 24)
        image = args.output / ("page.png" if args.log else "edit.png")
        runs = [sample(args.binary.resolve(), None if i else image, fixture, source)
                for i in range(args.warm + 1)]
    samples, readings = zip(*runs)
    warm = {key: statistics.median(s[key] for s in samples[1:]) for key in samples[0]}
    report = dict(fixture=fixture, first=samples[0], warm=samples[1:], median=warm)
    for key in readings[0]:
        values = [sample[key] for sample in readings]
        report[key] = dict(first=values[0], warm=values[1:], median=statistics.median(values[1:]))
    (args.output / "startup.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Inactive AppKit window, ms from editor initialization, excluding fixture setup. First observed, then warm median.")
    if fixture in {"midsize", "crowded"}:
        total = 127 if fixture == "crowded" else 12
        print(f"All {total} disk tabs preloaded and adopted without a second copy on all {len(samples)} launches")
    if fixture in {"blank", "secondary", "inherited", "log", "draft", "large", "pages", "midsize", "crowded"}:
        print("Launch includes process startup. Observed includes delivery to the parent.")
    for key, value in warm.items():
        print(f"{key:24} {samples[0][key]:8.2f} {value:8.2f}")
    for key in readings[0]:
        print(f"{key} (MiB) {report[key]['first'] / 2**20:.1f} {report[key]['median'] / 2**20:.1f}")


if __name__ == "__main__":
    main()
