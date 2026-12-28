# Working with large files

[Task guides](README.md) · [Measurements](performance.md)

**128 MiB is the whole-file editing limit.** You can inspect a multi-gigabyte UTF-8 log in pages, search it on disk, follow its end or change a single page. These are separate operations. Start with a stable copy if another process writes to the file.

## Find an event in a 1 GB log

1. Use **Open**. UTF-8 files over 32 MiB normally open in Large File Mode. The page is read-only. Hover over the page number for its byte range. Use **Previous**, **Next**, **End** or **Go to Byte**. Offsets start at zero and include any UTF-8 byte order mark and both bytes of a CRLF.
2. Open **Find** (⌘F or Ctrl+F), type an ID and press **Enter** to scan the file on disk. A trailing + means the count is still growing. Enter moves forward, Shift+Enter goes back and Esc cancels. **Search Everywhere** sees only the loaded page of a paged tab.
3. Check for **Partial** or **Incomplete** before relying on a zero count. Find works line by line. Invalid UTF-8 and NUL-containing lines are skipped. On lines over 1 MiB, use a literal or a pattern whose maximum match width is at most 1 MiB. Try `AER-[0-9]{4}` instead of `AER-.*`. Find can select a match up to 192 KiB across page boundaries.

## Choose what to save

- **Edit Entire Large File** loads the complete document when it fits. Use this for ordinary undo, redo or whole-file replacements. Open other supported encodings explicitly with **Open with Encoding** within the whole-file limits.
- **Edit Page** opens a separate draft. Page boundaries can fall inside a record. Review the surrounding text and use Undo in the draft. **Save As** keeps a separate copy of the draft. **Save** asks whether to **Apply** the change to the original file.
- Applying streams the original prefix, replacement and suffix to a temporary file in the same folder. Allow space for the full new file. Stop writers first. A changed source or mixed line endings on the edited page can prevent applying. Keep a backup if you need to undo the replacement later.
- **Unreleased** — The page bar indicates the mode and size. The save confirmation estimates the temporary space required. AirEdit checks available space where supported, then reports progress and an estimated time remaining. Concurrent writes and quotas can still cause a save to fail.

## Watch a growing log

Choose **Follow Log File…** and filter by text or regex. Turn off **Follow latest** to scroll back, or **Pause** to freeze the snapshot. Pin a baseline for **Counts**. Rotation, fast bursts and clipping can hide events. Use Find on a stable file for a historical search.

## Limits by operation

These are AirEdit 1.0.4 limits. MiB and KiB are binary units. A GB in the examples is 1,000,000,000 bytes.

| Operation | Scope |
| --- | --- |
| Open and page | Normally above 32 MiB for UTF-8. About 192 KiB per page, adjusted at character and CRLF boundaries. 64-bit offsets. No 128 MiB paging cutoff. |
| Edit entire document | Up to 128 MiB each for input and decoded UTF-8. The 288 MiB text budget spans open tabs. Undo, snapshots and other allocations add memory. |
| Paged Find | Up to 4,096 nearby match ranges and 32,768 checkpoints. Other results can require a rescan. |
| Follow Log | Last 512 KiB, up to 5,000 matching lines. |
| Text Compare | Complete documents up to 128 MiB and 8 million lines per side. Finish page edits first. |
| Compare by key | JSON, CSV or TSV up to 16 MiB per input and 20,000 changes. CSV/TSV up to 1 million cells, JSON up to 250,000 separators. |
| Table editing | Up to 128 MiB, 1 million rows, 8 million fields and 1,024 columns. Paste up to 2 MiB. |
| Find in Files | Up to 8 MiB per file, 256 MiB inspected, 30,000 entries and 500 matching files. |
| Display | Full syntax styling, folding and minimap up to 256 KiB. Larger editable files use visible syntax previews. Paged views use plain text. Wrapping is disabled above 32 MiB. |

See the [user guide](guide.md#file-and-preview-limits) for folder replacement preview limits.
