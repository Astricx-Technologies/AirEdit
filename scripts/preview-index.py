#!/usr/bin/env python3
"""Index only the existing, paired White and Slate screenshots in a QA folder."""
from pathlib import Path
from html import escape
import argparse
from base64 import b64encode
import re
from math import hypot

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("root", type=Path, nargs="?", default=Path("dist/airedit-preview"))
parser.add_argument("--platform", choices=("macOS", "Linux", "Windows"), default="macOS",
                    help="Label the capture platform, independent of where the gallery is generated")
parser.add_argument("--states", action="store_true", help="List all normal-fixture Mac views for visual-capture.py")
parser.add_argument("--appearance-states", action="store_true", help="List the isolated appearance and menu fixtures")
parser.add_argument("--input-states", action="store_true", help="List the isolated editing and file review fixtures")
verify = parser.add_mutually_exclusive_group()
verify.add_argument("--verify-appearance", type=Path, metavar="EXECUTABLE",
                    help="Verify the isolated Settings, palette and line spacing checks")
verify.add_argument("--verify-input", type=Path, metavar="EXECUTABLE",
                    help="Verify the isolated editing, pointer and Compare checks against this debug executable")
verify.add_argument("--verify-native", type=Path, metavar="EXECUTABLE",
                    help="Require a complete Mac capture set produced after this debug executable was built")
args = parser.parse_args()
root = args.root
groups = {
    "Editor and navigation": "editor code-window navigation multi-move multi-log page-preview page-find page-find-small find-tail find-edge find-split workspace sidebar sidebar-scroll file-filter file-create quick path-open quick-burst everywhere search-locations search-filters search-commands search-settings palette private folding split split-compact split-input writing tabs tab-motion tab-overflow tab-switch tab-drag tab-menu long-paths scrollbars window-cycle",
    "Settings and controls": "settings appearance-input theme-list editor-settings recovery-settings clips-settings clips-picker small-settings small-fonts update-settings update-offline update-notice update-prompt keyboard-shortcuts command-icons palette-shortcuts remap format-keys fonts indentation operators-plain operators language-scroll dropdown warning warning-duplicate warning-long warning-private warning-detail prompt prompt-keys tooltip",
    "Mac keyboard checks": "native-panes native-keys native-menu native-popup native-text native-select native-ime native-ime-fold native-ime-compare native-ime-multi native-multiple native-settings accessibility",
    "Review and restore": "merge-alert merge-compact merge-compact-choice merge-compact-ready merge-compact-stale merge-missing merge-note merge-keys disk-review disk-conflict merge-incomplete merge-stale merge-local merge-restart merge-apply local-history find-files find-navigation replace-files small-replace edit-results batch-roundtrip line-review line-undo timeline-moved timeline-many timeline-blocks timeline-picker timeline-repeat timeline-remaining",
    "Compare": "matching-menu matching-picker matching-long matching-json matching-tsv matching-csv dock-compare compare code-review code-unified compare-compact compare-wide compare-wide-unified compare-prices compare-prices-unified compare-parts find-compare find-unified compare-row compare-spacing compare-input compare-swap compare-resize compare-arrows compare-click compare-hit compare-transfer compare-scroll compare-saved compare-key csv-key saved-rule compare-large compare-64 compare-records compare-dense compare-dense-unified compare-128",
    "Git": "dock-history dock-changes git-direct git-hunks history-keys changes-keys history history-click history-pages history-branch history-switch changes",
    "Data and writing": "data-lens data-view workspace-layout hex-open hex hex-compact dock-json json find-json small-json json-tree json-changes json-reveal table table-range table-cell paste-special paste-tree stack-trace live-log log-compare scratchpad scratch-shortcut project-style project-spelling pdf-selection pdf-folded pdf-busy macro-picker macro-workspace international spelling",
}
available = {p.name.removesuffix("-white.png") for p in root.glob("*-white.png")
             if re.fullmatch(r"[a-z0-9-]+-white\.png", p.name)
             and (root / p.name.replace("-white.png", "-slate.png")).is_file()}
known = set(" ".join(groups.values()).split())
docked = "dock-history dock-changes dock-compare dock-json"
inactive_only = {"clips-settings", "clips-picker", "warning-duplicate", "warning-long", "warning-private", "warning-detail", "prompt-keys", "matching-menu", "matching-picker", "matching-long", "matching-json", "matching-tsv", "matching-csv", "history-pages", "code-window", "code-review", "code-unified", "git-hunks", "tab-drag", "paste-tree", "path-open", "sidebar", "sidebar-scroll", "file-filter", "file-create", *docked.split()}
appearance_states = (
    "settings appearance-input fonts small-fonts theme-list editor-settings recovery-settings clips-settings clips-picker small-settings "
    "update-settings update-offline update-notice update-prompt warning warning-duplicate warning-long warning-private warning-detail prompt prompt-keys table-cell macro-workspace accessibility "
    "search-settings keyboard-shortcuts compare-spacing language-scroll operators operators-plain "
    "history history-switch history-branch history-click history-keys changes changes-keys git-hunks find-files find-navigation replace-files small-replace edit-results timeline-many timeline-blocks timeline-picker timeline-repeat timeline-remaining table table-range "
    "palette palette-shortcuts format-keys quick path-open quick-burst everywhere search-filters search-locations search-commands indentation workspace sidebar sidebar-scroll file-filter file-create "
    f"dropdown json small-json json-tree paste-special paste-tree private live-log tab-menu project-style project-spelling pdf-selection pdf-folded pdf-busy spelling {docked}"
)
if args.appearance_states:
    print(appearance_states)
    raise SystemExit
if args.states:
    print(" ".join(sorted(known - inactive_only - {"long-paths"})))
    raise SystemExit


# Logical top, bottom and right edge of the focused row in each QA window.
# The open file and keyboard cursor occupy different rows in Files and Changes.
focus_bounds = {
    "native-panes": (162, 183, 230),
    "history-keys": (146, 190, 481),
    # The full-height Changes view places a 34 pt file filter above the list.
    "changes-keys": (183 + 34, 207 + 34, 301),
}


def focus_errors(image, scale, theme, state):
    """A label alone cannot prove a visible keyboard indicator."""
    top, bottom, right = focus_bounds[state]
    accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
    def marked(x, y):
        return image.getpixel((round(x * scale), round(y * scale)))[:3] == accent
    for y in (top, bottom):
        if sum(marked(x, y) for x in range(10, right - 6)) < (right - 16) * .97:
            yield f"missing horizontal focus edge at {y}"
    for name, cols in (("left", range(2, 8)), ("right", range(right - 2, right + 2))):
        if not any(all(marked(x, y) for y in range(top + 6, bottom - 5)) for x in cols):
            yield f"missing {name} focus edge"


def file_create_errors(image, scale, theme):
    """A visible widget can still have a blank icon or a clipped focus outline."""
    if (round(image.width / scale), round(image.height / scale)) != (1180, 740):
        yield "file creation fixture needs the standard desktop viewport"
        return

    def pixel(x, y):
        return image.getpixel((round(x * scale), round(y * scale)))[:3]

    accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
    for edge in (64, 88):
        if max(sum(pixel(x, y) == accent for x in range(15, 165))
               for y in range(edge - 1, edge + 2)) < 145:
            yield f"missing filename focus edge near {edge}"
    for label, left, right, top, minimum in (
            ("file icon", 8, 26, 42, 7), ("destination", 30, 142, 42, 64),
            ("filename", 13, 102, 68, 48), ("confirm", 179, 198, 68, 6),
            ("cancel", 204, 223, 68, 6), ("empty folder", 48, 122, 150, 32)):
        paper = pixel(155, top + 8)
        visible = sum(any(max(abs(a - b) for a, b in zip(pixel(x, y), paper)) > 48
                          for y in range(top, top + 16)) for x in range(left, right))
        if visible < minimum:
            yield f"missing sidebar {label}"


def file_filter_errors(image, scale, theme):
    """The 1180 pt fixture ends with 'java' and three paths, with the first focused."""
    if round(image.width / scale) != 1180 or round(image.height / scale) != 740:
        yield "file filter fixture needs the standard desktop viewport"
        return
    accent = (8, 120, 237) if theme == "white" else (10, 132, 255)

    def pixel(x, y):
        return image.getpixel((round(x * scale), round(y * scale)))[:3]

    for label, top, bottom in (("result", 175, 196), ("filter", 42, 67)):
        for edge in (top, bottom):
            if max(sum(pixel(x, y) == accent for x in range(16, 214))
                   for y in range(edge - 1, edge + 2)) < 185:
                yield f"missing {label} focus edge near {edge}"

    paper = pixel(100, 52)
    for label, left, right, minimum in (("search icon", 12, 30, 7),
                                         ("query", 31, 61, 12),
                                         ("result count", 186, 200, 3),
                                         ("clear button", 202, 218, 6)):
        visible = sum(any(max(abs(a - b) for a, b in zip(pixel(x, y), paper)) > 48
                          for y in range(46, 64)) for x in range(left, right))
        if visible < minimum:
            yield f"missing sidebar {label}"


def composition_errors(image, scale, theme):
    """The candidate is view-local, so the buffer assertions alone cannot see it."""
    accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
    rows = []
    for y in range(round(49 * scale), round(61 * scale)):
        xs = [x for x in range(round(118 * scale), round(240 * scale))
              if image.getpixel((x, y))[:3] == accent]
        if len(xs) >= round(52 * scale):
            rows.append((y, xs))
    if len(rows) != round(scale):
        yield "missing or oversized marked-text underline"
        return
    top, xs = rows[0]
    if xs != list(range(xs[0], xs[-1] + 1)) or any(row != xs for _, row in rows):
        yield "broken or shifted marked-text underline"
        return
    # Four hiragana in the test. Check each quarter independently for ink.
    for index in range(4):
        start = xs[0] + index * len(xs) // 4
        end = xs[0] + (index + 1) * len(xs) // 4
        ink = sum((image.getpixel((x, y))[0] < 120 if theme == "white"
                   else image.getpixel((x, y))[0] > 155)
                  for x in range(start, end) for y in range(top - round(17 * scale), top))
        if ink < 8 * scale**2:
            yield f"missing marked character {index + 1}"


# Button widths in logical points, starting at the right edge. The banner
# sits below the path in a file and directly below the tabs in a review.
disk_banners = {
    "merge-alert": (137, 94, 98),
    "merge-compact": (137, 94, 98),
    "merge-compact-choice": (80, 71, 89, 93),
    "merge-compact-ready": (114, 98),
    "merge-missing": (98,),
    "disk-review": (114, 98),
    "disk-conflict": (101, 92, 110, 114),
    "merge-local": (122, 87, 98),
    "merge-stale": (122, 87, 98),
    "merge-compact-stale": (122, 87, 98),
    "merge-incomplete": (98,),
    "merge-note": (98,),
}


def disk_banner_errors(image, scale, state):
    center = 79 if state in {"merge-alert", "merge-missing", "merge-compact"} else 55
    width = round(image.width / scale)

    def samples(start, end):
        for x in range(start, end):
            for y in range(center - 7, center + 8):
                yield image.getpixel((round(x * scale), round(y * scale)))[:3]

    def has_label(pixels):
        levels = [sum(rgb) / 3 for rgb in pixels]
        low, high = min(levels), max(levels)
        return (high - low > 95
                and sum(level > low + 65 for level in levels) >= 35
                and sum(level < high - 65 for level in levels) >= 35)

    if width < 610:
        yield "review fixture requires a full-width window"
        return
    inset = 191 if state.startswith("merge-compact") else 0
    if not has_label(samples(inset + 12, inset + 110)):
        yield "missing review title"
    right = width - 10
    for index, span in enumerate(disk_banners[state]):
        # Stay clear of the decorative border and icon. Test the label
        # independently of the event callback and the native widget tree.
        pixels = list(samples(right - span + 29, right - 6))
        if not has_label(pixels):
            yield f"missing text on review action {index + 1} from the right"
        accent = sum(b - r > 100 and b - g > 55 for r, g, b in pixels)
        primary = index == 0 and state in {"merge-alert", "disk-review", "merge-compact", "merge-compact-ready", "merge-local", "merge-stale", "merge-compact-stale"}
        if (accent > len(pixels) * 0.45) != primary:
            yield "incorrect emphasis on review actions"
        right -= span + 5


def review_button_errors(image, scale, state):
    """Check actual button prominence in the review dock, in logical pixels."""
    def accent_fraction(left, top, width, height):
        count = 0
        for dy in range(height):
            for dx in range(width):
                red, green, blue = image.getpixel((
                    image.width + round((left + dx) * scale),
                    image.height + round((top + dy) * scale),
                ))[:3]
                count += blue - red > 110 and blue - green > 45
        return count / (width * height)

    # The 232-point dock is immediately above the 28-point status bar.
    # Its close/back affordance must stay secondary, and the action must
    # match the selected rows even after keyboard navigation.
    if accent_fraction(-166, -257, 120, 27) > 0.25:
        yield "close/back competes with the review action"
    highlighted = accent_fraction(-151, -56, 137, 25) > 0.5
    if highlighted != (state not in {"timeline-moved", "timeline-remaining"}):
        yield "review action emphasis does not match the selection"


def switch_errors(image, scale, theme, state):
    """Inspect enabled and disabled controls after motion settles."""
    paper = (255, 255, 255) if theme == "white" else (16, 19, 25)
    accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
    # Settings uses a 39 by 22 pt track with an 18 pt knob and 17 pt travel.
    file_settings = state in {"recovery-settings", "clips-settings"}
    left = round(image.width / 2 + 352.5 * scale)
    tracks = ([(-77.5, state == "recovery-settings"), (-31.5, False),
               (14.5, state == "clips-settings")] if file_settings
              else [(i * 62 - 161.5, i in (1, 3, 4)) for i in range(7)])
    for row, (offset, enabled) in enumerate(tracks):
        y = round(image.height / 2 + offset * scale)
        start = left - round(5 * scale)
        colors = [image.getpixel((start + i, y))[:3] for i in range(round(49 * scale))]
        track = colors[round((16 if enabled else 33) * scale)]
        span = [i for i, color in enumerate(colors) if color != paper]
        # White paper matches the knob. Only count white inside the track.
        white = [i for i in range(round(5 * scale), round(44 * scale))
                 if colors[i] == (255, 255, 255)]
        if not span or abs(span[-1] - span[0] + 1 - 39 * scale) > 2 or (track == accent) != enabled:
            yield f"switch {row + 1} has a clipped or incorrectly colored track"
        if (not white or abs(len(white) - 18 * scale) > 2
                or abs((white[0] + white[-1] + 1) / 2 - (33 if enabled else 16) * scale) > 1):
            yield f"switch {row + 1} has an incorrect knob diameter or position"
        blended = sum(color not in (paper, track, (255, 255, 255)) for color in colors)
        if blended > 8:
            yield f"switch {row + 1} has {blended} blended pixels on its center line"
        if scale == 2:
            yield from switch_contour(image, left, y, row, enabled, track, paper)


def switch_contour(image, x, y, row, enabled, track, paper):
    def sample(i, j):
        return image.getpixel((x + i, y + j))[:3]

    edge_count = 0
    for j in range(-25, 25):
        for i in range(-3, 81):
            pixel = sample(i, j)
            rim = hypot(max(0, abs(i + .5 - 39) - 17), j + .5) - 22
            knob = hypot(i + .5 - (56 if enabled else 22), j + .5) - 18
            distance = min(abs(rim), abs(knob))
            ideal = paper if rim > 0 else (track if knob > 0 else (255, 255, 255))
            if pixel != ideal and distance > 1:
                yield f"switch {row + 1} spreads beyond the one-pixel edge at {i},{j}"
                return
            if pixel not in (paper, track, (255, 255, 255)):
                edge_count += 1
            if any(abs(a - b) > 3 for a, b in zip(pixel, sample(i, -j - 1))):
                yield f"switch {row + 1} has an asymmetric curve at {i},{j}"
                return
    if edge_count < 120:
        yield f"switch {row + 1} has aliased curves"


def transfer_errors(image, scale):
    """Require distinct left and right transfer arrows for all four changes."""
    center = image.width // 2
    radius = round(8 * scale)
    centers = []
    for side in (-1, 1):
        x = center + round(side * 14 * scale)
        marks = []
        for y in range(round(110 * scale), image.height - round(50 * scale)):
            # Compare with the fill of this particular button. The center
            # of the strip can show the connector or the chrome behind it.
            background = image.getpixel((x - radius, y))[:3]
            def ink(px):
                return int(max(abs(a - b) for a, b in zip(
                    image.getpixel((px, y))[:3], background)) >= 37)
            left = sum(ink(i) for i in range(x - radius, x))
            right = sum(ink(i) for i in range(x, x + radius))
            if left + right == 0:
                continue
            if not marks or y - marks[-1][1] > 2:
                marks.append([y, y, 0, 0])
            marks[-1][1] = y
            marks[-1][2] += left
            marks[-1][3] += right
        if len(marks) != 4:
            yield f"expected four visible transfer controls on side {side}, saw {len(marks)}"
        centers.append([(a + b) / (2 * scale) for a, b, _, _ in marks])
        for first, last, left, right in marks:
            # The head has more ink than the shaft on an outward arrow.
            if (right - left) * side <= 0 or not 6 * scale <= last - first + 1 <= 12 * scale:
                yield f"clipped or reversed transfer arrow at {x}, {first}"
    # The fixture inserts a line before the middle two changes, then removes it.
    # Using the left file for both columns would otherwise pass the shape checks.
    for i, (a, b, delta) in enumerate(zip(*centers, (0, 20, 20, 0)), 1):
        if abs(b - a - delta) > 1:
            yield f"wrong target row for transfer {i}, expected offset {delta}, saw {b-a:g}"


def operator_errors(plain, enabled):
    """Verify the paired Mac fixture paints ligatures and moves no other text."""
    from PIL import ImageChops

    if plain.size != enabled.size:
        yield "font variants have different viewport geometry"
        return
    diff = ImageChops.difference(plain.convert("RGB"), enabled.convert("RGB"))
    scale = diff.width / 1180
    # The fixture starts at (75, 36), with 9 pt cells and 20 pt lines.
    # Cover both coding operators and the raised colons between digits.
    spans = {1: [(35, 2), (51, 3)], 2: [(41, 2)], 4: [(10, 2), (19, 2), (36, 2)],
             8: [(24, 2)], 9: [(13, 2)], 12: [(13, 1), (16, 1)]}
    for row, regions in spans.items():
        for column, count in regions:
            x = 75 + 9 * column
            y = 36 + 20 * (row - 1)
            box = tuple(round(v * scale) for v in (x - 1, y, x + 9 * count + 1, y + 20))
            if not diff.crop(box).getbbox():
                yield f"font substitution missing at row {row}, column {column + 1}"
            diff.paste((0, 0, 0), box)
    if diff.crop((0, round(36 * scale), diff.width, round(280 * scale))).getbbox():
        yield "unrelated text or paper changed when switching ligatures"


def dense_errors(image, scale, unified):
    """Count separated changes in the actual client, including the final edit."""
    pixels = image.load()
    left = round(image.width * 0.42)
    right = round(image.width * 0.92)
    bands = []
    bottom = image.height - round((40 if unified else 52) * scale)
    for y in range(round(118 * scale), bottom):
        r1, g1, _ = pixels[left, y][:3]
        r2, g2, _ = pixels[right, y][:3]
        # A paired edit is red on both sides. In Unified its two rows
        # form one contiguous band twice the height of a context row.
        changed = r1 - g1 >= 8
        if changed != (r2 - g2 >= 8):
            yield "changed rows do not span both samples"
            return
        state = "change" if changed else "same"
        if bands and bands[-1][0] == state:
            bands[-1][2] = y
        else:
            bands.append([state, y, y])
    if len(bands) < 12:
        yield "unchanged rows were grouped into the surrounding changes"
        return
    for kind, start, end in bands[1:-1]:
        rows = 2 if unified and kind == "change" else 1
        if not 14 <= (end - start + 1) / (scale * rows) <= 27:
            yield "inconsistent height of a changed or unchanged row"
    if unified:
        kind, start, end = bands[-1]
        if kind != "change" or not 40 <= (end - start + 1) / scale <= 48:
            yield "missing final unified edit"
        accent = (8, 120, 237) if sum(pixels[right, round(80 * scale)][:3]) > 384 else (10, 132, 255)
        if not all(pixels[round(scale), start + round((end-start)*position)][:3] == accent
                   for position in (.25, .75)):
            yield "missing selected change indicator at the end of the unified view"
    else:
        if bands[-1][0] != "change":
            yield "missing final pair of changes"
        for _, start, end in [b for b in bands if b[0] == "change"][1:-1]:
            # Both arrow icons must be painted next to each changed row.
            for direction in (-1, 1):
                center = image.width // 2 + round(14 * direction * scale)
                background = pixels[center, start][:3]
                if not any(max(abs(c - b) for c, b in zip(pixels[x, y][:3], background)) > 55
                           for x in range(center - round(6 * scale), center + round(6 * scale))
                           for y in range(start, end + 1)):
                    yield "missing transfer arrow next to a visible price"
                    return


def gutter_errors(image, scale):
    """Seven-digit numbers must have visible ink with room for a +/- marker."""
    for x in (0, (image.width + round(56 * scale)) // 2):
        def ink(column):
            for y in range(round(116 * scale), round(180 * scale)):
                rgb = image.getpixel((x + column, y))[:3]
                paper = image.getpixel((x + round(16 * scale), y))[:3]
                if max(abs(p-q) for p, q in zip(rgb, paper)) > 35:
                    return True
            return False
        edge = next((i for i in range(round(18 * scale), round(40 * scale)) if ink(i)), None)
        if edge is None or not 20 <= edge / scale <= 34:
            yield f"missing or clipped first digit in gutter at {x}"


def code_color_errors(image, scale, theme, state):
    """Look below the toolbar and inside each pane, excluding file icons."""
    if theme == "white":
        tokens = ((0, 117, 220), (0, 138, 124), (180, 89, 24), (94, 131, 105))
        changed = (255, 233, 237)
    else:
        tokens = ((117, 207, 251), (131, 226, 214), (245, 187, 134), (170, 183, 199))
        changed = (47, 37, 44)
    split = state == "code-review"
    for side in range(2 if split else 1):
        box = (100+side*610, 125, 550+side*610, 660)
        pane = image.crop(tuple(round(n*scale) for n in box)).convert("RGB")
        counts = {rgb: n for n, rgb in pane.getcolors(pane.width*pane.height)}
        for label, ink in zip(("keywords", "types", "strings", "comments"), tokens):
            if counts.get(ink, 0) < 120*scale**2:
                yield f"pane {side+1} lost {label}"
        if state != "code-window" and counts.get(changed, 0) < 2000*scale**2:
            yield f"pane {side+1} lost paired change shading"


def changed_row_errors(image, scale, theme):
    """The final, changed row must span both panes and retain its insertion caret."""
    width = image.width // 2 - round(28 * scale)
    bottom = image.height - round(36 * scale)
    # Sample blank space past the longest line on both sides.
    left = round(width * 0.84)
    right = left + image.width - width
    pixels = image.load()
    rows = []
    for y in range(bottom - round(100 * scale), bottom):
        r1, g1, _ = pixels[left, y][:3]
        r2, g2, _ = pixels[right, y][:3]
        # These fixtures end with one independent single-line edit on
        # each side. Checking only the overlap hides an oversized target.
        changed_left, changed_right = r1 - g1 >= 8, r2 - g2 >= 8
        if changed_left != changed_right:
            yield "last change includes an unrelated row in just one pane"
            return
        if changed_left:
            rows.append(y)
    if not 14 <= len(rows) / scale <= 26 or rows[-1] - rows[0] + 1 != len(rows):
        yield "last change has missing, fragmented or oversized shading"
        return
    accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
    if not any(sum(pixels[x, y][:3] == accent for y in rows) >= 10 * scale
               for x in range(image.width - width + round(100 * scale), right)):
        yield "missing caret on the changed line"


def row_focus_errors(color, state):
    """Check the active row and cell independently of what AppKit announces."""
    if state == "compare-row":
        # Order 150 is the second change, with the addition below the deletion.
        left, right, top, bottom = 3, 84, 196, 217
        deleted, inserted = color(735, top - 6), color(735, top + 6)
        if deleted[0] <= deleted[1] or inserted[1] <= inserted[0]:
            yield "focused addition lost its adjacent removal or its own shading"
    else:
        # Reverse Shift selection from Price to London, the bottom-left cell.
        left, right, top, bottom = 224, 441, 210, 236
        plain, highlight = color(189, 86), color(420, 86)
        if (plain == highlight or color(876, 86) != plain or color(33, 144) != plain
                or any(color(x, 86) != highlight for x in (554, 752))
                or any(color(33, y) != highlight for y in (169, 196, 221))):
            yield "row and column headers disagree with the selected rectangle"
        fill = color(420, 169)
        if (fill == color(420, 144)
                or any(color(x, y) != fill for x in (420, 554, 752) for y in (169, 196, 221))):
            yield "the nine selected cells do not share the selection fill"
    ink = color(left + 5, top)
    if ink[2] - ink[0] < 85 or ink[2] - ink[1] < 40:
        yield "no visible accent around the keyboard target"
        return
    for y in (top, bottom):
        if any(color(x, y) != ink for x in range(left + 1, right)):
            yield f"incomplete keyboard focus edge at y={y}"
    for x in (left, right):
        if any(color(x, y) != ink for y in range(top + 1, bottom)):
            yield f"incomplete keyboard focus edge at x={x}"


def appearance_errors(image, scale, theme, state):
    """Check backing pixels in addition to native bounds and action assertions."""
    def color(x, y):
        return image.getpixel((round(x * scale), round(y * scale)))[:3]

    light = (255, 255, 255)
    dark = (16, 19, 25)
    if state in {"warning-duplicate", "warning-private", "warning-long", "warning-detail"}:
        width = round(image.width / scale)
        height = round(image.height / scale)
        if width != 488 or not 158 <= height <= 415:
            yield f"unexpected confirmation bounds {width} by {height}"
            return
        # Confirm there is visible text beyond the duplicate filename,
        # through the long unbroken filename and on the final warning line.
        def text_in(left, right, y):
            return sum((color(x, row)[0] < 150 if theme == "white" else color(x, row)[0] > 160)
                       for row in range(y, y + 12) for x in range(left, right)) > 14

        if state == "warning-duplicate" and not text_in(160, 214, 53):
            yield "folder missing after duplicate filename"
        if state == "warning-detail":
            if not text_in(70, 280, height - 81):
                yield "missing last visible detail row"
            if sum(abs(color(463, y)[0] - color(451, y)[0]) > 40 for y in range(65, 150)) < 50:
                yield "missing vertical scrollbar"
        else:
            lines = 4 if state == "warning-long" else 1
            for i in range(lines):
                if not text_in(70, 260, 53 + i * 17):
                    yield f"filename clipped at row {i + 1}"
            if height > 240 or not text_in(70, 386, 53 + (lines + 1) * 17):
                yield "loss of edits warning missing or too far from actions"
    if state == "palette":
        # Mac fixture at 1180 x 740 logical points. Check real backing pixels
        # inside all six keycaps, independently of AppKit menu assertions.
        border = (195, 202, 213) if theme == "white" else (70, 77, 90)
        # Preview Formatting has no shortcut. Indentation is the seventh row.
        for index in (0, 1, 2, 3, 4, 6):
            y = 165 + index * 32
            if sum(color(x, y) == border for x in range(780, 829)) < 25:
                yield f"missing shortcut border on formatting row {index + 1}"
            strokes = sum(
                (color(x, row)[0] < 140 if theme == "white" else color(x, row)[0] > 140)
                for row in range(y + 3, y + 16) for x in range(791, 822)
            )
            if strokes < 12:
                yield f"empty shortcut on formatting row {index + 1}"
    if state in {"compare-row", "table-range"}:
        yield from row_focus_errors(color, state)
    if state in {"compare-prices", "compare-prices-unified", "compare-parts"}:
        # Three selected records, then an independent change. Leave .95
        # and the spaces between columns clear on both versions of each row.
        unified = state == "compare-prices-unified"
        # Both records changed. Green is reserved for one-sided entries.
        ink = (161, 57, 69) if theme == "white" else (241, 154, 164)
        for side in range(1 if unified else 2):
            first = 366 if unified else 331 + 618 * side
            top = 194 if unified else 187
            active = {top + row * (22 if unified else 20) + pixel
                      for row in range(6 if unified else 3) for pixel in (0, 1)}
            inactive = {393, 415} if unified else {308}
            expected = {first + col + pixel for col in (0, 99) for pixel in range(18)}
            # The open menu starts below the second record on the left.
            bottom = 213 if state == "compare-parts" and side == 0 else 418
            for y in range(164, bottom):
                marks = {x for x in range(first - 7, first + 122) if color(x, y) == ink}
                if marks != (expected if y in active or y in inactive else set()):
                    yield f"wrong price or quantity marks on side {side} at y={y}"
                    break
    if state in {"compare-wide", "compare-wide-unified"}:
        # Price and quantity each change two digits. Leave the shared
        # prefix, decimal part, currency and label between them unmarked.
        unified = state == "compare-wide-unified"
        # Both records changed. Green is reserved for one-sided entries.
        ink = (161, 57, 69) if theme == "white" else (241, 154, 164)
        for side in range(1 if unified else 2):
            columns = range(120, 1100) if unified else range(80 + 618 * side, 545 + 618 * side)
            rows = range(200, 290) if unified else range(260, 330)
            strokes = [(x, y) for x in columns for y in rows if color(x, y) == ink]
            first = 518 if unified else 288 + 618 * side
            painted = {x for x, _ in strokes}
            starts = sorted(x for x in painted if x - 1 not in painted)
            ends = sorted(x + 1 for x in painted if x + 1 not in painted)
            lines = 4 if unified else 2
            if (len(starts) != 2 or len({y for _, y in strokes}) != lines
                    or any(abs(x - expected) > 1 for x, expected in zip(starts, (first, first + 198)))
                    or any(not 16 <= b - a <= 20 for a, b in zip(starts, ends))
                    or len(strokes) != lines * len(painted)):
                yield f"expected separate price and quantity underlines on side {side}"
    if state in {"compare", "split", "compare-swap", "compare-input"}:
        # In wide panes the two 1:1 positions must match exactly. Moving
        # only one caret should produce different labels on the next frame.
        top, end = (36, 590) if state == "split" else (76, 562)
        positions = []
        for dx in (0, 1180 - end):
            background = color(end - 35 + dx, top + 5)
            samples = [color(x + dx, y)
                       for x in range(end - 103, end - 39) for y in range(top + 6, top + 24)]
            if sum(p != background for p in samples) < 70:
                yield "missing pane line and column"
            if any(color(x + dx, y) != background
                   for x in range(end - 39, end - 31) for y in range(top + 6, top + 24)):
                yield "pane position touches its action"
            positions.append(samples)
        different = sum(a != b for a, b in zip(*positions))
        same_carets = state in {"compare", "split"}
        if (same_carets and different) or (not same_carets and different < 60):
            yield "painted pane positions do not match the fixture carets"
        if state == "compare":
            blue = sum(color(x, y)[2] - color(x, y)[0] > 90
                       for x in range(568, 590) for y in range(46, 66))
            if blue < 35:
                yield "missing side-by-side mode icon"
    if state in {"compare-compact", "split-compact"}:
        if image.size != tuple(round(v * scale) for v in (790, 540)):
            yield "compact panes did not render at minimum width"
            return
        # Drag to the minimum, double-click, then run three sizing commands.
        # The grip returned to center, away from the last pointer position.
        chrome = color(460, 150) if state == "compare-compact" else color(390, 40)
        if color(491, 150) != chrome:
            yield "divider retained its hover after moving away from the pointer"
        # Same stem and file type. Both environment names must be painted
        # after the shared stem. Focus returns to the left pane.
        accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
        top, distance = (144, 321) if state == "compare-compact" else (36, 301)
        if ([color(249, y) == accent for y in range(top + 29, top + 33)] != [False, True, True, False]
                or any(color(249 + distance, y) == accent for y in (top + 30, top + 31))):
            yield "keyboard pane switch did not restore a single left focus indicator"
        for dx in (0, distance):
            background = color(362 + dx, top + 4)
            ink = sum(color(x + dx, y) != background
                      for x in range(346, 388) for y in range(top + 8, top + 24))
            if ink < 70:
                yield "the distinguishing folder is missing from the compact header"
        different = sum(color(x, y) != color(x + distance, y)
                        for x in range(345, 407) for y in range(top + 8, top + 24))
        if different < 95:
            yield "compact duplicate-file captions lack a distinct folder"
    if state in {"compare", "compare-swap", "compare-resize", "compare-arrows"}:
        center = {"compare-resize": 686, "compare-arrows": 700}.get(state, 590)
        background = color(center, 83)
        # Two columns of three dots. A lingering hover would tint the entire grip.
        if background != color(center - 32, 80):
            yield "resize handle retained a hover or left the header"
        for y in (86, 91, 96):
            for x in (center - 3, center + 2):
                if all(color(x + i, y + j) == background for i in (0, 1) for j in (0, 1)):
                    yield f"missing dot at {x}, {y} in the Compare grip"
    if state == "compare-swap":
        # The two panes share a filename. Check the painted folder suffixes
        # and the single 2 pt focus indicator after swapping, in both themes.
        accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
        if ([color(55, y) == accent for y in range(105, 109)] != [False, True, True, False]
                or any(color(667, y) == accent for y in (106, 107))):
            yield "active underline did not follow the swapped file"
        different = sum(color(x, y) != color(x + 618, y)
                        for x in range(165, 236) for y in range(82, 102))
        if different < 90:
            yield "two same-name files have indistinguishable pane headers"
    if state in {"fonts", "small-fonts", "language-scroll"}:
        # The first two fixtures start at row zero. The syntax chooser has
        # moved to row 15 and the thumb must be below its initial position.
        x, start, end = {"fonts": (999, 212, 240), "small-fonts": (752, 158, 186),
                         "language-scroll": (888, 195, 295)}[state]
        paper = light if theme == "white" else dark
        visible = sum(max(abs(a - b) for a, b in zip(color(x, y), paper)) > 35
                      for y in range(start, end))
        if visible < 17:
            yield f"scroll thumb is missing or too small ({visible} pt)"
    if state in {"settings", "appearance-input"}:
        if [color(x, 233) for x in (543, 663, 724, 891)] != [light, dark, light, dark]:
            yield "incorrect system, light or dark preview"
        # Text must remain visible in both lines of the live sample.
        paper = light if theme == "white" else dark
        rows = [any(max(abs(a-b) for a, b in zip(color(x, y), paper)) > 60
                    for x in range(790, 966)) for y in range(363, 457)]
        if sum(rows) < 14:
            yield "missing live code sample"
    if state in {"dropdown", "tab-menu"} and image.width / scale == 1180:
        # Unattended captures render the menu in the inert client. Confirm
        # that each label has pixels over its own row, including the last one.
        x, y, rows = (10, 76, 2) if state == "dropdown" else (44, 31, 11)
        for index in range(rows):
            center = y + 19 + index * 28
            bg = color(x + 10, center)
            ink = sum(max(abs(a-b) for a,b in zip(color(i,j), bg)) > 55
                      for j in range(center-7, center+7) for i in range(x+35, x+113))
            if ink < 16:
                yield f"blank menu row {index + 1}"
    if state == "theme-list":
        if [color(746, y) for y in (220, 252, 316)] != [light, dark, (0, 0, 0)]:
            yield "incorrect light, dark or high contrast samples"


def native_cases(input_only, appearance_only):
    # These flows produce assertions and timings instead of a window image.
    checks = {
        "styled": "PASS styled typing through reparse",
        "cursor-steps": "PASS Unicode column movement, 160 mixed edits, undo, redo, 4 MiB line",
        "native-typing": "PASS AppKit queue through editor flush",
        "native-typing-ligatures": "PASS AppKit queue through editor flush",
        "wheel": "PASS queued scroll stays in original tab",
        "native-editing": "PASS EditorConfig open, independent step and width, scroll, bookmarks and clean state",
        "compare-motion": "PASS asymmetric Compare scrolling, change tracking and reversal",
        "full-edit": "PASS 64 MiB paged open, full edit, undo, redo and byte-exact save",
        "edit-128": "PASS 128 MiB paged open, full edit, undo, redo and byte-exact save",
    }
    states = known - inactive_only
    if input_only:
        states = {"matching-menu", "matching-picker", "matching-long", "matching-json", "matching-tsv", "matching-csv",
                  "code-window", "code-review", "code-unified", "compare", "compare-wide", "compare-wide-unified", "compare-prices", "compare-prices-unified", "compare-parts", "compare-compact", "split-compact", "find-json", "find-compare", "find-unified", "compare-row", "split", "split-input", "compare-input", "compare-swap", "compare-resize", "compare-key", "csv-key",
                  "saved-rule", "compare-hit", "compare-scroll", "compare-transfer",
                  "compare-saved", "compare-large", "compare-64", "compare-records", "compare-dense", "compare-dense-unified", "compare-128",
                  "editor", "navigation", "multi-move", "multi-log", "page-preview", "page-find", "page-find-small", "find-tail", "find-edge", "find-split", "hex-open", "hex", "hex-compact", "folding", "compare-arrows", "compare-click", "history-click",
                  "keyboard-shortcuts", "editor-settings", "tab-switch", "tab-overflow", "tab-motion", "tab-drag",
                  "merge-compact", "merge-compact-choice", "merge-compact-ready", "merge-compact-stale",
                  "merge-alert", "merge-missing", "merge-note", "disk-review", "disk-conflict", "merge-incomplete",
                  "merge-stale", "merge-local", "merge-restart", "merge-apply"}
        checks = {key: checks[key] for key in ("cursor-steps", "styled", "full-edit", "edit-128", "compare-motion")}
        for state in ("find-dense", "find-volume"):
            checks[state] = "PASS dense and scattered Replace All, concurrent edit, line counts, Undo and Redo"
        checks["merge-large"] = "PASS merge-large conflict navigation, per-section resolution, undo, apply to tab only, undo, redo and explicit save"
        checks["find-flow"] = "PASS large Find cancellation, UTF-8, regex, stale replace, no-op and undo"
        checks["json-workflow"] = "PASS JSON input and output exports, snapshot isolation and clean state"
        checks["plain-scroll"] = "PASS 31 scroll paints matched independent full redraws"
        checks["trackpad"] = "PASS fractional scroll, mixed axes, tab switch and linked Compare reversal"
        checks["quit-session"] = "PASS Quit yielded, kept later typing and saved the latest session before exit"
        checks["indexed-tabs"] = "PASS large tab switches kept viewport, selection, undo, redo and detached edits"
        for state in ("compare-order", "compare-fields", "compare-shift", "compare-import", "compare-rewrite"):
            checks[state] = f"PASS {state} both pointer transfers changed only the intended price and Undo restored both inputs"
        checks["compare-copy"] = "PASS Compare yielded, restarted an edited UTF-8 prefix, blocked stale transfers and swapped current inputs"
        checks["page-compare-max"] = "PASS two paged 128 MiB inputs, last price, both transfers and both undos"
        checks["page-compare"] = "PASS Compare source picker, two paged files and a single difference after 33 MiB"
        checks["reload-flow"] = "PASS open Compare followed a reloaded source, removed stale differences and edited the current buffer"
        checks["save-workflow"] = "PASS Save As, pending close, queued history, private export and scratchpad return"
        checks["checkpoint-timing"] = "PASS 64 MiB recovery, mid-copy edits, bookmarks and private tab exclusion"
        for state, background in (("page-caret", "false"), ("page-tab", "true")):
            checks[state] = ("PASS page draft and 33 MiB editor retained BOM/CRLF offsets, "
                             f"selection, caret, and undo. Background {background}")
    if appearance_only:
        states = set(appearance_states.split())
        checks = {}
    return states, checks


def verify_comparison_reads(state, log, text, errors):
    """Count bytes accepted into the snapshot, including interrupted opens."""
    samples = re.findall(
        r"Compare snapshot (open|refresh), (\d+) bytes, (\d+) turns, longest UI ([\d.]+) ms, elapsed ([\d.]+) ms",
        text)
    window = 256 * 1024
    stride = window - 4096 - 128
    maximum = 128 << 20
    if state == "compare-copy":
        size = window - 1 + len("東京 हिन्दी\n".encode()) + (8 << 20)
        # The first copy is interrupted at a turn boundary. The next refresh
        # follows 33 edits, which exceeds the 32-entry journal. Both swaps
        # reuse complete inputs and single-block changes have bounded sizes.
        block = range(1, window + 1)
        expected = [range(2*size + 1, 2*size + 24*window + 1), size, 0, block, 0] + [block]*4
    elif state == "page-compare-max":
        expected = [2 * maximum] + [maximum % stride] * 4
        # Only this fixture uses 4,194,304 fixed-width price records.
        # Count immutable text payload once per shared block. Native buffer
        # storage, allocator overhead and QA images are separate measurements.
        storage = re.findall(r"Compare snapshots (\d+) stored bytes in (\d+) blocks", text)
        if len(storage) != 1 or not (0 < int(storage[0][0]) <= maximum // 2 and int(storage[0][1]) > 0):
            errors.append(f"{log.name} missing or excessive fixed-record snapshot storage")
        if "Compare memory check without bitmap captures" in text:
            errors.append(f"{log.name} memory-only run cannot replace the visual check")
    elif state.startswith("compare-dense"):
        expected = [32 << 20] + [(16 << 20) % stride] * 4 + [19]
    elif state == "compare-128":
        expected = [2 * maximum, 0, 2 * (maximum % stride)]
    else:
        expected = [(30 if state == "compare-large" else 128) << 20, 19]
    if [s[0] for s in samples] != ["open"] + ["refresh"] * (len(expected) - 1):
        errors.append(f"{log.name} unexpected Compare snapshot sequence")
        return
    for i, (sample, goal) in enumerate(zip(samples, expected)):
        size, turns = int(sample[1]), int(sample[2])
        if size not in (goal if isinstance(goal, range) else (goal,)):
            errors.append(f"{log.name} snapshot {i} copied {size} bytes, expected {goal}")
        if turns < 1 or size > turns * 24 * window:
            errors.append(f"{log.name} snapshot {i} exceeded the copy budget over {turns} turns")


def verify_native(binary, input_only=False, appearance_only=False):
    from PIL import Image, ImageStat

    errors = []
    built = binary.stat().st_mtime_ns
    states, checks = native_cases(input_only, appearance_only)
    for state in sorted(states | checks.keys()):
        for theme in ("white", "slate"):
            log = root / f"{state}-{theme}.log"
            if log.is_file() and "panicked at" in log.read_text():
                errors.append(f"{log.name} recorded a panic during the run")
    for state, outcome in checks.items():
        for theme in ("white", "slate"):
            log = root / f"{state}-{theme}.log"
            required = [outcome]
            if state == "merge-large":
                required.extend((
                    "PASS source edit interrupted review capture",
                    "PASS editing the review cancelled Apply without losing either version",
                    "PASS merge preserved source caret, backward selection and bookmarks",
                    "PASS adjacent typing stayed separate from Apply",
                    "PASS deletion at EOF, empty tab, consecutive reviews and discarded redo",
                ))
                contents = log.read_text() if log.is_file() else ""
                lengths = re.findall(r"Large review (\d+) bytes", contents)
                turns = [int(n) for n in re.findall(r"Review copy turns (\d+)", contents)]
                if not lengths or not 31 << 20 <= int(lengths[-1]) <= 32 << 20 or len(turns) < 2 or min(turns) <= 1:
                    errors.append(f"{log.name} missing large review or multi-turn capture")
            if input_only and state == "cursor-steps":
                required.append("PASS multilingual jumps and bookmark shifts across edits")
                required.append("PASS joined text, flag runs, navigation, deletion, Undo and rectangular cursors")
                required.append("PASS multi-cursor motion revealed 96 of 192 folds")
                required.append("PASS multi-cursor direction, joined selections, preferred columns, primary focus and read-only guard")
                required.append("PASS UTF-8 caret round trips and reload clamps across block boundaries")
            if state == "page-tab":
                required.append("PASS inactive paged Compare left the current tab and focus alone")
            if state == "reload-flow":
                required.extend(["PASS reload rejected stale edits and closed tabs, kept Unicode caret, selection, viewport, split and focus, refreshed disk alert",
                                 "PASS reload checked tab identity, privacy, format, revision and edit snapshots",
                                 "PASS initial comparison retried edits made during worker preparation",
                                 "PASS late comparison opened in a background tab without moving focus"])
            if state == "save-workflow":
                required.append("PASS Workspace change during quit and paused history")
            if state == "checkpoint-timing":
                required.append("PASS journal overflow refresh and current pin state")
            if state == "json-workflow":
                required.append("PASS JSON conjunct selection, input Undo and read-only output")
                required.append("PASS JSON grip drag on both axes, active output resize and independent layouts")
                required.extend(["PASS opt-in JSON recovery, malformed input, output focus, caret, independent draft and opt-out",
                                 "PASS JSON tree input filter, cancellation and UTF-8 output selection",
                                 "PASS JSON pane focus, accessible labels, cursor status, validation, undo, redo and dirty tab",
                                 "PASS JSON metrics, asynchronous preview, stale output suppression, minify and source isolation"])
            if state in {"find-dense", "find-volume"}:
                required.extend(["PASS dense navigation reached the final two rows and wrapped",
                                 "PASS mapped caret, scroll range and typing after Undo",
                                 "PASS inactive, invisible window", "Concurrent edit ",
                                 "Undo step 6 ", "Redo step 6 ",
                                 "192 bytes in 32 runs" if state == "find-dense" else "768 bytes in 128 runs"])
            if state == "find-flow":
                required.extend(["PASS distant Enter, Tab, Shift+Tab, pairing and line counts",
                                 "14 bytes in 2 runs", "PASS distant cursors, undo and redo",
                                 "PASS sparse edits, branch, bookmarks and concurrent save"])
            if state == "indexed-tabs":
                required.extend(["PASS wrapped scroll beyond hard breaks",
                                 "PASS bulk edit invalidation, wrapped range, row height and undo",
                                 "PASS inactive, invisible window"])
            if state == "compare-copy":
                required.extend(["PASS segmented transfers and undo in both directions",
                                 "Compare snapshot refresh, 0 bytes,", "Compare worker", "Compare install UI",
                                 "PASS duplicate Compare coalesced and obsolete swap rejected"])
            if input_only and state == "page-compare-max":
                required.extend(["PASS inactive, invisible window", "Peak RSS at paged transfers",
                                 "Physical footprint at paged comparison", "Paged picker to first 128 MiB comparison"])
            if input_only and state in {"compare-order", "compare-fields"}:
                required.append("PASS swapped keyed comparison retained the exact price and independent viewports")
            if input_only and state == "compare-order":
                required.append("PASS scrolled keyed file independently, selected the visible price, copied and undid it")
            if input_only and state == "compare-rewrite":
                required.append("PASS single shared row kept the price separate in Unified and Next reached it")
            if input_only and state == "compare-import":
                required.append("PASS 25300 imported rows, aligned price in Unified and Next reached the second change")
                required.append("PASS stale bulk copy rejected, updated import transferred, deleted and undone in both panes")
            if input_only and state == "plain-scroll" and log.is_file():
                scales = re.findall(r"PASS ([12])x text paint step (\d+), (\d+) pt, fast (true|false)", log.read_text())
                expected = [(str(i), str(i + 10 if i <= 20 else 15),
                             "true" if i <= 20 or i in (22, 25, 30) else "false") for i in range(31)]
                if [entry[1:] for entry in scales] != expected:
                    errors.append(f"{log.name} did not verify all font sizes and fallbacks")
            if input_only and state == "trackpad":
                required.append("PASS Next and Previous through a one-sided jump at EOF")
            if input_only and state == "compare-motion":
                required.extend(["PASS inactive, invisible window", "Compare scroll through client image:"])
                if log.is_file() and log.read_text().count("PASS linked Compare scrolling matches full repaint") != 3:
                    errors.append(f"{log.name} did not verify all three repaints")
            if state in {"trackpad", "plain-scroll", "json-workflow", "find-flow", "page-compare", "reload-flow", "compare-copy", "compare-order", "compare-fields", "compare-shift", "compare-import", "compare-rewrite"}:
                required.append("PASS inactive, invisible window")
            if state in {"full-edit", "edit-128"}:
                required.append("PASS saved requested revision and retained the newer dirty edit")
                if input_only:
                    required.extend(["Full edit observed after", "Peak RSS at full edit"])
            if state in {"page-caret", "page-tab"}:
                required.append("PASS byte-exact 33 MiB UTF-8 BOM and CRLF save")
                required.append("PASS growing the imported buffer, multilingual paste, undo and redo")
            if (not log.is_file() or log.stat().st_mtime_ns < built
                    or any(marker not in log.read_text() for marker in required)):
                errors.append(f"{log.name} is missing, stale or incomplete")
            elif state in {"page-compare-max", "compare-copy"}:
                verify_comparison_reads(state, log, log.read_text(), errors)
    checked_frames = {
        "find-files": ("PASS folder count, query and full preview row fit",
                       "PASS source highlights cover every folder match"),
        "find-tail": "PASS millionth match, narrow count, Replace One, Undo, distant caret and wrap",
        **{name: ("PASS editable Find reveals complete matches at both edges, across resize, wrap and Escape",
                  "PASS separate folder query, full preview row, Replace One and Undo",
                  "PASS first and second wrapped selection stay clear of Find",
                  "PASS stationary navigation buttons during reveal and after resize")
           for name in ("find-edge", "find-split")},
        "hex-open": "PASS Binary open offers Cancel, Hex Viewer and Latin-1 retry and preserves the draft",
        **{name: ("PASS Hex paired hit targets, Shift selection, accessible focus, forward and reverse cross-block search",
                  "PASS Hex pending scroll matches full repaint",
                  "PASS Hex last row matches full repaint",
                  "PASS Hex fractional scroll matches full repaint",
                  "PASS Hex retained rows during cache miss, fractional motion and reversal",
                  "PASS Hex final UTF-8 bytes, last jump wins, missing, cancel, report, stale read, reload and close")
           for name in ("hex", "hex-compact")},
        "find-json": "PASS JSON Find switches panes, survives resize and protects output",
        "find-compare": "PASS Compare Find side by side navigation, replacement guard and focus",
        "find-unified": ("PASS Compare Find unified navigation, replacement guard and focus",
                         "PASS Unified row focus, change labels and status after Find, arrows, Home and End"),
        "compare-row": "PASS Unified row focus, change labels and status after Find, arrows, Home and End",
        **{name: ("PASS 129 MiB paged Find, millionth match, rapid reversal, CRLF offsets, page boundary and Escape",
                  "PASS paged Find client and layout at 1180 x 740 and 790 x 540",
                  "PASS top-row order remains visible under Find at standard and compact widths",
                  "PASS bottom-row order remains visible after page jump",
                  "PASS Go to Byte showed the caret and preserved Find on cancel and invalid input",
                  "PASS grouped offset selected the requested CRLF record")
           for name in ("page-find", "page-find-small")},
        "page-preview": ("PASS 129 MiB page count, line endings and Edit Page action",
                         "PASS rapid page turns kept one read"),
        "appearance-input": ("PASS font list thumb and full-row reveal in both directions",
                             "PASS pointer font filtering, Cancel, apply, focus return"),
        "theme-list": "PASS font list thumb and full-row reveal in both directions",
        "compare-spacing": "PASS Compare font, size, line height and arrow alignment",
        **{name: "PASS folder count, query and full preview row fit"
           for name in ("replace-files", "small-replace")},
        "small-settings": "PASS search focuses visible Minimap without toggling it",
        "search-settings": "PASS search focuses visible Word wrap without toggling it",
        "keyboard-shortcuts": "PASS shortcut list follows its controls",
        "clips-settings": "PASS clipboard preference, window-only state and Settings focus",
        "clips-picker": "PASS history opt-in, stale targets, private exclusion, clear, multiple carets and independent Undo",
        "recovery-settings": "PASS JSON recovery preference and search",
        "warning": "PASS save, discard and cancel",
        "warning-duplicate": ("PASS folder-qualified save, wrapped detail, reverse Tab and Cancel",
                              "PASS batch close retained the distinguishing project path and second edit"),
        "warning-long": "PASS folder-qualified save, wrapped detail, reverse Tab and Cancel",
        "warning-private": ("PASS modal keyboard, AppKit labels, safe dismissal and focus warning-private",
                            "PASS private prompt exposed neither field text nor selection"),
        "warning-detail": "PASS modal keyboard, AppKit labels, safe dismissal and focus warning-detail",
        "prompt-keys": "PASS modal keyboard, AppKit labels, safe dismissal and focus prompt-keys",
        "prompt": "PASS themed text prompt renders, accepts edited input, and cancels",
        "macro-workspace": ("PASS saved named edits via prompt, assigned key and loaded from disk",
                            "PASS named workspace split and record, undo, replay on active text"),
        "update-settings": "PASS update preference",
        "update-offline": "PASS update preference",
        "update-notice": "PASS quiet update and opt-out",
        "update-prompt": "PASS update actions and Later",
        "table-cell": "PASS multiline field, quoting, layout, undo, redo and cancel",
        "operators": "PASS font switch preserved caret, revision and operator line width",
        "operators-plain": "PASS font switch preserved caret, revision and operator line width",
        "history-keys": "PASS keyboard history preview, commit activation, files, diff and query",
        "changes-keys": "PASS keyboard working tree, diff and message without staging",
        "native-panes": (
            "PASS AppKit F6 and Shift-F6, split selections, folder navigation, Escape and Enter",
            "PASS file action menu and Settings returned keyboard focus to CargoService.java",
        ),
        "native-keys": "PASS Command-P, type index, Return opened index.jsp with editor focus",
        "native-menu": ("PASS native Quick Open menu matches ⌘B", "PASS native Quick Open menu matches ⌘P"),
        "native-text": "PASS AppKit Backspace, Left, Delete and Undo preserve joined emoji and Indic conjuncts",
        "native-select": ("PASS Shift+arrows extend, contract, cross anchor and preserve full graphemes",
                          "PASS bare arrows collapse either selection direction at whole graphemes"),
        "native-ime-fold": ("PASS folded input cancellation, review, commit and Undo",
                            "PASS folded edit guidance cleared on commit"),
        "native-ime": "PASS AppKit marked Japanese and Korean text, replacement, cancellation, commit, Undo and Redo",
        "native-ime-compare": ("PASS Compare composition isolation, both pane edits, Undo caret, selection collapse and rediff",
                               "PASS Compare independent tab stops, Shift+Tab and Undo"),
        "native-ime-multi": "PASS one committed conversion at three cursors, single Undo and Redo",
        "native-multiple": "PASS vertical cursors, Backspace and Undo for emoji, conjuncts and flags",
        "git-hunks": ("PASS whole-file staging and unstaging toggled Stage All and Commit",
                      "PASS Shift+Return staged and unstaged the first hunk only",
                      "PASS inline second hunk stage and unstage, other hunk and working file intact",
                      "PASS collapsed and reopened unstaged group without hiding the patch or enabling stale actions"),
        "history-branch": "PASS changed history branch and loaded its commit and patch",
        "history-switch": "PASS commit and diff switch together, with the editor hidden",
        "history-click": ("PASS native pointer selected second history row and loaded its patch",
                          "PASS history changed files collapse and reopen, selected patch preserved"),
        "split-input": ("PASS pane-specific input, stale event rejection and one-step multi-cursor Undo",
                        "PASS closing either pane keeps both edited documents",
                        "PASS both split carets and horizontal and vertical scroll survive close and reopen"),
        "compare-resize": ("PASS both header positions followed focus, swapping and return from Unified",
                           "PASS drag kept both scroll axes and pane width followed the swapped file through Unified",
                           "PASS Compare swap preserved the source, caret, selection, scroll and copy target"),
        "compare-swap": ("PASS both header positions followed focus, swapping and return from Unified",
                         "PASS Compare swap preserved the source, caret, selection, scroll and copy target",
                         "PASS Compare pane focus and Unified swap retained the selected source line"),
        "indentation": ("PASS multiple carets, half stops, hard tabs and exact Undo",
                        "PASS tab width picker, project refresh, stale choice, selection and search focus"),
        "code-window": ("PASS selection, Unicode edit and Undo at line 330003",
                        "PASS restored code matches full repaint", "40 large code scrolls to flush"),
        "code-review": "PASS large code comparison matches full repaint",
        "code-unified": "PASS large code comparison matches full repaint",
        "compare-input": ("PASS Compare converted two partial stops to a tab and back",
                          "PASS interleaved edits, paired delimiters, separate tab stops, targeted Undo and Save",
                          "PASS Compare typing with 100 extra tabs, both dirty indicators and live positions",
                          "Compare input 80 buffer edits, p95 through update"),
        "format-keys": ("PASS formatting scope and one-step undo", "PASS key conflict, remap and reset"),
        "compare-prices": ("PASS 10000 orders in 1667 blocks", "Price scrolling through flush:",
                           "PASS 40 partial price scrolls, counter reversal and concurrent font layout",
                           "PASS shorter price counter matches full repaint",
                           "PASS concurrent font and price scroll matches full repaint",
                           "Price scrolls through flush over 8.33 ms:", "Price scrolling through client image:"),
        "compare-prices-unified": "PASS 10000 orders in 1667 blocks",
        "compare-parts": ("Selected Copy Underlined Text to Left from the inactive menu",
                          "Selected Copy Underlined Text to Right from the inactive menu",
                          "PASS menu rendered inside inactive client without a grab at 335/213",
                          "PASS isolated price and quantity transfers, Undo both ways and stale action rejection"),
        "compare-wide": ("PASS independent horizontal wheels",
                         "PASS wide prices and short headings visible after navigation"),
        "compare-wide-unified": ("PASS first wide change visible on opening",
                                 "PASS wide prices and short headings visible after navigation"),
        "compare-compact": ("PASS Compare remap, field focus, copy, undo and reset",
                            "PASS compact panes, next and previous keyboard actions and focus return",
                            "PASS grip drag, minimum width, double-click, keyboard sizing and reduced motion", "PASS remapped pane command, menu and palette"),
        "split-compact": ("PASS compact panes, next and previous keyboard actions and focus return",
                          "PASS grip drag, minimum width, double-click, keyboard sizing and reduced motion", "PASS remapped pane command, menu and palette"),
        "matching-menu": "PASS menu rendered inside inactive client without a grab",
        "matching-picker": ("Selected Suggest matching keys…", "PASS canceled worker, menu dispatch, ranked coverage, no implicit exclusions"),
        **{state: ("Selected Suggest matching keys…", "PASS canceled worker, menu dispatch, ranked coverage, no implicit exclusions",
                   "PASS both complete prices on screen after step 3", "PASS both complete prices on screen after step 7",
                   "PASS one changed price, both directions and both undos across 10000 reordered records")
           for state in ("matching-json", "matching-tsv", "matching-csv", "matching-long")},
        "compare-key": "PASS keyed refresh preserved the active caret",
        "csv-key": "PASS keyed refresh preserved the active caret",
        "compare-arrows": ("PASS AppKit left and right arrows, rediff and Undo in both panes",
                           "PASS both transfers landed in the correct file after resizing"),
        "compare-click": ("PASS pointer selection across both diff panes",
                          "PASS Compare navigation from unchanged rows and adaptive toolbar"),
        "compare-transfer": ("PASS stale transfers rejected and Undo follows copy destination",
                             "PASS Shift+F7/F8 resolution and context menu transfer directions",
                             "PASS both transfer directions, dirty flags, disk protection and undo",
                             "PASS final styles after rediff"),
        "compare-hit": "PASS mapping rendered coordinates to changes in both panes",
        "compare-scroll": "PASS horizontal comparison scroll, Unified, and return to Side by side",
        "compare-saved": "PASS isolated read-only reference",
        "saved-rule": "PASS applied named comparison rule",
        "compare-large": "PASS compare-large, direct pane edits, rediff and independent saves",
        "compare-64": ("PASS all four transfer ranges cover exactly their edited rows",
                       "PASS compare-64, direct pane edits, rediff and independent saves"),
        "compare-records": ("PASS moved record and changed price at exact rows in both views",
                            "PASS compare-records, direct pane edits, rediff and independent saves"),
        **{name: (
              "PASS 262144 independent prices, unified mapping, both transfers and undo",
              "PASS all large counter labels fit their controls",
              "PASS Unified keeps the selected change during navigation and scroll",
              f"PASS {name}, direct pane edits, rediff and independent saves",
              *(("PASS 786434 unified rows, fractional wheel and first/last navigation",
                 "Dense Unified navigation through client bitmap") if name.endswith("unified") else ()),
            ) for name in ("compare-dense", "compare-dense-unified")},
        "compare-128": ("PASS suspended diff when one byte over limit, requested undo",
                        "PASS all four transfer ranges cover exactly their edited rows",
                        "PASS compare-128, direct pane edits, rediff and independent saves"),
        "window-cycle": "PASS editor visible and cursor preserved after iconize/show",
        "search-locations": ("PASS 16 MiB live UTF-8 draft", "PASS Search Everywhere exact ranges"),
        "paste-tree": ("PASS native Paste Special… menu matches ⇧⌘V",
                       "PASS clipboard JSON escape, filtered Return, typed number, quoted UTF-8, one Undo and moved caret",
                       "PASS JSON key and value columns, value search and selection"),
        "path-open": "PASS scoped file results, activation, global reset, path shortcut, dirty tab, focus and folder menu",
        "quick-burst": "PASS 100k files, rapid queries and Return select the latest result only",
        "batch-roundtrip": "PASS real find, sheet, review, apply and undo on two source files",
        "private": "PASS private tab excluded from recovery",
        "long-paths": "PASS project tree and search result horizontal scrolling",
        "native-settings": "PASS Settings accessibility toggle label includes the new state",
        "accessibility": "PASS Find, Replace and command palette selection accessibility",
        "compare": "PASS AppKit followed the focused Compare side and source text",
        "spelling": "PASS macOS spelling and emoji offset",
        "project-spelling": "PASS project dictionary first and filter preserved",
        "pdf-busy": ("PASS export snapshot kept unsaved edits and produced a PDF", "PDF export returned to editor"),
        "pdf-folded": ("PASS export snapshot kept unsaved edits and produced a PDF",
                       "PASS nested and trailing folded selections, paste review, retry and Undo"),
        "pdf-selection": "PASS export snapshot kept unsaved edits and produced a PDF",
        "project-style": "PASS EditorConfig rejected stale results and formatted current unsaved text in a new draft",
        "find-navigation": ("PASS focused Find handlers, group navigation, exact jump and editor focus"
                            if appearance_only else "PASS AppKit find list navigation and jump"),
        **{state: "PASS repeated blocks, current and recorded lines, accessible context, two partial restores and automatic refresh"
           for state in ("timeline-repeat","timeline-remaining")},
        "timeline-many": "PASS timeline End and single selection in 10000 changes",
        "timeline-picker": "PASS timeline picker, file filters, accessibility, reopen and cancellation",
        "timeline-blocks": "PASS reopened multiline batch with independently selectable blocks",
        "timeline-moved": "PASS AppKit review navigation, Space, file focus and Return",
        "folding": "PASS AppKit gutter clicks expanded and collapsed the visible block",
        "native-popup": "PASS AppKit Down, Return, JSON prefix navigation, Escape and focus restoration",
        "multi-move": "PASS six reversed selections with visible heads on the left",
        "multi-log": "PASS six reversed warning selections",
        "navigation": "PASS location controls, bracket shortcuts, focus, dirty document and closed tab history",
        "tab-drag": ("PASS native tab drag held across both edges, reversed, cancelled, respected pins and closed the intended file",
                     "PASS background tab moved to the end without losing the active dirty document"),
        "tab-switch": "PASS Switch Tab button, shortcut, wrap, private path exclusion, folder matches and focus return",
        "tab-overflow": ("PASS tab gesture, clipped hit targets, precise reversal and reveal",
                         "PASS measured filenames and stable close after editing and undo",
                         "PASS horizontal tab offset, grave and tilde wraparound, single row flush with editor"),
        **{name: "PASS compact review title and actions fit"
           for name in ("merge-compact", "merge-compact-choice", "merge-compact-ready")},
        "merge-note": "PASS review of an autosaved note is copy-only",
        **{name: (f"PASS {name} rejected stale apply and kept all edits",
                  "PASS New Review used current versions and retained the previous draft")
           for name in ("merge-local", "merge-stale")},
        "merge-compact-stale": ("PASS compact review title and actions fit",
                                "PASS merge-compact-stale rejected stale apply and kept all edits",
                                "PASS New Review used current versions and retained the previous draft"),
        **{name: f"PASS {name} conflict navigation, per-section resolution, undo, apply to tab only, undo, redo and explicit save"
           for name in ("merge-apply", "merge-restart")},
        "tab-motion": "PASS tab motion, interrupted reorder, repeated close, aligned targets and reduced motion",
        "split": ("PASS split drag limits, interrupted recenter and theme switch",
                  "PASS active Java and inactive SQL both received syntax highlighting"),
    }
    if appearance_only:
        checked_frames.update({
            **{state: (f"PASS {state} and folder preview at minimum size",
                       "PASS compact Git list has 2 complete rows")
               if state in {"dock-history", "dock-changes"} else
               f"PASS {state} and folder preview at minimum size" for state in docked.split()},
            "small-json": "PASS narrow JSON toolbar keeps Copy Output available",
            "dropdown": "PASS menu rendered inside inactive client without a grab",
            "tab-menu": "PASS menu rendered inside inactive client without a grab",
            "file-create": ("PASS new folder focused, empty folders visible, invalid path and Escape made no changes",
                            "PASS collision retained name and bytes, retry opened the indexed file",
                            "PASS file name conflict matches full repaint",
                            "PASS compact file creation matches full repaint",
                            "PASS naming survives narrow and full width with focus",
                            "PASS inline file creation matches full repaint",
                            "PASS file and folder menus, keyboard create and click create"),
            "file-filter": ("PASS sidebar filter focus, closed folders, clear, scroll and independent Find",
                            "PASS latest queued query and keyboard navigation opened the correct files",
                            "PASS folder switch cancelled stale Return and delayed index opened the new match",
                            "PASS filtered file tree matches full repaint",
                            "PASS empty file filter matches full repaint"),
            "sidebar-scroll": ("PASS both track drags, retained position and closed folders, then pinned file reveal",
                               "PASS vertical file scroll matches full repaint",
                               "PASS horizontal file scroll matches full repaint",
                               "PASS refresh and reduced-motion layout with JSON Tools",
                               "PASS separate folder and tool searches, JSON and Compare at minimum height, retained query and focus",
                               "PASS compact resize keeps the focused folder search",
                               "PASS first frame after leaving Compare retains Java highlighting"),
            "sidebar": ("PASS sidebar drag, narrow window clamp, restore, double-click fit and menu reset",
                        "PASS folder menu scopes Find and Replace, retains text and clears previous Apply",
                        "PASS menu rendered inside inactive client without a grab"),
            "private": "PASS private tab excluded from recovery",
            "edit-results": "PASS editable results and review before writes",
            "table-range": "PASS table range focuses London",
            "table": ("PASS table source, edit, undo, redo",
                      "PASS Table keyboard range, Tab, far scroll, accessible value, stale source and shrink"),
        })
    indicators = {}
    for state in sorted(states):
        sizes = set()
        for theme in ("white", "slate"):
            name = f"{state}-{theme}"
            png = root / (name + ".png")
            log = root / (name + ".log")
            if not png.is_file() or not log.is_file():
                errors.append(f"{name} is missing its image or log")
                continue
            if not built <= log.stat().st_mtime_ns <= png.stat().st_mtime_ns:
                errors.append(f"{name} predates the executable or its most recent test")
            log_text = log.read_text()
            if state in {"pdf-selection", "pdf-folded", "pdf-busy"}:
                pdf = root / (name + ".pdf")
                if not pdf.is_file() or not built <= pdf.stat().st_mtime_ns <= log.stat().st_mtime_ns:
                    errors.append(f"{name} missing or stale exported selection")
            if state == "split-compact" and log_text.count("PASS split bracket focus matches full repaint") != 3:
                errors.append(f"{name} did not verify both pane switches and initial focus")
            if state == "compare-prices" and log_text.count("PASS price rows matches full repaint") != 2:
                errors.append(f"{name} did not verify both scroll repaints")
            if (input_only or appearance_only) and "PASS inactive, invisible window" not in log_text:
                errors.append(f"{name} missing background isolation check")
            if state in {"compare-large", "compare-64", "compare-records", "compare-dense", "compare-dense-unified", "compare-128"}:
                if input_only:
                    for title in ("original.txt", "modified.txt"):
                        if f"PASS native import shares original allocation for {title}" not in log_text:
                            errors.append(f"{name} missing native import for {title}")
                for stage in ("fixture", "ready", "refreshed"):
                    for metric in ("Resident", "Peak RSS", "Physical footprint"):
                        if not re.search(rf"{metric} at Compare {stage} [1-9]\d* bytes", log_text):
                            errors.append(f"{name} missing {metric} at {stage}")
                if "PASS saved headers and counter at the final change" not in log_text:
                    errors.append(f"{name} missing saved headers and final change check")
                verify_comparison_reads(state, log, log_text, errors)
                if "Compare request to first observed result" not in log_text:
                    errors.append(f"{name} missing incremental comparison checks")
            required = checked_frames.get(state, ())
            for message in (required,) if isinstance(required, str) else required:
                if message not in log_text:
                    errors.append(f"{name} missing interaction check {message!r}")
            # The wide log screenshot is saved on wrap. More renders test
            # resizing after that capture, so their dimensions don't apply.
            capture_log = log_text
            if state == "page-find":
                capture_log, marker, _ = log_text.partition("Paged backwards wrap through capture")
                if not marker:
                    errors.append(f"{name} missing wide capture marker")
            records = re.findall(r"Backing scale ([\d.]+) · (\d+) x (\d+)", capture_log)
            with Image.open(png) as image:
                sizes.add(image.size)
                if not records or tuple(map(int, records[-1][1:])) != image.size or float(records[-1][0]) < 1:
                    errors.append(f"{name} does not match the AppKit backing dimensions")
                expected_size = {
                    "everywhere": (1180, 740), "search-locations": (1180, 740),
                    "page-find": (1180, 740), "page-find-small": (790, 540),
                    "hex": (1180, 740), "hex-compact": (790, 425),
                    "find-edge": (1180, 740), "find-split": (790, 425),
                }
                if state in expected_size and records:
                    points = expected_size[state]
                    if image.size != tuple(round(v * float(records[-1][0])) for v in points):
                        errors.append(f"{name} did not render at {points} points")
                if (state in docked.split() or state.startswith("merge-compact")) and records and image.size != tuple(round(v * float(records[-1][0])) for v in (790, 425)):
                    errors.append(f"{name} did not render at the minimum window size")
                if image.mode == 'RGBA' and image.getextrema()[3][0] != 255:
                    errors.append(f"{name} has transparent client pixels")
                stats = ImageStat.Stat(image)
                if min(stats.stddev[:3]) < 4:
                    errors.append(f"{name} appears blank")
                if (sum(stats.mean[:3]) / 3 > 128) != (theme == 'white'):
                    errors.append(f"{name} looks like the wrong theme")
                if state in {"everywhere", "search-locations"} and records:
                    scale = float(records[-1][0])
                    pixels = image.load()
                    def matches_in(box, color):
                        left, top, right, bottom = (round(i * scale) for i in box)
                        if right > image.width or bottom > image.height:
                            return 0
                        return sum(pixels[x, y][:3] == color for y in range(top, bottom)
                                   for x in range(left, right)) / (scale * scale)
                    if state == "everywhere":
                        # Each of the eight visible rows contains "shipment".
                        # Check the preview and the independent detail column.
                        gold = (255, 237, 170) if theme == "white" else (84, 68, 34)
                        for row in range(8):
                            top = 157 + 32 * row
                            if matches_in((319, top, 715, top+32), gold) < 200:
                                errors.append(f"{name} missing text highlight on row {row+1}")
                            if matches_in((715, top, 875, top+32), gold):
                                errors.append(f"{name} highlight escaped into source labels on row {row+1}")
                    else:
                        # The previously folded Java line contains "Hidden café".
                        # The current line tint must be distinct from the selection.
                        ink = (159, 202, 255) if theme == "white" else (48, 90, 134)
                        if matches_in((560, 487, 618, 507), ink) < 120:
                            errors.append(f"{name} missing selection after unfolding")
                        if matches_in((490, 487, 560, 507), ink) > 10:
                            errors.append(f"{name} selection extends into the preceding word")
                if state == "json" and records:
                    # This fixture uses equal columns, no sidebar and 42 pt
                    # gutters. Exclude the borders, headings and source text.
                    scale = float(records[-1][0])
                    for label, x in (("input", 6), ("output", image.width / scale / 2 + 4)):
                        box = tuple(round(i * scale) for i in (x+4, 112, x+38, 141))
                        low, high = image.crop(box).convert("L").getextrema()
                        if high - low < 55:
                            errors.append(f"{name} missing {label} line numbers")
                if state in {"multi-move", "multi-log"} and records:
                    # The primary selection is native. The other five have a
                    # left-hand caret and either a fill or a thin underline.
                    scale = float(records[-1][0])
                    accent, fill = (((8, 120, 237), (159, 202, 255)) if theme == "white"
                                    else ((10, 132, 255), (48, 90, 134)))
                    log_view = state == "multi-log"
                    left, width, step = (201, 36, 100) if log_view else (165, 45, 20)
                    for i in range(6):
                        top = 57 + i * step
                        def pixels(x, y, w, h, color):
                            box = tuple(round(v * scale) for v in (x, y, x + w, y + h))
                            return sum(n for n, rgb in image.crop(box).convert("RGB").getcolors(100000) if rgb == color)
                        if i < 5 and pixels(left-1, top+1, 4, 18, accent) < 15 * scale**2:
                            errors.append(f"{name} missing left caret at selection {i+1}")
                        if log_view and i < 5:
                            if pixels(left+3, top+16, width-4, 4, accent) < 22 * scale**2:
                                errors.append(f"{name} missing warning underline at selection {i+1}")
                        elif pixels(left, top, width, 20, fill) < 290 * scale**2:
                            errors.append(f"{name} missing highlight at selection {i+1}")
                if state == "navigation" and records:
                    scale = float(records[-1][0])
                    target = re.search(r"Dirty tab controls x=(\d+) y=(\d+)", log_text)
                    if not target:
                        errors.append(f"{name} missing dirty tab geometry")
                    else:
                        x, y = map(int, target.groups())
                        # Both marks must be visible together when the mouse is away.
                        for mark, begin, end in (("dirty dot", -12, -2), ("close", 1, 20)):
                            box = tuple(round(i * scale) for i in (x+begin, y-8, x+end, y+8))
                            region = image.crop(box).convert("L")
                            background = region.getpixel((0, 0))
                            count = sum(n for value, n in enumerate(region.histogram())
                                        if abs(value - background) > 75)
                            if count < 8 * scale * scale:
                                errors.append(f"{name} invisible {mark} on dirty tab")
                if records and state in {
                    "editor", "navigation", "tabs", "tab-motion", "native-popup", "tab-overflow",
                    "tab-switch", "tab-drag", "compare", "dock-compare", "find-navigation", "workspace", "private",
                }:
                    # Check the actual painted indicator, independent of widget geometry.
                    # A stale frame after an interrupted transition leaves multiple spans.
                    scale = float(records[-1][0])
                    accent = (8, 120, 237) if theme == "white" else (10, 132, 255)
                    y = round(34 * scale)
                    xs = [x for x in range(image.width) if image.getpixel((x, y))[:3] == accent]
                    if xs:
                        for row in range(round(33*scale), round(35*scale)):
                            if any(image.getpixel((col, row))[:3] != accent for col in xs):
                                errors.append(f"{name} active indicator interrupted at row {row}")
                    if state == "tab-drag":
                        marker = re.search(r"Tab drop indicator x=(\d+)", log_text)
                        if not marker:
                            errors.append(f"{name} has no drop position")
                        else:
                            left = int(marker[1])
                            for row in (10, 18, 25):
                                if any(image.getpixel((col, round(row * scale)))[:3] != accent
                                       for col in range(round(left*scale), round((left+2)*scale))):
                                    errors.append(f"{name} insertion cue missing or clipped at row {row}")
                    if state in {"tab-overflow", "tab-switch"}:
                        edges = re.findall(r"Tab content edge x=(\d+) viewport=(\d+)", log_text)
                        if not edges:
                            errors.append(f"{name} missing final tab bounds")
                        else:
                            end, viewport = map(int, edges[-1])
                            if end > viewport:
                                errors.append(f"{name} has a clipped trailing control")
                            elif viewport - end > 2:
                                gap = (round((end + 1) * scale), round(5 * scale),
                                       round(viewport * scale), round(30 * scale))
                                if not image.crop(gap).convert("RGB").getcolors(1):
                                    errors.append(f"{name} has stray pixels beside the toolbar")
                        positions = re.findall(r"Tab active ink x=(\d+) width=(\d+)", log_text)
                        if not positions or len(set(positions)) != 1:
                            errors.append(f"{name} lacks a stable measured tab position")
                        else:
                            left, width = map(int, positions[0])
                            if xs != list(range(round(left * scale), round((left + width) * scale))):
                                errors.append(f"{name} active underline does not match the selected tab")
                    # Compare titles can reach the full 248 pt tab less its 4 pt inset.
                    max_ink = 244 if state in {"compare", "dock-compare"} else 211
                    if not xs or xs[-1] - xs[0] + 1 != len(xs) or not 82 <= len(xs)/scale <= max_ink:
                        errors.append(f"{name} has a missing, clipped or duplicate active indicator")
                    else:
                        indicators[state, theme] = (xs[0], xs[-1])
                if state in disk_banners and records:
                    issues = disk_banner_errors(image, float(records[-1][0]), state)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state in {"line-review", "line-undo", "timeline-moved", "timeline-many", "timeline-blocks", "timeline-repeat", "timeline-remaining"} and records:
                    issues = review_button_errors(image, float(records[-1][0]), state)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state == "tab-menu" and records:
                    # All eleven actions fit in the desktop fixture without a scrollbar.
                    if image.height < 318 * float(records[-1][0]):
                        errors.append(f"{name} hid the last file action")
                if state in focus_bounds and records:
                    issues = focus_errors(image, float(records[-1][0]), theme, state)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state.startswith("compare-dense") and records:
                    issues = dense_errors(image, float(records[-1][0]), state.endswith("unified"))
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state in {"compare-large", "compare-64", "compare-records", "compare-128"} and records:
                    scale = float(records[-1][0])
                    errors.extend(f"{name} {issue}" for issue in gutter_errors(image, scale))
                    errors.extend(f"{name} {issue}" for issue in changed_row_errors(image, scale, theme))
                if state in {"compare", "compare-click"} and records:
                    issues = transfer_errors(image, float(records[-1][0]))
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state == "file-create" and records:
                    issues = file_create_errors(image, float(records[-1][0]), theme)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state == "file-filter" and records:
                    issues = file_filter_errors(image, float(records[-1][0]), theme)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state in {"code-window", "code-review", "code-unified"} and records:
                    issues = code_color_errors(image, float(records[-1][0]), theme, state)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state == "native-ime" and records:
                    issues = composition_errors(image, float(records[-1][0]), theme)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if records:
                    issues = appearance_errors(image, float(records[-1][0]), theme, state)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state in {"editor-settings", "recovery-settings", "clips-settings"} and records:
                    issues = switch_errors(image, float(records[-1][0]), theme, state)
                    errors.extend(f"{name} {issue}" for issue in issues)
                if state == "command-icons":
                    count = re.search(r"Icon grid: (\d+) controls", log.read_text())
                    if not count:
                        errors.append(f"{name} missing icon count")
                        continue
                    scale = image.width / 1180
                    for idx in range(int(count.group(1))):
                        y = (28 + (idx // 6)*48)*scale
                        for offset, size in ((12, 13), (37, 16), (62, 18)):
                            x = (14 + (idx % 6)*193 + offset)*scale
                            radius = 10*scale
                            box = (x-radius, y-radius, x+radius, y+radius)
                            if max(ImageStat.Stat(image.crop(box)).stddev[:3]) < 8:
                                errors.append(f"{name} blank glyph {idx} at {size} points")
                if state == "editor" and records:
                    # In this fixture the current Find result is on the active line
                    # and the previous match is one row above. Check painted pixels.
                    scale = float(records[-1][0])
                    selected, other = (((159, 202, 255), (255, 237, 170)) if theme == "white"
                                       else ((48, 90, 134), (84, 68, 34)))
                    for label, expected, top in (("current", selected, 269), ("other", other, 249)):
                        box = tuple(round(v * scale) for v in (312, top, 425, top + 18))
                        colors = dict((rgb, n) for n, rgb in image.crop(box).convert("RGB").getcolors(100000))
                        if colors.get(expected, 0) < 300 * scale * scale:
                            errors.append(f"{name} missing {label} Find highlight on editor line")
                    paper = (255, 255, 255) if theme == "white" else (16, 19, 25)
                    if image.getpixel((image.width//2, image.height*9//10))[:3] != paper:
                        errors.append(f"{name} editor paper differs from {paper}")
        if len(sizes) > 1:
            errors.append(f"{state} has different geometry across themes")
    for theme in (() if input_only else ("white", "slate")):
        off = root / f"operators-plain-{theme}.png"
        on = root / f"operators-{theme}.png"
        if off.exists() and on.exists():
            with Image.open(off) as plain, Image.open(on) as enabled:
                errors.extend(f"{theme} {issue}" for issue in operator_errors(plain, enabled))
        if appearance_only:
            continue
        # Two independent interaction paths must settle on query.sql.
        if indicators.get(("tab-motion", theme)) != indicators.get(("native-popup", theme)):
            errors.append(f"{theme} disagrees on active tab after keyboard and pointer navigation")
        if len({indicators.get((state, theme)) for state in ("editor", "tab-motion", "tabs")}) != 3:
            errors.append(f"{theme} did not move the indicator after changing tabs")
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"Verified {len(states)*2} current native captures in {len(states)} paired states "
          f"and {len(checks)*2} nonvisual checks")


if args.input_states:
    frames, interactions = native_cases(True, False)
    print(" ".join(sorted(frames | interactions.keys())))
    raise SystemExit
if args.verify_native:
    verify_native(args.verify_native)
elif args.verify_appearance:
    verify_native(args.verify_appearance, appearance_only=True)
elif args.verify_input:
    verify_native(args.verify_input, input_only=True)

# These optional workflows run in the focused Compare suite.
groups["JSON changes"] = (
    "json-diff-browse json-diff-search json-diff-pages json-diff-locate json-diff-volume "
    "json-diff-value-menu json-diff-value-left json-diff-value-right "
    "json-diff-branch-menu json-diff-branch-left json-diff-branch-right "
    "json-diff-branch-stale json-diff-value-stale json-diff-value-away "
    "json-diff-added json-diff-removed json-diff-whole json-diff-rapid json-diff-cancel json-diff-stale"
)
groups["Additional views"] = " ".join(sorted(available - known - set(groups["JSON changes"].split())))
options = []
lines = ["# AirEdit desktop previews", "", "[Browse views and switch themes](index.html)", "",
         f"Open either theme to inspect any of the {len(available)} paired states captured during development. "
         "These are client-area captures with disposable sample data. Window decorations and live animation are outside the captures.", ""]
for group, names in groups.items():
    selected = [n for n in names.split() if n in available]
    if selected:
        options.append(f'<optgroup label="{escape(group)}">')
        lines.extend([f"## {group}", "", "| View | White | Slate |", "|---|---|---|"])
    for name in selected:
        title = name.replace("-", " ").capitalize().replace("Json", "JSON").replace("Csv", "CSV")
        title = {
            "native-ime-fold": "Input method and Undo with folded text",
            "pdf-busy": "Editing during a 120-page export",
            "pdf-selection": "Export selected text as PDF",
            "pdf-folded": "Review a folded selection",
            "json-diff-branch-menu": "Copy a selected JSON branch",
            "json-diff-branch-left": "Branch copied to the left",
            "json-diff-branch-right": "Branch copied to the right",
            "json-diff-branch-stale": "Copy cancelled after the selection changed",
            "json-diff-value-menu": "Copy one value or the entire change",
            "json-diff-value-left": "Price copied to the left",
            "json-diff-value-right": "Price copied to the right",
            "merge-alert": "File changed on disk",
            "merge-compact": "File changed with Files open",
            "merge-compact-choice": "Choose a version in a narrow window",
            "merge-compact-ready": "Apply in a narrow window",
            "merge-compact-stale": "New review in a narrow window",
            "merge-local": "New edits in the original tab",
            "merge-stale": "Disk changed during review",
            "merge-apply": "Saved result after review",
            "merge-restart": "Resolve remaining conflicts after restart",
            "merge-missing": "Original file removed",
            "merge-incomplete": "Incomplete conflict markers",
            "merge-note": "Export a scratchpad review",
            "merge-keys": "Resolve from the keyboard",
            "disk-review": "Apply a combined draft",
            "disk-conflict": "Choose which changes to keep",
            "page-preview": "Page controls and disk offset",
            "page-find": "Find in a large log",
            "page-find-small": "Find at minimum window width",
            "clips-settings": "Automatic clipboard history",
            "clips-picker": "Paste from local clipboard history",
            "multi-move": "Multi-cursor selection",
            "multi-log": "Multi-cursor log editing",
            "scratch-focus": "Return from quick capture",
            "scratch-escape": "Selection after saving with Escape",
            "scratch-picker": "Choose a global shortcut",
            "scratch-keys": "Active scratchpad shortcut",
            "scratch-busy": "Shortcut unavailable",
            "shortcut-edit": "Remap Quick Open",
            "history-pages": "Older commits on the second page",
            "history-click": "Selected commit and patch",
            "pixel-editor": "Trackpad scrolling in the editor",
            "pixel-wrap": "Trackpad scrolling with word wrap",
            "pixel-compare": "Linked scrolling and transfer arrows",
            "code-font": "Editor after switching fonts",
            "code-window": "Large Java file at line 330,001",
            "code-review": "Large Java files side by side",
            "code-unified": "Large Java files in Unified Compare",
        }.get(name, title)
        options.append(f'<option value="{name}">{escape(title)}</option>')
        lines.append(f"| {title} | [White]({name}-white.png) | [Slate]({name}-slate.png) |")
    if selected:
        options.append("</optgroup>")
        lines.append("")
template = Path(__file__).with_name("preview-gallery.html").read_text(encoding="utf-8")
template = template.replace("{{PLATFORM}}", args.platform)
# Keep the preview portable without adding an extra PNG to the paired captures.
icon = Path(__file__).resolve().parents[1] / "assets/app-icon/airedit-64.png"
template = template.replace("<!-- APP_ICON -->", "data:image/png;base64," + b64encode(icon.read_bytes()).decode("ascii"))
(root / "index.html").write_text(template.replace("<!-- OPTIONS -->", "\n".join(options)), encoding="utf-8")
(root / "index.md").write_text("\n".join(lines), encoding="utf-8")
