#!/usr/bin/env python3
"""Prepare the optional coding-ligature face. See assets/fonts/README.md.

Runs only when updating the bundled font. Never touches system fonts or user text.
"""
import argparse
from dataclasses import dataclass
from hashlib import sha256
from io import BytesIO
from itertools import groupby
from pathlib import Path

import fontTools.subset  # installs layout table pruning methods
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables as ot


FOLDER = Path(__file__).resolve().parents[1] / "assets" / "fonts"
SOURCE = FOLDER / "JetBrainsMono-Regular.ttf"
OUTPUT = FOLDER / "AirEditMono-Regular.ttf"
DIGEST = "a0bf60ef0f83c5ed4d7a75d45838548b1f6873372dfac88f71804491898d138f"


@dataclass
class Operator:
    word: tuple[str, ...]
    actions: tuple[int, ...]
    guards: list[tuple[int, tuple[str, ...]]]

    def vetoed(self, text, position):
        return any(position >= k and text[position - k:position - k + len(g)] == g
                   for k, g in self.guards)


def operator(lookup, lookups):
    # JetBrains Mono 2.304 uses one pass per operator. Each pass replaces
    # leading characters with an invisible spacer, then matches those spacers
    # to substitute the final character. Gather the whole word before writing.
    assert lookup.LookupType == 6 and not lookup.LookupFlag and len(lookup.SubTable) == 1
    table = lookup.SubTable[0]
    rows = [(tuple(reversed(r.Backtrack)), (g, *r.LookAhead), r.SubstLookupRecord)
            for g, subset in zip(table.Coverage.glyphs, table.ChainSubRuleSet)
            for r in subset.ChainSubRule if not r.Input]
    assert len(rows) == sum(len(s.ChainSubRule) for s in table.ChainSubRuleSet)
    word, = [suffix for pre, suffix, steps in rows if not pre and steps]
    actions = {}
    guards = []
    for pre, suffix, steps in rows:
        if not steps:
            # Ignore rules for this word can examine either side. A guard
            # for a different suffix can't apply to the complete word.
            if suffix[:len(word)] == word:
                guards.append((len(pre), pre + suffix))
            continue
        step, = steps
        offset = len(word) - len(suffix)
        assert not step.SequenceIndex and offset not in actions
        assert set(pre) <= {"SPC"} and offset >= 0 and word[offset:] == suffix
        actions[offset] = step.LookupListIndex
        single = lookups[step.LookupListIndex]
        assert single.LookupType == 1 and len(single.SubTable) == 1
        target = single.SubTable[0].mapping[suffix[0]]
        assert (target == "SPC") == (offset < len(word) - 1)
    return Operator(word, tuple(actions[i] for i in range(len(word))), guards)


def overlaps(left, right):
    """Yield all compatible placements of right touching left, in glyphs."""
    for offset in range(1 - len(right), len(left)):
        a, b = max(0, offset), min(len(left), offset + len(right))
        if left[a:b] == right[a - offset:b - offset]:
            text = right[:max(0, -offset)] + left + right[len(left) - offset:]
            yield offset, text, max(0, -offset)


def touches_guard(first, other):
    # Replacing a neighboring character can enable a previously vetoed
    # word even if neither operator consumes any part of the other.
    for k, guard in first.guards:
        for offset, text, pos in overlaps(guard, other.word):
            delta = offset - k
            if delta >= len(first.word) or delta + len(other.word) <= 0:
                if not other.vetoed(text, pos + offset):
                    yield delta


def dependency(first, second):
    """Can the second operator move earlier (-1), share (0) or must follow (1)?"""
    # Same-start alternatives must not suppress each other's ignore rules.
    width = min(len(first.word), len(second.word))
    if first.word[:width] == second.word[:width]:
        return 1
    positions = list(touches_guard(first, second))
    positions.extend(-k for k in touches_guard(second, first))
    for delta, text, pos in overlaps(first.word, second.word):
        if not first.vetoed(text, pos) and not second.vetoed(text, pos + delta):
            positions.append(delta)
    # A left-to-right pass already preserves order for leftmost matches.
    return max((int(k <= 0) for k in positions), default=-1)


def schedule(operators):
    groups = []
    for item in operators:
        slot = max((i + d for i, group in enumerate(groups) for earlier in group
                    if (d := dependency(earlier, item)) >= 0), default=0)
        if slot == len(groups):
            groups.append([])
        groups[slot].append(item)
    return groups

def rule(pre, word, after, actions):
    row = ot.ChainSubRule()
    row.Backtrack = list(reversed(pre))
    row.Input = list(word[1:])
    row.LookAhead = list(after)
    row.SubstLookupRecord = []
    for pos, lookup in enumerate(actions):
        record = ot.SubstLookupRecord()
        record.SequenceIndex = pos
        record.LookupListIndex = lookup
        row.SubstLookupRecord.append(record)
    return row


def combine(font, group):
    table = ot.ChainContextSubst()
    table.Format = 1
    table.Coverage = ot.Coverage()
    table.Coverage.glyphs = sorted({o.word[0] for o in group}, key=font.getGlyphID)
    table.ChainSubRuleSet = []
    for key in table.Coverage.glyphs:
        bucket = ot.ChainSubRuleSet()
        bucket.ChainSubRule = []
        for item in group:
            if item.word[0] != key:
                continue
            for k, g in item.guards:
                bucket.ChainSubRule.append(rule(g[:k], g[k:k+1], g[k+1:], []))
            bucket.ChainSubRule.append(rule([], item.word, [], item.actions))
        table.ChainSubRuleSet.append(bucket)
    return table


def generate(compact=True):
    raw = SOURCE.read_bytes()
    if sha256(raw).hexdigest() != DIGEST or not __debug__:
        raise ValueError("Use the original 2.304 face and Python with assertions enabled")
    font = TTFont(BytesIO(raw), recalcTimestamp=False)
    gsub = font["GSUB"].table
    lookups = gsub.LookupList.Lookup
    features = gsub.FeatureList.FeatureRecord
    indices, = [f.Feature.LookupListIndex for f in features if f.FeatureTag == "calt"]
    assert len(indices) == 154 and sorted(indices) == indices
    assert all(set(indices).isdisjoint(f.Feature.LookupListIndex)
               for f in features if f.FeatureTag != "calt")

    # Keep non-operator contexts (including case forms) as ordering barriers.
    # The source includes a few special multi-class operators. Leave those
    # as written as well. Never move a group across a barrier.
    keep = []
    words = []
    for regular, part in groupby(indices, lambda i: lookups[i].SubTable[0].Format == 1):
        part = list(part)
        if not regular:
            keep.extend(part)
            continue
        items = [operator(lookups[i], lookups) for i in part]
        words.extend(o.word for o in items)
        groups = schedule(items) if compact else [[item] for item in items]
        for i, group in zip(part, groups):
            lookups[i].SubTable = [combine(font, group)]
            keep.append(i)
    indices[:] = keep
    font["GSUB"].prune_lookups()
    for name in font["name"].names:
        if name.nameID in (1, 3, 4, 6):
            text = name.toUnicode().replace("JetBrains Mono", "AirEdit Mono")
            name.string = text.replace("JetBrainsMono", "AirEditMono").encode(name.getEncoding())
    assert len(words) == 149
    ascii_chars = {g: chr(n) for n, g in font.getBestCmap().items() if n < 128}
    output = BytesIO()
    font.save(output)
    return output.getvalue(), ["".join(ascii_chars[g] for g in word) for word in words]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="refresh the checked-in face")
    args = parser.parse_args()
    data, _ = generate()
    if args.write:
        OUTPUT.write_bytes(data)
    elif OUTPUT.read_bytes() != data:
        raise SystemExit("The bundled ligature face differs from the generator output")
    print(f"Verified {OUTPUT.name} ({len(data):,} bytes)")
