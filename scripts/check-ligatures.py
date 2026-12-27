#!/usr/bin/env python3
"""Compare the bundled operator face with the original and one rule per pass."""
import argparse
from itertools import product
from pathlib import Path
import subprocess
import tempfile
import random

import uharfbuzz as hb

from ligature_font import TTFont, SOURCE, OUTPUT, generate


def shaping(font, text):
    buf = hb.Buffer()
    buf.add_str(text)
    buf.guess_segment_properties()
    hb.shape(font, buf)
    return [(g.codepoint, g.cluster, p.x_advance, p.x_offset, p.y_offset)
            for g, p in zip(buf.glyph_infos, buf.glyph_positions)]


def other_features(font):
    for feature in font["GSUB"].table.FeatureList.FeatureRecord:
        if feature.FeatureTag == "calt":
            feature.Feature.LookupListIndex.clear()
    font["GSUB"].prune_lookups()
    return font.getTableData("GSUB")


def check(corpus=None):
    data, words = generate()
    assert data == OUTPUT.read_bytes()
    original, updated = TTFont(SOURCE), TTFont(OUTPUT)
    assert original.keys() == updated.keys()
    for tag in set(original.keys()) - {"GlyphOrder", "name", "GSUB", "head"}:
        assert original.getTableData(tag) == updated.getTableData(tag), tag
    for key in (0, 13, 14):
        assert updated["name"].getDebugName(key) == original["name"].getDebugName(key)
    assert updated["name"].getDebugName(6) == "AirEditMono-Regular"
    assert other_features(original) == other_features(updated)
    whole, _ = generate(compact=False)
    reference = hb.Font(hb.Face(whole))
    fast = hb.Font(hb.Face(data))
    old = hb.Font(hb.Face(SOURCE.read_bytes()))
    spacer = updated.getGlyphID("SPC")
    equivalents = {updated.getGlyphID(g): chr(n)
                   for n, g in updated.getBestCmap().items() if n < 128}

    def glyphs(text):
        return [g for g, *_ in shaping(old, text)]

    cases = [*words, "<-", "\\/", "/\\"]
    for word in cases:
        assert shaping(fast, word) == shaping(old, word), word
        seq = glyphs(word)
        if spacer in seq:
            assert seq[:-1] == [spacer] * (len(word) - 1)
            assert seq[-1] not in equivalents
            equivalents[seq[-1]] = word
    for text in (" \\/ ", " /\\ "):
        equivalents[glyphs(text)[-2]] = text.strip()

    def verify(text):
        actual = shaping(fast, text)
        assert actual == shaping(reference, text), ("rule order", text)
        # Every original ASCII character must be accounted for, including
        # the number of cells consumed by each final operator.
        cells = 0
        out = []
        for i, (glyph, cluster, width, x, y) in enumerate(actual):
            assert (cluster, width, x, y) == (i, 600, 0, 0), ("advance", text, i)
            cells += 1
            if glyph != spacer:
                token = equivalents[glyph]
                assert cells == len(token), ("orphan spacer", text, i)
                out.append(token)
                cells = 0
        assert cells == 0 and "".join(out) == text, ("transcription", text)
        if corpus is not None:
            print(text, ",".join(str(g[0]) for g in actual), sep="\t", file=corpus)
        return actual

    changed = set()
    for left, right in product(cases, repeat=2):
        text = left + right
        if verify(text) != shaping(old, text):
            changed.add(text)
    # The original spacers could collide when an operator was immediately
    # followed by another. Do not silently accept any other pair differences.
    assert changed == {"<-<-<<", "<=<=<<", "#{{{--"}, changed
    print(f"PASS {len(cases)} individual sequences and {len(cases)**2:,} pairs, "
          f"including {len(changed)} corrected collisions", flush=True)
    rng = random.Random(8327)
    for _ in range(100000):
        verify("".join(rng.choices(cases, k=5)))
    print("PASS 100,000 deterministic chains of five operators")
    for text in ("A:B", "ẞ ß Μήνυμα", "नमस्ते", "سلام", "👩🏾‍💻", "e\u0301", "日本語",
                 "const value = (x) => x !== 0 && x >= -1;", "x <- 10", " v /\\ w "):
        assert shaping(fast, text) == shaping(old, text), text
    print("PASS unchanged glyph tables, other substitutions, non-operator samples and license",
          flush=True)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Checks need Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--core-text", action="store_true", help="also verify Mac text shaping")
    if parser.parse_args().core_text:
        with tempfile.TemporaryFile("w+", encoding="ascii") as samples:
            check(samples)
            samples.seek(0)
            subprocess.run(["swift", Path(__file__).with_suffix(".swift"), OUTPUT],
                           stdin=samples, check=True)
    else:
        check()
