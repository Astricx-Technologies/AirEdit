# AirEdit language editing

Choose a language in the status bar to override the one inferred from the filename. Editor → Auto indentation and Pair brackets and quotes in Settings apply independently.

## Typing

[Typing rules](../src/languages/editing.rs) share one implementation between the primary caret and multi-cursor edits. Enter reads about 8 KiB before and 256 bytes after each caret, so a long minified line cannot cause an unbounded scan. If the beginning of that line is outside the window, Enter inserts a plain newline. Quote and bracket decisions use up to 256 bytes on each side. The controls remain independently configurable. Pasting and active input-method composition bypass pairing.

In Automatic mode, indentation follows leading whitespace and a nearby two-, four- or eight-space step when available. Enter can split matching braces and corresponding HTML, XML or JSP tags. The rules recognize common Python suites, YAML mappings, Bash, Lua and Ruby blocks, Dockerfile continuations and Makefile recipe tabs. These rules inspect a local fragment and can miss complex multiline constructs.

## Indentation

Open **Change Indentation…** from Commands, Edit on macOS or the status bar. The choice affects the current document and follows it into Compare. Select Spaces or Tabs and a width from 1 to 16. A manual setting is saved with an eligible session draft. It changes the display and future input without rewriting the existing document.

Normal file opens read common [EditorConfig indentation rules](https://spec.editorconfig.org/#indentation) in a worker. A project may use different values for the indent step and the tab width. For example, a two-column step and an eight-column tab stop can produce spaces between tab stops. The picker shows both values when they differ. **Apply EditorConfig in New Draft** remains the explicit conversion preview.

Tab advances to the next indentation step in Spaces or Tabs mode. Automatic inserts a literal tab. Shift+Tab removes one level. With selected lines, both keys work on the affected rows in one undo step, excluding a final selection boundary at the start of the following line. AirEdit splits distant edits at gaps of at least 256 KiB. Up to 513 groups cover every such gap in a 128 MiB editable document, including insertions at both ends. When indenting rows, carets on the same row stay together. Each group accepts a span of up to 2 MiB for line operations, a result of up to 4 MiB and up to 128 KiB of leading whitespace per affected row. The editor checks all the groups before editing. One Undo reverses the whole gesture. The local column calculation counts grapheme clusters and tab stops within the preceding 8 KiB. Very long lines and wide glyphs can differ from the displayed position.

## Comments

[Toggle Line Comment](../src/languages/comments.rs) uses the registered line marker or a block wrapper for CSS, HTML, Markdown, XML and JSP. It preserves outside indentation and declines ambiguous nested comments. Only JSONC accepts line comments in the JSON family. Format Document and Format Selection use the same background worker and revision checks as the other text tools. Automatic format selection excludes JSONC, JSON Lines and NDJSON. The explicit format commands retain the surrounding whitespace and terminal newline of the formatted range.

## Formatting

In an editable JSON, SQL or XML file, type **format** in Commands and press Return. A selection makes Format Selection the default. With no selection, Format Document is first. Specific searches such as **Format SQL** still run the named tool. Format Document always targets the full file, even with text selected. The default shortcuts use Control and Shift on macOS, or Alt and Shift on Windows and Linux. Press F with those modifiers for the whole document or S for the selection. The same modifiers with J, Q or X invoke the JSON, SQL or XML formatter on the selected range or the whole document when nothing is selected. Use I to choose indentation. All six actions can be [remapped in Settings](guide.md#keyboard-shortcuts).

Formatters are local and accept up to 2 MiB of input. Formatting keeps the surrounding whitespace and line endings of the range. Mixed text and child elements can have significant spacing in XML, so the XML formatter declines that case. If you keep typing while a tool runs, AirEdit discards the stale result.

## Language services

The [registry](../src/languages.rs) supplies language identifiers to servers chosen for this session. It distinguishes JSX and TSX, JSONC and JSON Lines, SCSS and Less, XSL, shell scripts, and plain text using the [published identifier list](https://code.visualstudio.com/docs/languages/identifiers). An explicit language choice takes priority over the extension. To work across dialects you may need to select a server for each one. The editor asks before starting the selected executable.

## Text encoding

Use **Open with Encoding** or **Change Save Encoding** to pick Latin-1 (ISO-8859-1). Only characters in U+0000 through U+00FF have a byte representation, and the editor rejects embedded NULs. The Windows-1252 mapping of punctuation and the euro sign differs. An unsupported character stops a Latin-1 save before the file is replaced. An EditorConfig preview with charset set to latin1 checks the result before opening the draft.
