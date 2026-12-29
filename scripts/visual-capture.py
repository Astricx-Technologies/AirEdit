#!/usr/bin/env python3
"""Capture actual AirEdit client areas, one process per visual state."""
from pathlib import Path
import json
import os
import re
import subprocess
import sys
import tempfile
from PIL import Image

def require_ink(image, x, y, width):
    """Reject rows that have a painted background but no readable glyphs."""
    scale = image.width / 1180
    x0, x1 = round(x * scale), round((x + width) * scale)
    for row in range(round((y + 2) * scale), round((y + 18) * scale)):
        samples = [image.getpixel((col, row))[1] for col in range(x0, x1)]
        if max(samples) - min(samples) > 90:
            return
    raise ValueError(f"Missing record text near ({x}, {y})")


def check_zoom(log, state, ppm, output, name):
    if ("PASS reading matches full repaint" not in log or
            "PASS changing size with an offscreen caret kept the reading position" not in log):
        raise ValueError(f"Reading position was not verified in {name}")
    expected = 2 if state.endswith(("compare", "split")) else 1
    for stage in ("start", "larger", "spaced", "mono", "sans", "default", "reset"):
        rows = re.findall(
            rf"Price {stage} \d+ (\d+)\.\.(\d+) at (\d+), area (\d+)\.\.(\d+) size (\d+)", log)
        if len(rows) != expected or f"PASS {stage} matches full repaint" not in log:
            raise ValueError(f"Incomplete viewport check in {name} at {stage}")
        with Image.open(ppm.with_suffix(f".{stage}.png")) as frame:
            for row in rows:
                x, end, y, left, right, size = map(int, row)
                if x < left or end > right or end <= x + size:
                    raise ValueError(f"Price outside {name} after {stage}")
                require_ink(frame, x, y + 2, end - x)
            if state == "record-zoom-mixed":
                suffix = re.search(rf"After tab {stage} at (\d+) (\d+)", log)
                if not suffix:
                    raise ValueError(f"Missing tab measurement in {name} after {stage}")
                tx, ty = map(int, suffix.groups())
                require_ink(frame, tx, ty + 2, 14)
            frame.save(output / f"{name}.{stage}.png")


def check_wide_records(image, log, state, ppm, output, name):
    rows = re.findall(r"Row (\d+) at (\d+)\.\.(\d+) y=(\d+) price x=(\d+)", log)
    if len(rows) != (2 if state.endswith("compare") else 1):
        raise ValueError(f"Missing pane measurements for {name}")
    scale = image.width / 1180
    for side, left, right, y, price in rows:
        left, right, y, price = map(int, (left, right, y, price))
        for index in range(4 if "mixed" in state or "small" in state else 12):
            for x in (left + 24, price, right - 80):
                require_ink(image, x, y + 20 * (index - 2), 52)
        # Four 17-point wheel steps. Compare glyphs in the interior of
        # the row so a stale frame or a horizontal drift both fail.
        with Image.open(ppm.with_suffix(".across.png")) as across:
            shift = round(68 * scale)
            for row in range(round((y + 2) * scale), round((y + 18) * scale)):
                for x in range(round((left + 84) * scale), round((right - 12) * scale)):
                    if image.getpixel((x, row)) != across.getpixel((x - shift, row)):
                        raise ValueError(f"Incorrect horizontal move in {name} near {x}, {row}")
        with Image.open(ppm.with_suffix(f".selection-{side}.png")) as selected:
            # Six nine-point digits including the decimal point. The row
            # above the glyphs isolates the selection from antialiased text.
            for dx, inside in ((-2, False), (2, True), (51, True), (56, False)):
                point = round((price + dx) * scale), round((y + 1) * scale)
                before, after = image.getpixel(point), selected.getpixel(point)
                changed = max(abs(a - b) for a, b in zip(before, after)) > 40
                if inside != changed:
                    raise ValueError(f"Misaligned selection at {point} in {name}")
            selected.save(output / f"{name}.selection-{side}.png")

    # In the focused pane, the three AppKit insertions must have pushed
    # the original price right by three cells. Compare glyph masks since
    # Compare can update its background as soon as the dirty row changes.
    with Image.open(ppm.with_suffix(".typed.png")) as typed:
        for digit in range(3):
            require_ink(typed, price + 9 * digit, y, 9)

        def glyph_mask(frame, start):
            for col in range(round((start + 2) * scale), round((start + 52) * scale)):
                background = frame.getpixel((col, round((y + 1) * scale)))[1]
                for row in range(round((y + 2) * scale), round((y + 17) * scale)):
                    yield abs(frame.getpixel((col, row))[1] - background) > 75

        before = list(glyph_mask(image, price))
        shifted = glyph_mask(typed, price + 27)
        if sum(a != b for a, b in zip(before, shifted)) > len(before) * 0.05:
            raise ValueError(f"Price did not move by three columns in {name}")
        typed.save(output / f"{name}.typed.png")


def check_record_context(image):
    """Check the row before the page-crossing selection, away from controls."""
    # The first row starts below the fixed tabs and Find strip at 1180 x 740.
    # A selected ID by itself can pass the client-coordinate visibility test.
    scale = image.width / 1180
    y0, y1 = round(78 * scale), round(93 * scale)
    for left in (110, 470, 820):
        x0, x1 = round(left * scale), round((left + 140) * scale)
        # A horizontal background/selection stripe cannot pass on its own.
        for y in range(y0, y1):
            samples = [image.getpixel((x, y))[1] for x in range(x0, x1)]
            if max(samples) - min(samples) > 90:
                break
        else:
            raise ValueError(f"Missing text before the selected ID near x={left}")


binary = Path(sys.argv[1]).resolve()
fixtures = Path(sys.argv[2]).resolve()
output = Path(sys.argv[3]).resolve()
output.mkdir(parents=True, exist_ok=True)
states = sys.argv[4:] or [
    "editor", "folding", "compare", "history", "changes", "palette",
    "workspace", "find-files", "replace-files", "split", "json", "settings", "dropdown", "scrollbars", "prompt",
    "warning", "fonts", "language-scroll", "quick", "compare-transfer", "tab-menu", "compare-large", "compare-saved",
]
theme_filter = os.environ.get("AIREDIT_CAPTURE_THEME")
themes = ("white", "slate")
if theme_filter:
    if theme_filter not in themes:
        raise SystemExit("AIREDIT_CAPTURE_THEME must be white or slate.")
    themes = (theme_filter,)

with tempfile.TemporaryDirectory(prefix="airedit-capture-") as temp:
    # Never reuse a real profile, including when run without a shell wrapper.
    env = dict(os.environ, AIREDIT_STATE_DIR=str(Path(temp) / "state"))
    failed = []
    for theme in themes:
        for state in states:
            name = f"{state}-{theme}"
            ppm = Path(temp) / f"{name}.ppm"
            try:
                run = subprocess.run(
                    [str(binary), "--visual-qa", state, theme, str(fixtures), str(ppm)],
                    capture_output=True, text=True, env=env,
                    timeout=65 if state in {"merge-large", "find-volume", "checkpoint-timing", "full-edit", "edit-128", "compare-64", "compare-records", "compare-dense", "compare-dense-unified", "compare-128", "page-compare", "page-compare-max"} else 22,
                )
            except subprocess.TimeoutExpired as error:
                log = output / f"{name}.log"
                log.write_bytes(error.stderr or b"")
                raise SystemExit(f"Timed out after {error.timeout}s in {name}. See {log}") from error
            if state == "quit-session" and run.returncode == 0 and "panicked at" not in run.stderr:
                saved = ppm.with_suffix(".state") / "session.json"
                session = json.loads(saved.read_text(encoding="utf-8")) if saved.exists() else {}
                tabs = session.get("tabs", [])
                if ("Quit queued behind an earlier session" in run.stderr and tabs
                        and tabs[session["active"]].get("text") == "last revision 東京"
                        and session.get("recover_json") is True
                        and [t["text"] for t in tabs if t["name"] == "Recovered input.json"]
                            == ['{"editing":"東京"']
                        and any(t.get("text") == "x" * (8 << 20) for t in tabs if t["name"] == "large.txt")):
                    run.stderr += "PASS Quit yielded, kept later typing and saved the latest session before exit\n"
            if state in {"pdf-selection", "pdf-folded", "pdf-busy"} and run.returncode == 0 and "PASS export snapshot" in run.stderr:
                (output / f"{name}.pdf").write_bytes(ppm.with_suffix(".pdf").read_bytes())
            (output / f"{name}.log").write_text(run.stderr, encoding="utf-8")
            before = ppm.with_suffix(".before.ppm")
            if state == "json-position":
                for stage in ("before", "pending", "after", "large"):
                    snapshot = ppm.with_suffix(f".{stage}.ppm")
                    if snapshot.is_file():
                        with Image.open(snapshot) as image:
                            image.save(output / f"{name}-{stage}.png")
            if state in {"compare-across-block", "compare-across-part"} and before.is_file():
                with Image.open(before) as image:
                    image.save(output / f"{name}-before.png")
            # The FLTK callback bridge can catch Rust panics and still
            # return a normal process status and complete screenshot.
            required = {
                "clips-settings": "PASS clipboard preference, window-only state and Settings focus",
                "clips-picker": "PASS history opt-in, stale targets, private exclusion, clear, multiple carets and independent Undo",
                "plain-scroll": "PASS 31 scroll paints matched independent full redraws",
                "warning-duplicate": "PASS batch close retained the distinguishing project path and second edit",
                "warning-long": "PASS folder-qualified save, wrapped detail, reverse Tab and Cancel",
                "warning-private": "PASS private prompt exposed neither field text nor selection",
                "tab-new": "PASS only double-clicking blank tab space opened a focused draft",
                "paste-table": "PASS notes stayed quiet and the table hint preserved both pastes",
                "section-cycle": "PASS shortcut alignment during slide, at rest and after click",
                **{state: f"PASS modal keyboard, AppKit labels, safe dismissal and focus {state}"
                   for state in ("prompt-keys", "warning-detail", "warning-untitled")},
                **{name: "PASS New Review used current versions and retained the previous draft"
                   for name in ("merge-local", "merge-stale", "merge-compact-stale")},
                **{f"compare-focus-{kind}": f"PASS compare-focus-{kind} checked"
                   for kind in ("menu", "move", "undo", "ready", "pane", "arrow", "drag", "unified", "pattern")},
                "page-preview": "PASS rapid page turns kept one read",
                "page-find": "PASS grouped offset selected the requested CRLF record",
                "page-find-long": "PASS forward and backward across a long record",
                "page-find-small": "PASS grouped offset selected the requested CRLF record",
                "find-line-end": "PASS line-end Find navigation and dismissal",
                "find-compare": "PASS Compare Find side by side",
                "find-unified": "PASS Compare Find unified",
                "find-json": "PASS JSON Find switches panes",
                "compare-across-block": "PASS compare-across-block",
                "compare-across-part": "PASS compare-across-part",
                "matching-pan": "PASS first request revealed the hidden JSON price",
                "compare-across-delay": "PASS rejected a delayed",
                "compare-across-visible": "PASS allowed a visible",
                "compare-across-paired": "PASS compare-across-paired",
                "compare-wide-unified": "PASS wide prices and short headings",
                "compare-prices-unified": "PASS 10000 orders",
                **{f"matching-{kind}": "PASS one changed price, both directions and both undos"
                   for kind in ("json", "csv", "tsv", "long")},
                "compare-gap": "PASS scroll gap blocked",
                "compare-first": "PASS distant first change",
                "compare-precise-edge": "PASS first visible transfer and reversal",
                "compare-unified-scroll": "PASS Unified followed the visible rows",
                "compare-unified-switch": "PASS switched layouts at the same source rows",
                "compare-motion": "PASS asymmetric Compare scrolling, change tracking and reversal",
                "compare-key-edge": "PASS last visible price",
                "compare-removed": "PASS resolving a change",
                "compare-keys": "PASS keyboard partial",
                "compare-key-readonly": "PASS keyboard partial",
                "compare-prices": "PASS 10000 orders",
                "compare-parts": "PASS isolated price",
                "compare-compact": "PASS Compare remap, field focus, copy, undo and reset",
                "compare-wide": "PASS wide prices and short headings",
                "json-position": "PASS JSON preview held its position",
                "json-colors": "PASS JSON styles in both large panes and during a pending edit",
                "file-chooser": "PASS Compare from JSON Tools",
                "files-keys": "PASS folder click, arrow keys",
                "files-pan": "PASS keyboard menu and adjacent",
                "files-fold": "PASS expanding and collapsing",
                "files-type": "PASS typing in Files",
                "files-bench": "PASS 100000 files",
                "icon-cache": "PASS 64 custom palettes and return to original theme",
                "pair-charset": "PASS project encodings in Open, Compare, transfer and Save",
                "pair-blank": "PASS compare from an empty tab replaced only the starter",
                "pair-delay": "PASS delayed open kept focus",
                "pair-picker": "PASS Return opened the marked live tab",
                "pair-active": "PASS Compare with Active File",
                "pair-folder": "PASS folder menu opened",
                "file-pair": "PASS unopened same-name files",
                "file-side": "PASS Open to the Side",
                "pair-focus": "PASS Compare preserved focus",
                "pair-menu": "PASS left selection marked",
                "git-file-scope": "PASS Changes opened History on main",
                "git-page-keys": "PASS keyboard working tree, diff and message",
                "git-pages": "PASS paged changes, filtered a duplicate path",
                "search-delay": "PASS folder completion kept the selected draft match",
                "search-slow": "PASS two blocked reads, live navigation, supersession and deferred disk selection",
                "search-stream": "PASS explicit whole-file lookup, literal selection on page 172 and Find focus",
                "search-limits": "PASS two 128 MiB live tabs, line 1048576, source order, keyboard selection and focus",
                "git-pages-small": "PASS paged changes, filtered a duplicate path",
                "git-hunks": "PASS inline second hunk stage and unstage",
                "history-pages": "PASS paged back and forth across 177 commits",
                "merge-keys": "PASS merge-keys conflict navigation, per-section resolution, undo, apply to tab only, undo, redo and explicit save",
                "pixel-editor": "PASS one-line tab received a clean viewport",
                "pixel-wrap": "PASS one-line tab received a clean viewport",
                "pixel-compare": "PASS pixel-compare both pointer transfers changed only the intended price and Undo restored both inputs",
                "scratch-focus": "PASS warm capture and explicit navigation kept both notes intact",
                "scratch-escape": "PASS earlier save kept new capture active until Escape",
                "scratch-keys": "PASS active global key selected",
                "scratch-busy": "PASS rejected binding left picker open",
                "shortcut-edit": "PASS shortcut conflict, remap, reference and reset stayed in Settings",
            }
            if "panicked at" in run.stderr or required.get(state, "") not in run.stderr or (
                state == "quit-session" and "PASS Quit yielded" not in run.stderr
            ) or (
                state in {"find-dense", "find-volume"} and "PASS dense and scattered Replace All" not in run.stderr
            ) or (
                state == "search-stream" and not all(check in run.stderr for check in (
                    "PASS interrupted live read rejected", "PASS 40 MiB UTF-8 draft, live edit and privacy",
                    "PASS loaded page selection and page change rejection"))
            ) or (
                state == "search-locations" and "PASS Search Everywhere exact ranges" not in run.stderr
            ) or (
                state.startswith("record-zoom-") and
                "PASS changing font, size and spacing kept each selection in view" not in run.stderr
            ) or (
                state.startswith("record-") and not state.startswith("record-zoom-") and
                ("PASS long records, pointer, editing and Undo" not in run.stderr
                 or "PASS 24 horizontal moves" not in run.stderr
                 or "PASS 48 sustained moves" not in run.stderr
                 or "PASS 32 edge inserts" not in run.stderr
                 or "PASS right edge, scrollbar range, tab stops and shorter rows" not in run.stderr)
            ) or (
                state == "find-flow" and "PASS large Find cancellation, UTF-8, regex, stale replace, no-op and undo" not in run.stderr
            ) or (
                state == "json-workflow" and "PASS JSON input and output exports, snapshot isolation and clean state" not in run.stderr
            ) or (
                state == "reload-flow" and "PASS open Compare followed a reloaded source" not in run.stderr
            ) or (
                state == "indexed-tabs" and "PASS bulk edit invalidation" not in run.stderr
            ) or (
                state in {"compare-order", "compare-fields", "compare-shift", "compare-import", "compare-rewrite"} and
                f"PASS {state} both pointer transfers changed only the intended price and Undo restored both inputs" not in run.stderr
            ) or (
                state == "compare-copy" and "PASS Compare yielded" not in run.stderr
            ) or (
                state == "page-compare" and "PASS Compare source picker, two paged files" not in run.stderr
            ) or (
                state == "page-compare-max"
                and "PASS two paged 128 MiB inputs, last price, both transfers and both undos" not in run.stderr
            ) or (
                state in {"page-caret", "page-tab"}
                and ("PASS growing the imported buffer, multilingual paste, undo and redo" not in run.stderr
                     or "PASS byte-exact 33 MiB UTF-8 BOM and CRLF save" not in run.stderr)
            ) or (
                state == "trackpad" and "PASS fractional scroll, mixed axes, tab switch and linked Compare reversal" not in run.stderr
            ):
                failed.append(name)
                print(f"Failed {name}: {run.stderr.strip()}", flush=True)
                continue
            if state.startswith("queued-typing") and run.returncode == 0 and "PASS Toolkit queue through editor flush" in run.stderr:
                print(f"Verified {name}", flush=True)
                continue
            if (state in {"typing-colors", "typing-priority"} and run.returncode == 0
                    and "PASS current language and revision" in run.stderr
                    and "PASS settled tab colors matches full repaint" in run.stderr
                    and re.findall(r"First colored flush for (\w+) [\d.]+ ms", run.stderr)
                    == ["Rust", "SQL", "JSON"]):
                print(f"Verified {name}", flush=True)
                continue
            if state.startswith("typing-") and run.returncode == 0 and "PASS local typing" in run.stderr:
                print(f"Verified {name}", flush=True)
                continue
            if state in {"merge-large", "find-flow", "find-dense", "find-volume", "json-workflow", "trackpad", "plain-scroll", "quit-session", "save-workflow", "checkpoint-timing", "full-edit", "edit-128", "page-caret", "page-tab", "page-compare", "page-compare-max", "reload-flow", "compare-copy", "compare-order", "compare-fields", "compare-shift", "compare-import", "compare-rewrite", "indexed-tabs", "compare-motion", "wheel", "native-editing", "native-typing", "native-typing-ligatures", "styled", "cursor-steps"} and run.returncode == 0 and "PASS " in run.stderr:
                print(f"Verified {name}", flush=True)
                continue
            if run.returncode != 0 or not ppm.is_file():
                failed.append(name)
                print(f"Failed {name}: {run.stderr.strip()}", flush=True)
                continue
            if state == "icon-cache":
                # The fixture keeps the same controls and sizes for the entire run.
                # Bound retention independently of the cache's reported capacity.
                samples = re.findall(
                    r"^Icon cache at step (\d+) contains (\d+) images",
                    run.stderr, re.MULTILINE,
                )
                if [int(step) for step, _ in samples] != [1, 17, 33, 49, 65, 66]:
                    raise SystemExit(f"Missing icon samples in {name}: {samples}")
                limit = 4 * int(samples[0][1])
                if any(not 0 < int(count) <= limit for _, count in samples):
                    raise SystemExit(f"Unexpected icon retention in {name}: {samples}")
                with Image.open(before) as initial, Image.open(ppm) as final:
                    initial.save(output / f"{name}-before.png")
                    if initial.size != final.size:
                        raise SystemExit(f"Client changed size in {name}")
                    width, height = initial.size
                    scale = height / 740
                    for area in [
                        (0, 0, width, round(34 * scale)),
                        (0, height - round(26 * scale), width, height),
                    ]:
                        if initial.crop(area).tobytes() != final.crop(area).tobytes():
                            raise SystemExit(f"Controls changed in {name} at {area}")
            if state in {"compare-unified-scroll", "compare-unified-switch"}:
                with Image.open(ppm.with_suffix(".gap.png")) as image:
                    image.save(output / f"{name}.gap.png")
            if state == "git-file-scope":
                with Image.open(ppm.with_suffix(".branch.png")) as image:
                    image.save(output / f"{name}.branch.png")
            if state in {"git-pages", "git-pages-small"}:
                for view in ("next", "match", "empty"):
                    with Image.open(ppm.with_suffix(f".{view}.png")) as image:
                        image.save(output / f"{name}.{view}.png")
            if state == "page-find-long":
                for view in ("crossing", "partial"):
                    with Image.open(ppm.with_suffix(f".{view}.png")) as image:
                        if view == "crossing":
                            check_record_context(image)
                        image.save(output / f"{name}.{view}.png")
            if state == "find-line-end":
                rows = re.findall(r"Active row at (\d+) of (\d+)", run.stderr)
                if len(rows) != 2 or rows[0] == rows[1]:
                    raise ValueError(f"Find did not change lines in {name}")
                for i, path in enumerate([ppm.with_suffix(".first.png"), ppm]):
                    with Image.open(path) as frame:
                        def band(row, x):
                            y, height = map(int, rows[row])
                            return frame.getpixel((x, round(y * frame.height / height)))[:3]
                        for x in (frame.width // 2, frame.width - 50):
                            if (band(i, 6) == band(1-i, 6) or band(i, x) != band(i, 6)
                                    or band(1-i, x) != band(1-i, 6)):
                                raise ValueError(f"Line tint did not follow the result in {name}")
            with Image.open(ppm) as captured:
                if state == "json-position":
                    # Exclude the changing title, the scroll rails and the status line.
                    # The price changed off screen. No visible output should flicker.
                    scale = captured.width / 1180
                    paper = (255, 255, 255) if theme == "white" else (16, 19, 25)
                    area = tuple(round(v * scale) for v in (595, 112, 1173, 672))
                    baseline = None
                    for stage in ("before", "pending", "after", "repaired", "large"):
                        file = ppm if stage == "repaired" else ppm.with_suffix(f".{stage}.ppm")
                        with Image.open(file) as frame:
                            rows = frame.crop(area).convert("RGB")
                            margin = rows.crop((0, 0, round(2 * scale), rows.height))
                            digits = rows.crop((0, 0, round(35 * scale), rows.height))
                            if margin.getcolors(1) != [(margin.width * margin.height, paper)] or digits.getcolors(1):
                                raise ValueError(f"Missing or clipped line numbers in {name} during {stage}")
                            # Sample the centerline of the
                            # vertical track. A short, wide dash is hard to grab.
                            rail = frame.crop(tuple(round(v * scale) for v in (1168, 112, 1171, 672))).convert("RGB")
                            visible = [y for y in range(rail.height) if rail.getpixel((rail.width // 2, y)) != paper]
                            if not 20 * scale <= len(visible) <= 23 * scale or visible[-1] - visible[0] + 1 != len(visible):
                                raise ValueError(f"Missing or fragmented output scrollbar in {name} during {stage}")
                            if stage == "before":
                                baseline = rows.tobytes()
                            elif stage != "large" and baseline != rows.tobytes():
                                raise ValueError(f"Output repainted in {name} during {stage}")
                if state == "json-colors":
                    # The input overflows. The formatted pane fits. Check both
                    # gutters, both rail corners and the inactive output rail.
                    scale = captured.width / 1180
                    paper = (255, 255, 255) if theme == "white" else (16, 19, 25)
                    for x in (13, 581, 605, 760, 1169):
                        pixel = captured.getpixel((round(x * scale), round(677 * scale)))
                        if pixel[:3] != paper:
                            raise ValueError(f"Unexpected rail background in {name} at {x}: {pixel}")
                if state in {"search-stream", "search-limits"}:
                    windows = re.findall(r"Search read (\d+) windows, largest (\d+) bytes", run.stderr)
                    expected = 512 if state == "search-limits" else 80
                    if not windows or int(windows[0][0]) < expected or any(
                            int(size) > 512 * 1024 for _, size in windows):
                        raise ValueError(f"Missing or oversized live read in {name}")
                    # Verify the matched Japanese text or numeric ID in each
                    # visible result. Never color the source or action label.
                    scale = captured.width / 1180
                    gold = (255, 237, 170) if theme == "white" else (84, 68, 34)
                    def highlights(x, right, row):
                        box = (x, 128 + row * 32, right, 157 + row * 32)
                        crop = captured.crop(tuple(round(v * scale) for v in box)).convert("RGB")
                        pixels = crop.load()
                        return sum(pixels[x, y] == gold for y in range(crop.height)
                                   for x in range(crop.width)) / (scale * scale)
                    for row in range(2):
                        expect_hit = row == 0 or state == "search-limits"
                        if (highlights(316, 675, row) > 200) != expect_hit or highlights(683, 875, row):
                            raise ValueError(f"Wrong match highlight in {name} on row {row+1}")
                if state.startswith("record-zoom-"):
                    check_zoom(run.stderr, state, ppm, output, name)
                elif state.startswith("record-"):
                    check_wide_records(captured, run.stderr, state, ppm, output, name)
                captured.save(output / f"{name}.png")
            print(f"Captured {name}", flush=True)
    if failed:
        raise SystemExit("Failed states: " + ", ".join(failed))
