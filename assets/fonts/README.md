# AirEdit's bundled editor fonts

AirEdit uses [JetBrains Mono 2.304](https://github.com/JetBrains/JetBrainsMono/tree/v2.304). All three font files in this directory are covered by the [SIL Open Font License 1.1](../licenses/JetBrains-Mono-OFL.txt). The copyright and license are also embedded in the fonts and available in the app under Third-party Icon Licenses.

| File | Purpose |
|---|---|
| JetBrainsMonoNL-Regular.ttf | The unmodified face for new profiles, with coding ligatures disabled |
| JetBrainsMono-Regular.ttf | Unmodified input for development checks. Excluded from the executable |
| AirEditMono-Regular.ttf | An AirEdit modification of the regular face for the optional ligature setting |

AirEdit registers only the selected variant when needed. The app stores the original preference as a boolean. A custom installed font keeps its own shaping rules. The generated face has a distinct family and PostScript name to avoid collisions with the installed JetBrains Mono family.

## What changed

The bundled regular face runs 154 contextual substitution passes. The [generator](../../scripts/ligature_font.py) converts 149 operator patterns to whole-word matches and groups independent substitutions. It preserves ordering when two operators can consume the same character or alter a neighboring exclusion rule. Class and case lookups stay separate. This reduces the number of passes to 37 and keeps glyph outlines, character maps, hinting, positioning and advance widths unchanged.

The original applies substitutions one glyph at a time. A later exclusion can leave a placeholder available to another rule. For example, at the start of `<-<-<<` the original renders the glyph for `<=<` in place of `<-<`. The new face checks the full word before replacing any glyph. Three combinations in the pair corpus now differ from the source font. The fixture checks that each sequence can be read back from its glyphs, including the number of cells consumed. Text in the editor and on disk never changes when ligatures are toggled.

## Reproducing the face

The Rust build embeds the checked-in fonts directly. Only maintainers regenerating or testing the font need the following development tools. Run the commands in an isolated Python environment at the project root.

```sh
python3 -m pip install fonttools==4.69.1 uharfbuzz==0.57.0
python3 scripts/ligature_font.py
python3 scripts/check-ligatures.py
# macOS with Swift installed
python3 scripts/check-ligatures.py --core-text
```

The generator checks the source digest and compares its output with the checked-in bytes. Use `python3 scripts/ligature_font.py --write` only when refreshing the generated face. The script intentionally stops on an unknown upstream version.

The verifier compares HarfBuzz shaping with a second face using one operator per pass. It also checks 152 individual sequences against upstream, all 23,104 ordered pairs, 100,000 deterministic longer chains and selected non-operator strings. The optional Swift check compares CoreText glyph IDs and total advance against those expectations at 15 pt. The desktop gallery checks switching faces, caret position and rendered pixels in both themes. These tests do not measure screen presentation or substitute for Windows and Linux desktop runs.
