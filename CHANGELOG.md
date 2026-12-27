# AirEdit release notes

## 1.0.0 (unreleased)

**Unreleased draft.** The source version is 1.0.0. There are no verified 1.0.0 installers in this preview.

AirEdit is the new name for RustyPad. It uses the existing desktop identity and can read the previous local profile. Save open work before switching versions. Private tabs have no recovery.

### Finding and editing text

- AirEdit accepts Mac file requests during launch and reuses open drafts. Opening a folder alone brings up Quick Open. Opening a folder and file together takes you directly to the file.
- Press **⌘P** on Mac or **Ctrl+P** on Windows and Linux to open a file in the current folder. Use **⇧⌘K** or **Ctrl+Shift+K** to search open drafts, projects, scratchpads, commands and settings.
- Use the optional global scratchpad shortcut again after switching apps to resume the same note. Escape saves your text, restores the original selection and asks the desktop to bring the most recent app forward.
- Collapse code beside the line numbers and keep editing the rest of the document. If an edit would affect hidden text, AirEdit reveals it first. Review the selection and repeat the action to proceed. Undo restores the change.
- Edit multiple selections, preview replacements across a folder and use the Folder Edit Timeline to restore eligible changes in selected files. Review conflicts before applying changes.
- Quit with **⌘Q** on Mac or **Ctrl+Q** on Windows and Linux. The shortcut uses the same recovery and save checks as closing the window.
- Switching tabs can interrupt background coloring of the previous file. SQL and PL/SQL now use the same coloring rules in the editor, Compare and large-file previews.
- Choose a theme, preview an installed font and remap shortcuts in Settings. The font and size apply to both sides of Compare.

### Comparing files and inspecting data

- Edit either writable side of a comparison. Use the arrows beside a change to copy it across. Clipboard and saved snapshots stay read-only.
- Use F6 and Shift+F6 to reach the comparison rule fields. On Mac, accessibility labels distinguish duplicate filenames, report the current page of a large file and follow the selected difference as you scroll.
- Match reordered CSV, TSV and JSON records by key. Inspect a JSON branch, try Paste Special or follow a log while filtering new entries.
- UTF-8 files over 32 MiB open in pages. Whole-file editing supports up to 128 MiB. Text Compare accepts up to 128 MiB and 8 million lines per side. Structured comparisons have [separate limits](docs/guide.md#file-and-preview-limits).

### Local data and updates

Private drafts stay out of AirEdit recovery, local history and clipboard history. Saving a draft creates a regular file. Other apps and the system clipboard operate separately. Local history for ordinary files can contain readable previous versions.

The daily update check starts off. Run **Check for Updates…** to request release information. The download action opens the website. You choose whether to download and install the update.

### Platform packages planned for testing

| File | Target | Installation |
| --- | --- | --- |
| `AirEdit-macOS-arm64.dmg` | Apple silicon | Open the disk image and drag the app into Applications. |
| `AirEdit-Windows-x64-Setup.exe` | Windows x64 | Use the per-user installer. |
| `AirEdit-Linux-amd64.deb` | Debian-compatible x86-64 Linux with X11 or XWayland | Open in the system package manager. |

The current macOS packaging script uses an ad hoc signature without Apple notarization. The Windows script does not sign the executable or installer. Confirm the actual signing status before distribution. See [release checks](docs/releases.md) for checksum instructions.

### Verification still in progress

Native installation, Open With, printing, assistive technology, input methods and physical displays still need desktop validation. Windows has been cross-compiled only. Linux desktop checks used a virtual X11 display.

AirEdit source is available under the [MIT license](LICENSE). [Third-party notices](docs/guide.md#icons-and-attribution) cover icons, fonts and the desktop toolkit.
