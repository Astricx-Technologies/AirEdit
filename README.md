<p align="center"><img src="assets/app-icon/airedit-256.png" width="112" height="112" alt=""></p>
<h1 align="center">AirEdit</h1>
<p align="center">A lightweight, native text editor for macOS, Windows and Linux.</p>
<p align="center"><a href="https://openmacapps.com/apps/airedit/"><img src="https://openmacapps.com/badge.svg" alt="Listed on OpenMacApps"></a></p>
<p align="center">
  <a href="https://astricx.com/airedit/"><strong>Website</strong></a> ·
  <a href="https://github.com/Astricx-Technologies/AirEdit/releases"><strong>Releases</strong></a> ·
  <a href="docs/README.md">Start here</a> ·
  <a href="docs/guide.md">User guide</a> ·
  <a href="docs/guide.md#keyboard-shortcuts">Shortcuts</a> ·
  <a href="CHANGELOG.md">Release notes</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

AirEdit brings matching lines from many files into a single editable tab. Fix a typo across a folder, review each replacement and apply just the changes you want. You can also compare data by ID, follow a growing log or open a scratchpad without setting up a project.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/workspace-slate.png">
  <img src="docs/images/workspace-white.png" width="1180" alt="AirEdit with a project tree, syntax highlighting and tabs for Java, SQL, Python and Rust">
</picture>

[Open a large log](docs/large-files.md) · [Choose or create a theme](docs/themes.md) · [Switch editors](docs/switching.md) · [Performance measurements](docs/performance.md)

## Download

**AirEdit stable release** · [Release notes](https://github.com/Astricx-Technologies/AirEdit/releases/latest)

| Platform | Download | Installation |
| --- | --- | --- |
| macOS · Apple silicon | [Disk image](https://github.com/Astricx-Technologies/AirEdit/releases/latest/download/AirEdit-macOS-arm64.dmg) | Open the DMG and drag AirEdit into Applications. The app is ad hoc signed and has no Apple notarization. |
| Windows · x64 | [Setup EXE](https://github.com/Astricx-Technologies/AirEdit/releases/latest/download/AirEdit-Windows-x64-Setup.exe) | Run the per-user installer. The installer and portable executables are unsigned. |
| Linux · x86-64 | [Debian package](https://github.com/Astricx-Technologies/AirEdit/releases/latest/download/AirEdit-Linux-amd64.deb) | Use the package manager on a compatible Debian or Ubuntu desktop with X11 or XWayland. |

Installation guides · [macOS](packaging/guides/AirEdit-macOS-Guide.pdf) · [Windows](packaging/guides/AirEdit-Windows-Guide.pdf) · [Linux](packaging/guides/AirEdit-Linux-Guide.pdf)

### Other ways to run AirEdit

- **Windows x64** · [Portable ZIP](https://github.com/Astricx-Technologies/AirEdit/releases/latest/download/AirEdit-Windows-x64-Portable.zip) runs without installation. Choose **Extract All**, then open **AirEdit.exe** in the extracted **AirEdit Portable** folder. Settings and recovery drafts stay in **AirEditData**. Keep the whole folder together in a private, writable location. Drafts can contain readable text.
- **Linux x86-64** · [AppImage](https://github.com/Astricx-Technologies/AirEdit/releases/latest/download/AirEdit-Linux-x86_64.AppImage) runs without installing the Debian package. Use a compatible desktop with X11 or XWayland. After verifying the download, mark it executable and open it.

[License and third-party notices](https://github.com/Astricx-Technologies/AirEdit/releases/latest/download/LICENSES.txt)

### Verify your download

Before installing, compare the full SHA-256 digest for your filename with [SHA256SUMS.txt](https://github.com/Astricx-Technologies/AirEdit/releases/latest/download/SHA256SUMS.txt). See the [verification commands](https://github.com/Astricx-Technologies/AirEdit/blob/v1.0.0/docs/releases.md#check-the-file-you-downloaded). If the values differ, stop and report the mismatch.

**Testing coverage for 1.0.4.** We tested the read-only disk image on macOS. We checked both Linux packages under X11 in a container, using extraction for the AppImage. The Windows installer and Portable ZIP contain the same editor binary. We tested installation, launch and recovery on Windows Server 2025, including reopening the portable copy after moving its folder. Physical Windows and Linux desktops remain untested.

## Take a quick tour

Open the command palette with **⇧⌘P** on macOS or **Ctrl+Shift+P** on Windows and Linux. Type a command name to try it.

| What you want to do | Where to start |
| --- | --- |
| Find something you typed, even in an unsaved tab | **Search Everywhere** searches live text, files, scratchpads and commands. Use the history prefix to search saved versions. |
| See other uses of a name | Double-click a word. Click elsewhere to clear the highlights. |
| Save several open files | **File → Save All**. Check the summary for drafts or conflicts that need attention. |
| Recheck a comparison | Use **Rescan** to compare unsaved edits. Red marks changed pairs and green marks one-sided lines. |
| Edit matches from multiple files | **Find in Files** → **Edit Results**. Save to preview the changes, then choose what to write. |
| See a price change in shuffled data | **Compare with File** → **Suggest matching keys…**. Match a shared JSON, CSV or TSV field and choose which fields to ignore. |
| Fix a spreadsheet export | **Edit CSV or TSV as Table**. Edit a cell, paste a rectangle of values and choose **Source** to inspect the text. |
| Check a large log | **Follow Log File**. Filter messages, pin a baseline and compare error counts. Large UTF-8 files support paged editing and disk search. |
| Convert a spreadsheet without a script | **Paste Special** turns copied cells into CSV, JSON records or a Markdown table. |
| Preview an edit | [Data Lens](docs/guide.md#preview-a-paste-or-selection) previews formatting and conversion beside the source. Choose **Apply** to change the text. |
| Recover a change | **Local History** previews saved versions and restores one line or a block. **Folder Edit Timeline** previews earlier batches across restarts. **Review Disk Changes** opens a separate draft when the file on disk has changed. |
| Automate cleanup | **Start Recording Text Edits**. Save a named macro and preview it on another folder. |
| Focus on a section of code | Use the chevrons beside the line numbers to collapse and expand blocks. Edit nearby text with the rest folded. |
| Work with a project | Explore folders, use multiple cursors, stage Git changes by hunk or request completions from an installed language server. |
| Write without a project | Start from a template, toggle distraction-free writing, preview Markdown or open a private tab. |

![Compare two price lists and transfer individual changes in either direction](docs/images/compare-white.png)

Learn how to [compare CSV files by ID](https://astricx.com/airedit/compare-csv/) or [edit multiple files at once](https://astricx.com/airedit/edit-multiple-files/). Read the [full guide](docs/guide.md) for limits, encoding support, shortcut profiles, themes and recovery behavior.

## Press and listings

- [The Gadget Listings](https://gadgetlistings.com/blog/airedit-1-0-4-text-editor-file-comparison-data-lens-batch-editing-december-28) covers file comparison, batch editing and data previews in AirEdit 1.0.4.
- [OpenMacApps](https://openmacapps.com/apps/airedit/) lists Mac compatibility and compares AirEdit with other open-source text editors.

## Build from source

You need Rust 1.89 or newer, CMake 3.28 or newer and a native C++ toolchain. Install Xcode Command Line Tools on macOS. On Windows use [the x64 MinGW toolchain](docs/guide.md#windows-build). On Ubuntu 24.04 install the following packages alongside Rust.

```sh
sudo apt install build-essential cmake pkg-config libx11-dev libxext-dev libxft-dev libxinerama-dev libxcursor-dev libxfixes-dev libxrender-dev libxrandr-dev libpango1.0-dev libcairo2-dev libgl1-mesa-dev libglu1-mesa-dev
```

Clone the repository and follow [Run locally](docs/guide.md#run-locally) to start with your own files or a sample project. See the [build and verification guide](docs/releases.md) for platform packages.

## Privacy and contributions

AirEdit edits local files without an account. Ordinary session recovery, scratchpads and history can store readable text on disk. Private tabs skip recovery. Saving a copy explicitly writes a file. See [security and privacy](SECURITY.md).

[View issues](https://github.com/Astricx-Technologies/AirEdit/issues), [report an issue](https://github.com/Astricx-Technologies/AirEdit/issues/new?template=bug.yml) or [suggest a feature](https://github.com/Astricx-Technologies/AirEdit/issues/new?template=feature.yml). Include a small example and leave out private data. To submit a change, fork the project and open a [pull request](CONTRIBUTING.md) against `main`.

## License

Astricx Technologies licenses AirEdit under the [MIT License](LICENSE). The [bundled icons](assets/icons/README.md), [JetBrains Mono fonts](assets/licenses/JetBrains-Mono-OFL.txt) and [FLTK](https://www.fltk.org/COPYING.php) retain their own licenses.
