#!/usr/bin/env python3
"""Exercise keyboard navigation, focus and scrolling in a disposable Linux X11 session."""
from contextlib import contextmanager
import json
import os
import re
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

# The main window is titled “<document> - AirEdit”, including for restored tabs.
EDITOR_TITLE = r" - AirEdit$"


@contextmanager
def child(*args, **kwargs):
    proc = sp.Popen(args, **kwargs)
    try:
        yield proc
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except sp.TimeoutExpired:
                proc.kill()
                proc.wait()


def xdo(*args):
    return sp.check_output(["xdotool", *args], text=True, timeout=5).strip()


def key(name):
    xdo("key", "--clearmodifiers", "--delay", "25", name)
    time.sleep(.15)


def until(proc, check, label):
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError("AirEdit exited early during " + label)
        if check():
            return
        time.sleep(.04)
    raise RuntimeError("Timed out waiting for " + label)


def active():
    return xdo("getactivewindow")


def wait_window(name):
    return xdo("search", "--sync", "--onlyvisible", "--name", name).splitlines()[0]


def window_geometry(win):
    info = sp.check_output(["xwininfo", "-id", win], text=True, timeout=3)
    return [int(re.search(field + r":\s+(-?\d+)", info).group(1))
            for field in ("Absolute upper-left X", "Absolute upper-left Y", "Width", "Height")]


def above(app, other):
    # The EWMH stacking list is ordered from back to front. Merely setting
    # input focus can leave the focused client hidden under another window.
    order = sp.check_output(["xprop", "-root", "_NET_CLIENT_LIST_STACKING"],
                            text=True, timeout=3).split("#", 1)[-1]
    ids = [int(item.strip(), 16) for item in order.split(",") if item.strip().startswith("0x")]
    return int(app) in ids and int(other) in ids and ids.index(int(app)) > ids.index(int(other))


def screenshot(report, name):
    from PIL import ImageGrab
    time.sleep(.2)
    screen = ImageGrab.grab(xdisplay=os.environ["DISPLAY"])
    screen.save(report / (name + ".png"))
    return screen


def capture_workflow(binary, report, root):
    """Use a second X client to exercise registration, activation and return."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"capture_key": "J"}))
    note = state / "Scratchpad.md"
    note.write_bytes("東京 • ".encode())
    original = root / "original.txt"
    original.write_bytes(b"Selected before capture")
    with child(binary, "--", original, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(1)
            key("ctrl+a")
            with child("xmessage", "-title", "Capture source", "-geometry", "400x140+520+370",
                       "Return focus here", stdout=sp.DEVNULL, stderr=sp.DEVNULL):
                source = wait_window("^Capture source$")
                xdo("windowactivate", "--sync", source)
                for minimized in (False, True):
                    if minimized:
                        xdo("windowminimize", "--sync", win)
                    until(proc, lambda: active() == source and above(source, win), "source focus")
                    key("ctrl+alt+shift+j")
                    until(proc, lambda: active() == win and above(win, source), "global shortcut activation")
                    xdo("type", "--delay", "30", "second" if minimized else "first ")
                    screenshot(report, "from-minimized" if minimized else "from-source")
                    key("Escape")
                    expected = "東京 • first " + ("second" if minimized else "")
                    until(proc, lambda: note.read_text() == expected, "saving capture at note end")
                    until(proc, lambda: active() == source, "previous app focus")
                    screenshot(report, "returned-minimized" if minimized else "returned")
                    if not above(source, win):
                        raise RuntimeError("The prior app received focus but is still behind AirEdit")
                    assert original.read_bytes() == b"Selected before capture"
                    print(f"PASS Ctrl+Alt+Shift+J, append, Escape and return, minimized={minimized}")
                # Switch to another app while the note is still open. Repeating
                # the shortcut there should resume the note and retarget Escape.
                key("ctrl+alt+shift+j")
                until(proc, lambda: active() == win and above(win, source), "third capture")
                xdo("type", "--delay", "30", " third")
                with child("xmessage", "-title", "Second source", "-geometry", "400x140+510+350",
                           "Return to this app instead", stdout=sp.DEVNULL, stderr=sp.DEVNULL):
                    other = wait_window("^Second source$")
                    xdo("windowactivate", "--sync", other)
                    until(proc, lambda: active() == other and above(other, win), "switching away")
                    key("ctrl+alt+shift+j")
                    until(proc, lambda: active() == win and above(win, other), "resuming without Escape")
                    key("shift+Left")
                    key("ctrl+alt+shift+j")
                    xdo("type", "--delay", "30", "d again")
                    screenshot(report, "resumed")
                    key("Escape")
                    expected += " third again"
                    until(proc, lambda: note.read_text() == expected, "saving resumed note")
                    until(proc, lambda: active() == other and above(other, win), "latest app focus")
                    assert original.read_bytes() == b"Selected before capture"
                    print("PASS resume without Escape, preserve selection, return to latest app")
            xdo("windowactivate", "--sync", win)
            xdo("type", "--delay", "30", "selection restored")
            key("ctrl+s")
            until(proc, lambda: original.read_bytes() == b"selection restored", "previous selection")
            assert note.read_text() == expected
            print("PASS capture kept the original selection and left the note independent")
        except Exception:
            screenshot(report, "failure")
            raise


def drive(binary, report, root):
    from PIL import ImageChops

    def changed_pixels(before, after):
        diff = ImageChops.difference(before, after).convert("L")
        return sum(diff.histogram()[8:])

    def capture(name):
        return screenshot(report, name)

    project = root / "Data 東京"
    project.mkdir()
    first, other = project / "first file.txt", project / "inventory 東京.txt"
    first.write_bytes(b"first")
    other.write_bytes(b"inventory\r\nready")
    with child(binary, "--wait", "--", project, first, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(1)
            initial = capture("project")
            key("ctrl+p")
            xdo("type", "--delay", "30", "inventory")
            # A blinking cursor alone must never satisfy an overlay check.
            if changed_pixels(initial, capture("quick")) < 2000:
                raise RuntimeError("Quick Open did not appear")
            key("Return")
            time.sleep(.6)
            key("ctrl+End")
            # xclip only owns the clipboard on the disposable X server.
            extra = " • कीमत 東京 café مرحبا 🧭".encode()
            sp.run(["xclip", "-selection", "clipboard", "-in"], input=extra,
                   check=True, timeout=3, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
            key("ctrl+v")
            key("ctrl+s")
            saved = b"inventory\r\nready" + extra
            until(proc, lambda: other.read_bytes() == saved, "Unicode paste and CRLF save")
            assert first.read_bytes() == b"first"
            print("PASS Ctrl+P opened a folder result, Unicode paste and Ctrl+S preserved CRLF")
            edited = capture("edited")
            key("ctrl+comma")
            if changed_pixels(edited, capture("preferences")) < 10000:
                raise RuntimeError("Settings did not appear")
            key("Escape")
            dismissed = capture("dismissed")
            if changed_pixels(edited, dismissed) > 3000:
                raise RuntimeError("Escape did not restore the document")
            xdo("windowminimize", "--sync", win)
            until(proc, lambda: "IsUnMapped" in sp.check_output(
                ["xwininfo", "-id", win], text=True, timeout=3), "minimize")
            xdo("windowmap", "--sync", win)
            xdo("windowactivate", "--sync", win)
            until(proc, lambda: xdo("getactivewindow") == win, "restore")
            if changed_pixels(dismissed, capture("restored")) > 3000:
                raise RuntimeError("Restore changed the document view")
            key("ctrl+End")
            xdo("type", "--delay", "30", " restored")
            key("ctrl+s")
            until(proc, lambda: other.read_bytes() == saved + b" restored", "restored editing focus")
            print("PASS Settings, Escape and minimize/restore returned typing to the same document")
            key("ctrl+w")
            time.sleep(.3)
            key("ctrl+End")
            xdo("type", " original")
            key("ctrl+s")
            until(proc, lambda: first.read_bytes() == b"first original", "first tab focus")
            assert other.read_bytes() == saved + b" restored"
            key("ctrl+w")
            assert proc.wait(timeout=5) == 0
            print("PASS closing Quick Open result, saving original and exiting --wait")
        except Exception:
            capture("failure")
            raise


def scroll_workflow(binary, report, root, dark=False, narrow_tail=False):
    """Exercise the far edge of each thumb with real X events and save a scrolled edit."""
    from PIL import ImageChops

    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    theme = "Slate" if dark else "White"
    (state / "session.json").write_text(json.dumps({"theme": theme, "word_wrap": False}))
    path = root / "orders.txt"
    row = "".join(f"  Col {i:03d} | " for i in range(500))
    def record(i):
        body = "Tokyo • 東京" if narrow_tail and i >= 1400 else row
        return f"Order {i:04d}  {body}\n"

    original = "".join(map(record, range(1500))).encode()
    path.write_bytes(original)

    def drag(x, y, dx, dy):
        xdo("mousemove", str(x), str(y))
        xdo("mousedown", "1")
        try:
            for n in range(1, 6):
                xdo("mousemove", str(x + dx*n//5), str(y + dy*n//5))
                time.sleep(.05)
        finally:
            xdo("mouseup", "1")
        xdo("mousemove", "32", "32")

    def thumb(screen, points):
        pixels = [i for i, p in enumerate(points) if 65 <= screen.getpixel(p)[1] <= 202]
        if not pixels or not 20 <= len(pixels) <= 24 or pixels[-1] - pixels[0] + 1 != len(pixels):
            raise RuntimeError(f"Expected a continuous thumb, saw {len(pixels)} pixels at {pixels[:5]}")
        return points[pixels[0]]

    def settled(name, points, target):
        from PIL import ImageGrab
        start_time = time.monotonic()

        def at_target():
            screen = ImageGrab.grab(xdisplay=os.environ["DISPLAY"])
            return any(65 <= screen.getpixel(p)[1] <= 202 for p in points[target-1:target+2])

        until(proc, at_target, name)
        print(f"{name} reached target within {1000*(time.monotonic()-start_time):.0f} ms of polling")
        return screenshot(report, name)

    with child(binary, "--", path, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(1.2)
            x, y, w, h = window_geometry(win)
            print(f"{theme} {len(original):,} bytes, client {w}x{h} at {x},{y}")
            vertical = [(x+w-5, j) for j in range(y+68, y+h-39)]
            horizontal = [(i, y+h-33) for i in range(x+38, x+w-12)]
            start = screenshot(report, "start")
            if start.getpixel((x+w-5, y+280))[1] != (19 if dark else 252):
                raise RuntimeError("Unexpected rail background or theme")
            vx, vy = thumb(start, vertical)
            hx, hy = thumb(start, horizontal)
            drag(vx, vy+18, 0, 240)
            down = settled("down", vertical, vertical.index((vx, vy))+240+10)
            assert abs(thumb(down, vertical)[1] - vy - 240) <= 2
            assert thumb(down, horizontal) == (hx, hy)
            drag(hx+18, hy, 300, 0)
            across = settled("across", horizontal, horizontal.index((hx, hy))+300+10)
            assert abs(thumb(across, horizontal)[0] - hx - 300) <= 2
            assert thumb(across, vertical) == thumb(down, vertical)
            print("PASS vertical and horizontal drags, starting 18 pixels into each handle")
            xdo("windowminimize", "--sync", win)
            xdo("windowmap", "--sync", win)
            xdo("windowactivate", "--sync", win)
            until(proc, lambda: active() == win, "restore")
            restored = screenshot(report, "restored")
            bounds = (x+1, y+70, x+w-1, y+h-28)
            assert ImageChops.difference(across, restored).crop(bounds).getbbox() is None
            print("PASS minimize and restore preserved the entire scrolled view")
            xdo("mousemove", str(x+230), str(y+200))
            xdo("click", "1")
            key("z")
            key("ctrl+s")
            until(proc, lambda: path.stat().st_size == len(original)+1, "saving scrolled edit")
            saved = path.read_bytes()
            before, marker, after = saved.partition(b"z")
            line, column = before.count(b"\n")+1, len(before.rsplit(b"\n", 1)[-1])+1
            assert marker and before+after == original and line > 300 and column > 300
            key("ctrl+z")
            key("ctrl+s")
            until(proc, lambda: path.read_bytes() == original, "undo and byte-for-byte save")
            if narrow_tail:
                # Move from a very wide region to short multilingual rows.
                # The horizontal range must shrink and the hit test must
                # still point at the row shown on screen.
                current = screenshot(report, "before-tail")
                tx, ty = thumb(current, vertical)
                drag(tx, ty+10, 0, y+h-55-ty)
                tail = settled("tail", vertical, len(vertical)-22)
                assert not any(65 <= tail.getpixel(p)[1] <= 202 for p in horizontal)
                xdo("mousemove", str(x+230), str(y+200))
                xdo("click", "1")
                key("z")
                key("ctrl+s")
                until(proc, lambda: path.stat().st_size == len(original)+1, "editing narrow tail")
                before, marker, after = path.read_bytes().partition(b"z")
                assert marker and before+after == original and before.count(b"\n") >= 1400
                # The click is 155 pixels into the text at 9 pixels per
                # cell in this Xvfb profile, just after the final "o".
                assert before.endswith(b"  Tokyo"), before[-32:]
                key("ctrl+z")
                key("ctrl+s")
                until(proc, lambda: path.read_bytes() == original, "restored multilingual text")
                print("PASS dragging to short Unicode lines reset the horizontal offset and edit position")
            key("ctrl+Home")
            home = settled("home", vertical, vertical.index((vx, vy))+10)
            assert thumb(home, horizontal) == (hx, hy) and thumb(home, vertical) == (vx, vy)
            print(f"PASS clicked, edited and saved line {line}, column {column}, undid the edit and returned home")
        except Exception:
            screenshot(report, "failure")
            raise


def pick(name):
    xdo("type", "--delay", "20", name)
    time.sleep(.2)
    key("Return")
    time.sleep(.45)


def command(name):
    key("ctrl+shift+p")
    pick(name)


def copy(text):
    sp.run(["xclip", "-selection", "clipboard", "-in"], input=text.encode(),
           check=True, timeout=3, stdout=sp.DEVNULL, stderr=sp.DEVNULL)


def contents():
    return sp.check_output(["xclip", "-selection", "clipboard", "-out"], timeout=3).decode()


def special_paste(binary, report, root, dark=False):
    """Read TSV and JSON from another application on the private X server."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    path = root / "Results.txt"
    original = b"Replace this"
    path.write_bytes(original)
    with child(binary, "--wait", "--", path, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(.8)
            for name, cells, choices, expected in (
                    ("rows", "001\t東京\r\n", ["JSON rows"], '[\n  ["001","東京"]\n]'),
                    ("records", "sku\tprice\r\n0003\t52.00\r\n", ["JSON records"],
                     '[\n  {"sku": "0003", "price": "52.00"}\n]'),
                    ("tree", r'{"box":{"city":"東京","total":12.340}}',
                     ["Browse JSON", "box", "total"], "12.340")):
                key("ctrl+a")
                copy(cells)
                key("ctrl+shift+v")
                time.sleep(.25)
                screenshot(report, name)
                for choice in choices:
                    pick(choice)
                key("ctrl+s")
                until(proc, lambda: path.read_bytes() == expected.encode(), "Paste Special " + name)
                key("ctrl+z")
                key("ctrl+s")
                until(proc, lambda: path.read_bytes() == original, "Undo " + name)
                print("PASS X11 Paste Special", name, "saved the exact selection and one Undo restored it")
        except Exception:
            screenshot(report, "failure")
            print("First bytes after failure", path.read_bytes()[:80])
            raise


def tree_and_edits(binary, report, root, dark=False):
    """Filter a deep folder, edit outside a fold and replace three occurrences."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    project = root / "Project 東京"
    folder = project / "src" / "cargo" / "line items" / "pending"
    folder.mkdir(parents=True)
    other = project / "original.rs"
    other.write_bytes(b"// keep me")
    for n in range(80):
        (folder / f"data-display-rich-text-view-{n:02}.rs").write_bytes(b"// other result")
    for region in ("north", "south"):
        sibling = folder / f"annual-shipment-{region}-tax-rules.rs"
        sibling.write_bytes(region.encode())
    path = folder / "price-calculation-after-discounts.rs"
    code = "fn price() {\n    let price = 20;\n    println!(\"東京 {}\", price);\n}\n// End"
    original = code.replace("\n", "\r\n").encode()
    path.write_bytes(original)

    with child(binary, "--wait", "--", project, other, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(.9)
            # Use the native client origin so decorations do not affect 1x measurements.
            x, y, _, _ = window_geometry(win)

            def region(frame, a, b, w, h):
                return frame.crop((x+a, y+b, x+a+w, y+b+h))

            key("ctrl+shift+e")
            xdo("type", "--delay", "20", "shipment")
            time.sleep(.35)
            nearby = screenshot(report, "nearby")
            # Compare only the labels, excluding icons and the keyboard outline.
            north = region(nearby, 109, 165, 114, 17)
            south = region(nearby, 109, 190, 114, 17)
            assert north.tobytes() != south.tobytes(), "the clipped file names look identical"
            print("PASS narrow Files rows distinguish the north and south tax rules")
            key("ctrl+a")
            xdo("type", "--delay", "20", "pending price")
            time.sleep(.35)
            screenshot(report, "result")
            key("Return")
            time.sleep(.6)
            key("ctrl+Home")
            opened = screenshot(report, "opened")
            if dark:
                xdo("mousemove", "--window", win, "299", "77")
                xdo("click", "1")
            else:
                command("Toggle Fold at Cursor")
            collapsed = screenshot(report, "collapsed")

            def body_ink(frame):
                # The middle of line 2 contains code only while the block is open.
                return len(region(frame, 350, 90, 100, 15).getcolors(1500))

            assert body_ink(opened) > 4 and body_ink(collapsed) == 1, "failed to fold"
            key("ctrl+End")
            xdo("type", "--delay", "30", " of data")
            key("ctrl+s")
            until(proc, lambda: path.read_bytes() == original + b" of data", "save outside fold")
            assert other.read_bytes() == b"// keep me"
            saved = screenshot(report, "saved")
            assert body_ink(saved) == 1, "save silently expanded the block"
            print("PASS sidebar filter, fold and edit at end preserved all CRLF lines")
            if dark:
                xdo("click", "1")
            else:
                command("Unfold All Blocks")
            assert body_ink(screenshot(report, "unfolded")) > 4, "failed to reopen fold"
            key("ctrl+Home")
            for _ in range(4):
                key("Right")
            key("ctrl+shift+d")
            screenshot(report, "occurrences")
            xdo("type", "--delay", "40", "total")
            key("ctrl+s")
            final = original.replace(b"price", b"total") + b" of data"
            until(proc, lambda: path.read_bytes() == final, "three occurrence edit")
            screenshot(report, "edited")
            key("ctrl+z")
            key("ctrl+s")
            # Typing may be grouped as a single undo or as separate keys.
            until(proc, lambda: path.read_bytes() != final, "multi-caret undo")
            restored = path.read_bytes()
            assert restored in (original + b" of data",
                                 original.replace(b"price", b"tota") + b" of data")
            key("ctrl+shift+z")
            key("ctrl+s")
            until(proc, lambda: path.read_bytes() == final, "multi-caret redo")
            print("PASS three occurrences, Save, Undo and Redo retained the other text")
            key("ctrl+shift+e")
            xdo("type", "--delay", "15", "display")
            key("Down")
            key("End")
            key("shift+F10")
            screenshot(report, "menu")
            key("Escape")
            key("Escape")
            key("Escape")
            key("ctrl+End")
            xdo("type", "--delay", "20", " done")
            key("ctrl+s")
            until(proc, lambda: path.read_bytes() == final + b" done", "return from sidebar")
            assert all(f.read_bytes() == b"// other result" for f in folder.glob("data-*.rs"))
            print("PASS Escape returned focus to the edited file, all siblings unchanged")
        except Exception:
            screenshot(report, "failure")
            print("Saved", path.read_bytes())
            raise


def multi_clipboard(binary, report, root, dark=False):
    """Context menus and alternate PC keys must act on all selections."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    source = root / "notes.txt"
    original = "cost and cost\nunit cost"
    source.write_text(original)
    with child(binary, "--", source, cwd=root) as proc:
        xdo("windowactivate", "--sync", wait_window(EDITOR_TITLE))
        time.sleep(.8)
        key("Right")
        key("ctrl+shift+d")
        expected = "cost\ncost\ncost"
        copy("sentinel")
        if dark:
            key("Shift+F10")
            key("Escape")
            assert contents() == "sentinel", "dismissed menu changed clipboard"
            key("Shift+F10")
            screenshot(report, "copy-menu")
            key("Return")
        else:
            key("ctrl+Insert")
        assert contents() == expected, f"multiple Copy gave {contents()!r}"
        copy("cut sentinel")
        if dark:
            key("Shift+F10")
            key("Down")
            key("Down")
            key("Return")
        else:
            key("Shift+Delete")
        assert contents() == expected, f"multiple Cut gave {contents()!r}"
        key("ctrl+s")
        until(proc, lambda: source.read_text() == original.replace("cost", ""), "cut all")
        copy("price")
        if dark:
            key("Shift+F10")
            for _ in range(3):
                key("Down")
            key("Return")
        else:
            key("Shift+Insert")
        key("ctrl+s")
        until(proc, lambda: source.read_text() == original.replace("cost", "price"), "paste at all cursors")
        screenshot(report, "pasted")
        key("ctrl+z")
        key("ctrl+z")
        key("ctrl+s")
        until(proc, lambda: source.read_text() == original, "Undo Paste and Cut")
        print("PASS three selections copied, cut, pasted and undone as a group")
        key("Escape")
        assert proc.poll() is None, "Escape closed the main editor"
        key("Escape")
        assert proc.poll() is None, "repeat Escape closed the main editor"
        key("ctrl+Home")
        key("Right")
        key("ctrl+shift+d")
        if dark:
            key("Shift+F10")
            key("Down")
            key("Return")
        else:
            key("ctrl+a")
        key("ctrl+c")
        screenshot(report, "select-all")
        assert contents() == original, f"Select All gave {contents()!r}"
        print("PASS Select All restored a single full-document selection")


def fold_edges(binary, report, root, dark=False):
    """A reveal must keep the source caret, including the EOF just beyond a closed block."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    source = root / "Notes.md"
    text = "# First\nCafé\n# Last\n東京"
    source.write_text(text)
    with child(binary, "--", source, cwd=root) as proc:
        xdo("windowactivate", "--sync", wait_window(EDITOR_TITLE))
        time.sleep(.75)
        for nav, action, result in [
            (["ctrl+End"], "x", text + "x"),
            (["ctrl+Home", "Down"], "BackSpace", text.replace("é\n#", "é#")),
            (["ctrl+Home", "End"], "Delete", text.replace("First\n", "First")),
        ]:
            command("Fold All Blocks")
            for step in nav:
                key(step)
            key(action)
            key("ctrl+s")
            assert source.read_text() == text, f"first {action} changed folded source"
            screenshot(report, "edge-" + action)
            key(action)
            key("ctrl+s")
            time.sleep(.45)
            assert source.read_text() == result, f"{action} edited at wrong caret: {source.read_text()!r}"
            key("ctrl+z")
            key("ctrl+s")
            until(proc, lambda: source.read_text() == text, "undo " + action)
            print("PASS", action, "retained logical caret across folded boundary")


def folded_edit(binary, report, root, dark=False):
    """First reveal a folded selection, then retry without having to select again."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    source = root / "Review.md"
    text = "# First\nCafé\n## Nested\n東京\n# Last\nFinal line"
    source.write_text(text)
    with child(binary, "--", source, cwd=root) as proc:
        xdo("windowactivate", "--sync", wait_window(EDITOR_TITLE))
        time.sleep(.75)
        for action, result in [("ctrl+v", "Pasted 東京"), ("Delete", ""), ("x", "x"),
                               ("menu", "Pasted 東京"), ("BackSpace", "")]:
            def apply():
                if action == "menu":
                    key("Shift+F10")
                    key("End")
                    key("Return")
                else:
                    key(action)
            command("Fold All Blocks")
            key("ctrl+a")
            copy("Pasted 東京")
            apply()
            screenshot(report, "review-" + action)
            key("ctrl+s")
            assert source.read_text() == text, f"first {action} changed folded source"
            key("ctrl+c")
            assert contents() == text, f"{action} lost selection on review: {contents()!r}"
            copy("Pasted 東京")
            apply()
            key("ctrl+s")
            until(proc, lambda: source.read_text() == result, "replace reviewed selection with " + action)
            key("ctrl+z")
            key("ctrl+s")
            until(proc, lambda: source.read_text() == text, "undo " + action)
            print("PASS", action, "review, retry, Save and Undo on nested folds through EOF")


def folded_clipboard(binary, report, root, dark=False):
    """A fold changes visibility, never the content of a copied block."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    source = root / "Costs.rs"
    text = 'fn amount() {\n    let value = 73;\n    println!("東京 {}", value);\n}\n// end'
    source.write_text(text)
    with child(binary, "--", source, cwd=root) as proc:
        xdo("windowactivate", "--sync", wait_window(EDITOR_TITLE))
        time.sleep(.75)
        command("Toggle Automatic Clipboard History")
        command("Fold All Blocks")
        key("ctrl+a")
        screenshot(report, "selection")
        copy("waiting for a folded copy")
        if dark:
            key("Shift+F10")
            key("Return")
        else:
            key("ctrl+c")
        received = contents()
        assert received == text, f"folded Copy gave {received!r}"
        # Check history before the next Cut can replace a broken entry.
        key("ctrl+shift+n")
        copy("external")
        command("Paste from Local Clipboard History")
        screenshot(report, "history")
        key("Return")
        screenshot(report, "pasted")
        assert contents() == "external", "paste changed the system clipboard"
        key("ctrl+a")
        key("ctrl+c")
        assert contents() == text, "incomplete history entry"
        assert source.read_text() == text
        print("PASS Folded Copy, select all and local history preserved every source line")
        key("ctrl+Tab")
        key("ctrl+a")
        copy("unchanged until reviewed")
        key("ctrl+x")
        screenshot(report, "review")
        assert contents() == "unchanged until reviewed", "first Cut changed the clipboard"
        key("ctrl+s")
        assert source.read_text() == text, "first Cut deleted hidden text"
        key("ctrl+x")
        assert contents() == text, "second Cut did not use expanded selection"
        key("ctrl+z")
        key("ctrl+s")
        until(proc, lambda: source.read_text() == text, "Undo the reviewed cut")
        print("PASS First Cut revealed the block, second Cut and Undo preserved Unicode")


def clipboard_history(binary, report, root, dark=False):
    """Only this virtual X11 display owns the OS clipboard during the test."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    session = state / "session.json"
    session.write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    source = root / "Notes.txt"
    public = "Air freight 東京"
    private = "private-317801"
    source.write_text(public)
    toggle = "Toggle Automatic Clipboard History"
    paste = "Paste from Local Clipboard History"

    with child(binary, "--", source, cwd=root) as proc:
        try:
            xdo("windowactivate", "--sync", wait_window(EDITOR_TITLE))
            time.sleep(.6)
            key("ctrl+a")
            key("ctrl+c")
            assert contents() == public
            command(toggle)
            key("ctrl+a")
            key("ctrl+x")
            assert contents() == public
            key("ctrl+z")
            key("ctrl+a")
            copy("menu selection pending")
            key("Shift+F10")
            screenshot(report, "menu")
            key("Return")
            until(proc, lambda: contents() == public, "Return on default Copy")
            key("ctrl+shift+n")
            xdo("type", "--delay", "18", private)
            key("ctrl+a")
            key("ctrl+c")
            assert contents() == private
            copy("External value")
            command(paste)
            screenshot(report, "chooser")
            key("Return")
            # History never replaces the X11 clipboard, even for a private target.
            assert contents() == "External value"
            key("ctrl+a")
            key("ctrl+c")
            assert contents() == public, "private or external text was recorded, or no paste"
            key("ctrl+z")
            key("ctrl+a")
            key("ctrl+c")
            assert contents() == private, "Undo after inserting from history"
            print("PASS Editor Cut, menu Copy, private and external exclusion, paste and Undo")
            command(toggle)
            command(paste)
            screenshot(report, "off")
            xdo("type", "--delay", "30", "cleared")
            key("ctrl+a")
            key("ctrl+c")
            assert contents() == "cleared", "history picker reopened after disabling"
            assert source.read_text() == public
            for path in state.rglob("*"):
                if path.is_file():
                    assert private.encode() not in path.read_bytes(), path.name
            print("PASS Window toggle clears entries without closing the draft or saving private text")
        except Exception:
            screenshot(report, "failure")
            raise


def private_recovery(binary, report, root, dark=False):
    """Stop only our test editor, with a private tab active and a regular draft behind it."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    session = state / "session.json"
    session.write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    path = root / "Public draft.txt"
    original = b"Original file\r\n"
    path.write_bytes(original)
    regular = "draft-23174"
    private = "private-45728"

    def select_and_check(expected):
        copy("clipboard sentinel")
        key("ctrl+a")
        key("ctrl+c")
        assert contents() == expected, "unexpected document selected"

    def check_storage():
        assert path.read_bytes() == original, "unsaved edits reached the source file"
        assert [row.get("text") for row in json.loads(session.read_text())["tabs"]] == [regular]
        for item in state.rglob("*"):
            if item.is_file():
                assert private.encode() not in item.read_bytes(), item.name

    def activate():
        xdo("windowactivate", "--sync", wait_window(EDITOR_TITLE))
        time.sleep(.8)

    with child(binary, "--", path, cwd=root) as proc:
        try:
            activate()
            key("ctrl+a")
            xdo("type", "--delay", "25", regular)
            until(proc, lambda: regular in session.read_text(), "ordinary recovery checkpoint")
            previous = session.stat().st_mtime_ns
            key("ctrl+shift+n")
            xdo("type", "--delay", "25", private)
            until(proc, lambda: session.stat().st_mtime_ns != previous, "checkpoint with private tab open")
            check_storage()
            key("ctrl+w")
            screenshot(report, "private-warning")
            key("Escape")
            select_and_check(private)
            screenshot(report, "private-retained")
            print("PASS Private tab close, Escape and selection copy on an isolated display")
            key("ctrl+q")
            screenshot(report, "private-quit")
            key("Escape")
            select_and_check(private)
            check_storage()
            print("PASS Ctrl+Q and Escape keep private edits in memory and off disk")
            proc.kill()
            proc.wait(timeout=5)
            check_storage()
        except Exception:
            screenshot(report, "before-failure")
            raise
    with child(binary, cwd=root) as proc:
        try:
            activate()
            select_and_check(regular)
            screenshot(report, "restored")
            check_storage()
            key("ctrl+s")
            until(proc, lambda: path.read_bytes() == regular.encode(), "saving recovered draft")
            print("PASS Only the ordinary draft returned after forced stop, disk stayed untouched until Save")
        except Exception:
            screenshot(report, "after-failure")
            raise


def git_review(binary, report, root, dark=False):
    """All Git writes, including staging, are confined to a fresh fixture."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    project = root / "Review"
    project.mkdir()

    def git(*args):
        return sp.check_output(["git", "-c", "user.name=AirEdit QA",
                                "-c", "user.email=test@example.invalid", *args],
                               cwd=project, timeout=5).decode()

    git("init", "-q", "-b", "main")
    path = project / "Prices.txt"
    middle = "".join(f"Order {i:02d}\n" for i in range(15))
    base = "Tax 10\n" + middle + "Price 39\n"
    path.write_text(base)
    git("add", "Prices.txt")
    git("commit", "-qm", "Add prices")
    prices = git("rev-parse", "HEAD").strip()
    git("checkout", "-q", "-b", "review")
    path.write_text(base.replace("Tax 10", "Tax 9"))
    git("commit", "-qam", "Preview tax")
    review = git("rev-parse", "HEAD").strip()
    git("checkout", "-q", "main")
    (project / "Notes.txt").write_text("Notes\n")
    git("add", "Notes.txt")
    git("commit", "-qm", "Update notes")
    latest = git("rev-parse", "HEAD").strip()
    first = base.replace("Tax 10", "Tax 12")
    edited = first.replace("Price 39", "Price 42")
    path.write_text(edited)
    with child(binary, "--", path, cwd=root) as proc:
        def click(x, y):
            xdo("mousemove", "--window", win, str(x), str(y))
            xdo("click", "1")
            time.sleep(.35)

        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(.8)
            command("Git History")
            screenshot(report, "consent")
            key("Tab")
            key("Return")
            time.sleep(.8)
            screenshot(report, "history")
            copy("empty")
            click(552,120)
            until(proc, lambda: contents() == latest, "copy full commit ID")
            click(155,120)
            key("Down")
            key("ctrl+c")
            until(proc, lambda: contents() == prices, "copy outlined commit")
            print("PASS X11 copied displayed ID by click and outlined ID with Ctrl+C")
            click(548,53)
            key("End")
            key("Return")
            time.sleep(.5)
            screenshot(report, "scoped")
            copy("empty")
            click(552,120)
            until(proc, lambda: contents() == prices, "filter history by current file")
            click(91,53)
            key("End")
            key("Return")
            time.sleep(.5)
            screenshot(report, "branch")
            copy("empty")
            click(552,120)
            until(proc, lambda: contents() == review, "display review tip")
            if git("branch","--show-current").strip() != "main":
                raise RuntimeError("Review changed HEAD")
            print("PASS current file scope, checked-out branch unchanged")
            command("Git Changes")
            time.sleep(.6)
            screenshot(report, "changes")
            click(480,114)
            key("shift+Return")
            time.sleep(.7)
            screenshot(report, "staged")
            until(proc, lambda: git("show",":Prices.txt") == first, "stage only first hunk")
            click(125,146)
            key("Left")
            screenshot(report, "folded")
            key("Right")
            click(125,146)
            click(480,114)
            key("shift+Return")
            until(proc, lambda: git("show",":Prices.txt") == base, "unstage first hunk")
            if path.read_text() != edited or git("rev-parse","HEAD").strip() != latest:
                raise RuntimeError("Index operation changed working file or commit")
            print("PASS Shift+Return staged one hunk and unstaged it without modifying the working file")
            command("Open Scratchpad")
            key("ctrl+v")
            note = state / "Scratchpad.md"
            until(proc, lambda: note.is_file() and note.read_text() == review, "save copied ID in Scratchpad")
            print("PASS Scratchpad received and autosaved the full review branch commit ID")
        except Exception:
            screenshot(report, "failure")
            print("Index at failure", repr(git("show",":Prices.txt")))
            raise


def compare_json_branch(binary, report, root, dark=False):
    """Move a nested selection between actual LF and CRLF files, then undo."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    files = (root / "Before.json", root / "Current.json")
    branches = (
        '{\n    "city": "München",\n    "route": "A",\n    "stops": [\n      "東京",\n      "京都"\n    ]\n  }',
        '{\n    "city": "मुंबई",\n    "route": "A",\n    "stops": ["दिल्ली"]\n  }',
    )

    def invoice(side, source):
        text = '{\n  "delivery": ' + branches[source] + ',\n  "price": ' + ("18.50", "99.95")[side] + '\n}\n'
        return text.replace("\n", "\r\n" if side else "\n").encode()

    original = tuple(invoice(i, i) for i in range(2))
    for path, data in zip(files, original):
        path.write_bytes(data)
    with child(binary, "--wait", "--", *files, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(1)
            key("ctrl+p")
            pick(files[1].name)
            command("Compare with File")
            pick(files[0].name)
            time.sleep(.55)
            for dest, label in enumerate(("left", "right")):
                command("Browse JSON Changes")
                key("Right")  # Expand delivery. The first changed field gets focus.
                key("Down")
                key("Down")
                screenshot(report, label + "-picker")
                key("Return")
                key("shift+F10")
                key("Home")
                if dest:
                    key("Down")
                screenshot(report, label + "-menu")
                key("Return")
                time.sleep(.45)
                if tuple(p.read_bytes() for p in files) != original:
                    raise RuntimeError("Branch transfer wrote to disk before Save")
                key("ctrl+s")
                expected = invoice(dest, 1 - dest)
                until(proc, lambda: files[dest].read_bytes() == expected, "save branch to " + label)
                if files[1 - dest].read_bytes() != original[1 - dest]:
                    raise RuntimeError("Changed the source of a branch transfer")
                screenshot(report, label + "-saved")
                key("ctrl+z")
                key("ctrl+s")
                until(proc, lambda: tuple(p.read_bytes() for p in files) == original,
                      "restore exact files after branch transfer to " + label)
                print("PASS transfer to", label, "kept adjacent price, Unicode, line endings and exact Undo")
        except Exception:
            screenshot(report, "failure")
            raise


def compare_rules(binary, report, root, dark=False):
    """Verify focus by copying the actual targeted text on a private X display."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    files = (root / "Before.json", root / "Current.json")
    original = tuple(json.dumps({"orders": [{"id": 7, "price": price}]}) for price in (215, 245))
    for path, text in zip(files, original):
        path.write_text(text)
    with child(binary, "--wait", "--", *files, cwd=root):
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(1)
            key("ctrl+p")
            pick(files[1].name)
            command("Compare with File")
            pick(files[0].name)
            time.sleep(.6)
            left, top, _, _ = window_geometry(win)

            def click(x, y):
                xdo("mousemove", "--window", win, str(x), str(y))
                xdo("click", "1")
                time.sleep(.25)

            # The two line counters occupy the leading part of the toolbar.
            click(648, 55)
            key("Home")
            key("Down")
            key("Down")
            key("Return")
            time.sleep(.5)
            screenshot(report, "mode")
            click(810, 212)
            fields = [("array", "/orders"), ("key", "id"), ("ignore", "date")]
            accent = (10, 132, 255) if dark else (8, 120, 237)
            for index, (field, value) in enumerate(fields):
                key("F6")
                key("ctrl+a")
                xdo("type", "--delay", "35", value)
                time.sleep(.4)
                frame = screenshot(report, field)
                # Sample the middle of all three top borders in this 1x fixture.
                # A retained accent on the previous field is a focus error too.
                rings = [any(frame.getpixel((left + x, top + y))[:3] == accent
                             for y in range(81, 86)) for x in (135, 345, 570)]
                if rings != [i == index for i in range(3)]:
                    raise RuntimeError(f"Incorrect {field} focus borders: {rings}")
                key("ctrl+a")
                key("ctrl+c")
                if contents() != value:
                    raise RuntimeError("Could not edit " + field)
            for expected in ["id", "/orders", original[1]]:
                key("shift+F6")
                key("ctrl+a")
                key("ctrl+c")
                if contents() != expected:
                    raise RuntimeError("Shift+F6 missed " + expected + ", got " + contents())
            if tuple(path.read_text() for path in files) != original:
                raise RuntimeError("Editing a rule changed a source file")
            print("PASS only the focused rule has an accent border after each F6")
            print("PASS F6 edited all three rules and Shift+F6 returned to the original right source")
        except Exception:
            screenshot(report, "failure")
            raise


def compare_saved_files(binary, report, root, dark=False, large=False):
    """Verify both receiving files on disk after native keyboard edits."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    left, right = root / "Before.txt", root / "Current.txt"
    before = "Order 001\nDestination 東京\nPrice 19.99\nDelivered\n".encode()
    after = "Order 001\r\nDestination 東京\r\nPrice 29.99\r\nDelivered\r\n".encode()
    if large:
        row = b"Order " + b"X" * 249
        before += (row + b"\n") * 65536
        after += (row + b"\r\n") * 65536
    print("Compare input bytes", len(before), len(after), flush=True)
    left.write_bytes(before)
    right.write_bytes(after)
    with child(binary, "--wait", "--", left, right, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(1)
            key("ctrl+p")
            pick("Current.txt")
            command("Compare with File")
            pick("Before.txt")
            time.sleep(2.5 if large else .55)
            screenshot(report, "both")
            info = xdo("getwindowgeometry", "--shell", win)
            width = int(dict(row.split("=") for row in info.splitlines())["WIDTH"])
            for keyname, target, original, from_price, to_price in (
                ("shift+F8", right, after, b"29.99", b"19.99"),
                ("shift+F7", left, before, b"19.99", b"29.99"),
            ):
                if dark:
                    # Use the actual pair of arrows on line 3 of this 1x X11 fixture.
                    offset = 11 if target == right else -11
                    xdo("mousemove", "--window", win, str(width // 2 + offset), "159")
                    xdo("click", "1")
                    keyname = "Click " + ("right" if offset > 0 else "left") + " arrow"
                else:
                    key("F8")
                    key(keyname)
                time.sleep(1.4 if large else .65)
                if left.read_bytes() != before or right.read_bytes() != after:
                    raise RuntimeError("Transfer wrote before Save")
                key("ctrl+s")
                until(proc, lambda: target.read_bytes() == original.replace(from_price, to_price),
                      "transfer and save " + target.name)
                screenshot(report, "saved-" + target.stem)
                key("ctrl+z")
                time.sleep(.45)
                key("ctrl+s")
                until(proc, lambda: left.read_bytes() == before and right.read_bytes() == after,
                      "undo and save " + target.name)
                print("PASS", keyname, target.name, "saved to the correct side and undone with the original line endings")
            for name, target, original in [("left", left, before), ("right", right, after)]:
                x = width * (1 if name == "left" else 3) // 4
                xdo("mousemove", "--window", win, str(x), "168")
                xdo("click", "1")
                key("ctrl+Home")
                xdo("type","--delay","40", "Test ")
                time.sleep(.45)
                key("ctrl+s")
                until(proc, lambda: target.read_bytes() == b"Test " + original, "direct edit " + name)
                key("ctrl+z")
                time.sleep(.45)
                key("ctrl+s")
                until(proc, lambda: left.read_bytes() == before and right.read_bytes() == after,
                      "undo typing " + name)
                print("PASS direct typing, Ctrl+S and Undo in", name, "pane")
        except Exception:
            screenshot(report, "failure")
            print("First bytes after failure", left.read_bytes()[:80], right.read_bytes()[:80])
            raise


def table_paste(binary, report, root, dark=False):
    """Use the clipboard on this disposable X server, never the host clipboard."""
    state = Path(os.environ["AIREDIT_STATE_DIR"])
    state.mkdir()
    (state / "session.json").write_text(json.dumps({"theme": "Slate" if dark else "White"}))
    path = root / "Prices 東京.csv"
    original = b"ID,Price,City\r\n001,22,Oslo\r\n002,33,London\r\n003,44,Paris\r\n"
    path.write_bytes(original)

    with child(binary, "--wait", "--", path, cwd=root) as proc:
        try:
            win = wait_window(EDITOR_TITLE)
            xdo("windowactivate", "--sync", win)
            time.sleep(.8)
            command("Edit CSV or TSV as Table")
            key("Down")
            key("Right")
            key("ctrl+c")
            until(proc, lambda: contents() == "22", "selected price")
            cells = '025\t"東京, 日本"\r\n009\tदिल्ली\r\n'
            copy(cells)
            key("ctrl+v")
            time.sleep(.4)
            screenshot(report, "pasted")
            if path.read_bytes() != original:
                raise RuntimeError("Paste wrote to the file before Save")
            key("ctrl+c")
            until(proc, lambda: contents() == "025\t東京, 日本\n009\tदिल्ली", "copied result")
            key("ctrl+s")
            expected = 'ID,Price,City\r\n001,025,"東京, 日本"\r\n002,009,दिल्ली\r\n003,44,Paris\r\n'.encode()
            until(proc, lambda: path.read_bytes() == expected, "saving rectangle")
            print("PASS X11 Ctrl+V, Ctrl+C and Save preserve Unicode, quoted commas, CRLF and zeros")
            copy("wrong size")
            key("ctrl+v")
            time.sleep(.4)
            key("ctrl+s")
            if path.read_bytes() != expected:
                raise RuntimeError("Mismatched paste changed a field")
            key("ctrl+z")
            key("ctrl+s")
            until(proc, lambda: path.read_bytes() == original, "Undo all cells")
            print("PASS X11 wrong-sized paste rejected and one Undo restored exact input")
            key("ctrl+a")
            key("ctrl+c")
            until(proc, lambda: contents() == original.decode().replace(",", "\t").replace("\r\n", "\n").rstrip("\n"),
                  "Select All and Copy")
            print("PASS X11 Ctrl+A copies entire table")
        except Exception:
            screenshot(report, "failure")
            raise


def inspection(binary, report, root):
    """Use the real command overlay and save a source after closing its preview."""
    project = root / "preview checks"
    project.mkdir()
    config = project / "service.yaml"
    config.write_text("service:\n  api_key: example\n  port: 443\n")
    source = project / "picture.svg"
    source.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="320" height="160">'
                      '<rect width="320" height="160" fill="#318267"/></svg>')
    with child(binary, "--", project, config, cwd=root) as proc:
        win = wait_window(EDITOR_TITLE)
        xdo("windowactivate", "--sync", win)
        time.sleep(1)
        command("Inspect Configuration")
        masked = screenshot(report, "masked-config")
        x, y, w, h = window_geometry(win)
        # Left of the picker the source should be fully covered.
        patch = masked.crop((x + 10, y + 104, x + w // 5, y + h // 2))
        key("Escape")
        shown = screenshot(report, "config-source")
        if patch.getbbox() is None or len(set(patch.getdata())) > 2:
            raise RuntimeError("Source content visible behind masked configuration")
        if len(set(shown.crop((x + 10, y + 60, x + w // 5, y + h // 2)).getdata())) < 4:
            raise RuntimeError("Escape did not restore the editing surface")
        command("Customize File Toolbar")
        pick("Pin Compare with File")
        key("ctrl+p")
        pick("picture.svg")
        command("Preview SVG")
        image = screenshot(report, "svg-preview")
        if sum(rgb == (49, 130, 103) for rgb in image.convert("RGB").getdata()) < 10000:
            raise RuntimeError("Static SVG did not render")
        key("ctrl+w")
        time.sleep(.6)
        screenshot(report, "svg-return")
        print("Focused window after closing preview", xdo("getwindowname", active()), flush=True)
        key("ctrl+a")
        key("ctrl+c")
        if contents() != source.read_text():
            raise RuntimeError("Closing preview did not restore source focus")
        key("ctrl+End")
        xdo("type", "--delay", "30", "edited")
        key("ctrl+s")
        until(proc, lambda: source.read_text().endswith("</svg>edited"), "editing source after preview")
        if "api_key: example" not in config.read_text():
            raise RuntimeError("Masked inspection edited the source")


def desktop_menus(binary, report, root):
    """Verify that a round trip to a parent restores the correct menu item."""
    source = root / "invoice.json"
    original = '{"a":7,"b":5}'
    source.write_text(original)
    with child(binary, source) as proc:
        win = wait_window(EDITOR_TITLE)
        xdo("windowactivate", "--sync", win)
        until(proc, lambda: active() == win, "focus JSON editor")
        for name in ("search", "tools"):
            key("alt+" + name[0])
            screenshot(report, name)
            key("Escape")
        key("alt+e")
        for letter in "for":
            key(letter)
        key("Right")
        screenshot(report, "format")
        key("Left")
        key("Right")
        key("Return")
        time.sleep(.5)
        key("ctrl+s")
        until(proc, lambda: "\n" in source.read_text().strip(), "formatted JSON saved")
        assert json.loads(original) == json.loads(source.read_text())
        print("PASS Edit, Format, keyboard back, Format Document and Save")


WORKFLOWS = {"menus": desktop_menus, "inspection": inspection, "keyboard": drive, "table": table_paste,
             "dark-table": lambda *args: table_paste(*args, dark=True),
             "special": special_paste,
             "dark-special": lambda *args: special_paste(*args, dark=True),
             "tree": tree_and_edits,
             "dark-tree": lambda *args: tree_and_edits(*args, dark=True),
             "multi-copy": multi_clipboard,
             "dark-multi-copy": lambda *args: multi_clipboard(*args, dark=True),
             "fold-edge": fold_edges,
             "dark-fold-edge": lambda *args: fold_edges(*args, dark=True),
             "fold-edit": folded_edit,
             "dark-fold-edit": lambda *args: folded_edit(*args, dark=True),
             "folded-copy": folded_clipboard,
             "dark-folded-copy": lambda *args: folded_clipboard(*args, dark=True),
             "clips": clipboard_history,
             "dark-clips": lambda *args: clipboard_history(*args, dark=True),
             "privacy": private_recovery,
             "dark-privacy": lambda *args: private_recovery(*args, dark=True),
             "git": git_review,
             "dark-git": lambda *args: git_review(*args, dark=True),
             "json-branch": compare_json_branch,
             "dark-json-branch": lambda *args: compare_json_branch(*args, dark=True),
             "rules": compare_rules,
             "dark-rules": lambda *args: compare_rules(*args, dark=True),
             "compare": compare_saved_files,
             "dark-compare": lambda *args: compare_saved_files(*args, dark=True),
             "large-compare": lambda *args: compare_saved_files(*args, large=True),
             "capture": capture_workflow, "scroll": scroll_workflow,
             "slate": lambda *args: scroll_workflow(*args, dark=True),
             "tail": lambda *args: scroll_workflow(*args, narrow_tail=True),
             "night": lambda *args: scroll_workflow(*args, dark=True, narrow_tail=True)}


def run_isolated(name, binary, report, root):
    with child("openbox", "--sm-disable", stdout=sp.DEVNULL, stderr=sp.DEVNULL):
        time.sleep(.5)
        WORKFLOWS[name](binary, report, root)


if __name__ == "__main__":
    workflow = sys.argv[3] if len(sys.argv) == 4 else "keyboard"
    if len(sys.argv) not in (3, 4) or workflow not in WORKFLOWS or not sys.platform.startswith("linux"):
        raise SystemExit("Usage on Linux: python3 scripts/check-x11.py BINARY REPORT_DIRECTORY "
                         + "[" + "|".join(WORKFLOWS) + "]")
    binary, report = (Path(arg).resolve() for arg in sys.argv[1:3])
    report.mkdir(parents=True, exist_ok=True)
    # Never reuse the caller's display, desktop services, clipboard or profile.
    with tempfile.TemporaryDirectory(prefix="airedit-x11-") as home:
        env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", HOME=home,
                   XDG_RUNTIME_DIR=home, AIREDIT_STATE_DIR=str(Path(home) / "state"))
        sp.run(["xvfb-run", "-a", "-s", "-screen 0 1440x920x24 -nolisten tcp",
                sys.executable, "-c",
                "import runpy, sys; from pathlib import Path; "
                "runpy.run_path('check-x11.py')['run_isolated'](sys.argv[1], *map(Path, sys.argv[2:]))",
                workflow, binary, report, home],
               cwd=Path(__file__).resolve().parent, env=env, check=True, timeout=55)
