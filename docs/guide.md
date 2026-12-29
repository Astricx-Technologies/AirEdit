# AirEdit user guide

[Task guides](README.md) · [Shortcuts](#keyboard-shortcuts) · [Files](#working-with-the-files-sidebar) · [Comparisons](#match-reordered-records) · [Themes and fonts](#appearance-and-workspace) · [Limits](#file-and-preview-limits)

## Getting started

Use **⇧⌘P** on macOS or **Ctrl+Shift+P** on Windows and Linux to open Commands. Search by the action names below. This guide uses **Enter** for the key labeled **Return** on Mac keyboards. **Esc** closes menus and cancels prompts.

- On Windows and Linux, press **Alt+F** for File, **Alt+E** for Edit, **Alt+V** for View or **Alt+H** for Help. Wide windows also show **Search** (Alt+S) and **Tools** (Alt+T). In smaller windows, find both under **Edit** and use **More actions** for commands that no longer fit on the toolbar. In a menu, type the beginning of an item to select it. Use **Right** to open a submenu, **Left** to return to its parent, **Enter** to run a command and **Esc** to dismiss.
- **Open** (⌘O on macOS or Ctrl+O on Windows and Linux) starts in the active file’s folder. For a new draft, AirEdit uses the project folder if one is open.
- Double-click empty space on the tab bar to open a new untitled draft.
- Right-click a file to copy its path or reveal it in Finder, File Explorer or your Linux file manager.

- **File Inspector** opens beside the active text tab. Choose it in View, right-click a text tab or use **⇧⌘I** on macOS and **Ctrl+Shift+I** on Windows and Linux. Press **F6** to reach the panel, use the arrows or Tab to move between fields and press **Enter** to choose. **Esc** closes it from the panel. Change language, save encoding, line endings, indentation, read-only mode or word wrap. The size is for the text in memory. The inspector hides while space is tight and during file review.
- **Minimap** shows syntax colors in a single editor up to 256 KiB. Enable it in Settings, then click or drag in the map to jump to a line.
- **Git History** shows branch connections, merge commits and changes against the first parent. Press **←** for newer commits and **→** for older ones with the commit list focused. The **Newer** and **Older** buttons appear when there is another page. Each page holds up to 160 matches. The branch tip, file filter and search stay fixed while paging. Press Return in the search field to refresh from the current tip.
- **Open Recent…** in Commands, the Files sidebar menu or **File → Open Recent…** on macOS lists up to 40 recent files across folders, newest first. Search by filename or folder and press Return to open the file or switch to its existing tab. Private tabs stay out of the list.
- **Quick Open** uses **⌘P** on macOS or **Ctrl+P** on Windows and Linux by default. The optional Windows print preset uses **Ctrl+Shift+O** for Quick Open. Type a filename, then press Enter to open it or Escape to return to your document. Use the trackpad or wheel over the tab strip to browse crowded tabs. Full paths appear on hover.
- **Double-click a word** to highlight other exact, case-sensitive occurrences. Selecting `id` leaves `order_id` alone. Click elsewhere or edit to clear the shading. Find takes priority. Words can be up to 256 UTF-8 bytes. Large documents highlight as you scroll. The status bar reports the selection’s character and line counts.
- **File → Save All** (⌥⌘S on Mac, Ctrl+Shift+F12 on Windows and Linux) saves eligible named files. A summary lists any tabs needing attention, including untitled drafts, files changed on disk and mixed line endings. Private tabs require an explicit save.
- **View → Show or Hide File Toolbar** toggles quick access to Open, Save and Undo when space permits. Use **View → Customize File Toolbar…** to pin or unpin extra actions. Drag a pinned action onto another to change their order. The window remembers pins when you hide the toolbar or resize it. Widen the window to reveal more actions. **View → Cycle Wrap for Current File** switches that tab between wrapping, no wrapping and the editor preference.
- **Save changes?** identifies which folder a duplicate filename belongs to. Use **Tab** or **Shift+Tab** to reach the message or an action and **Escape** to keep editing. Select and copy paths directly from a warning. Choose **Save** to pick a destination for an untitled file or private draft.
- New profiles start with JetBrains Mono and font ligatures off. Use **Toggle Font Ligatures** to switch the bundled face to [AirEdit Mono](../assets/fonts/README.md), which preserves JetBrains Mono outlines and groups operator substitutions. Installed fonts use their own defaults. AirEdit respects saved font choices. **Word and Character Counts** reports Unicode words, visible character clusters and UTF-8 bytes for your selection, document or current large-file page. Plain Left, Right, Backspace and Delete work across common joined characters in the editor and editable Compare panes.
- **Adjust font size** by holding **⌘** on macOS or **Ctrl** on Windows and Linux while scrolling up or down over the document or comparison. Use **⌘0** or **Ctrl+0** to reset the size.
- **Word wrap** can be switched on or off with the wrap icon in the status bar. The straight arrow means wrap is off. The highlighted arrow curves onto the next line when wrap is on. Wrapping leaves the file’s line endings unchanged. It follows your preference in each eligible pane. Paged documents and files over 32 MiB stay unwrapped. A smaller note beside a large file can still wrap. Toggle Split Editor keeps the focused document and caret when you return to one pane. The close button beside a pane name hides just that pane. Both documents stay open, including their unsaved edits.
- **Change Indentation…** in Commands or the status bar sets the current file to Automatic, Spaces or Tabs. Choose a step from 1 to 16 columns. **Change Tab Width…** sets the spacing of tab stops independently. **Use Project Indentation** reads the current file’s project rules again without changing its text. In Compare, each editable side follows its own document. Use **Tab** and **Shift+Tab** on selected lines to indent and outdent them together.
- **Auto indentation** follows the surrounding code at each caret. **Pair brackets and quotes** can wrap a selection or step over the closing character. Both controls are in Settings → Editor.
- **Toggle Line Comment** uses **⌘/** on macOS and **Ctrl+/** on Windows and Linux. Select complete lines or place the caret anywhere on a line. CSS, HTML, Markdown, XML and JSP use block comments. JSON comments are available only for `.jsonc`.
- On macOS, **Edit → Format** groups document, selection, JSON, SQL and XML formatting. **Format Document** and **Format Selection** use local JSON, SQL and XML formatters. Type **format** in Commands to see the six formatting and indentation actions. The first choice follows the selection in supported files. **Format Document** always formats the whole file. See [keyboard shortcuts](#keyboard-shortcuts) for the defaults. The formatters accept up to 2 MiB per operation. See [language editing](language-editing.md) for examples and limits.
- Use **Navigate Back** and **Navigate Forward** beside the current file path to revisit a jump or a previous document. The defaults are **⌘[** and **⌘]** on macOS and **Alt+Left** and **Alt+Right** on Windows and Linux. Private tabs and paged previews stay out of this history. The dot beside a tab’s close button means it has unsaved changes.
- Click a marker next to a line number to fold or expand its block. Select All includes hidden lines through the end of the file when copying, printing or exporting. If typing, pasting or deleting would replace a folded selection, AirEdit expands it first. Check the selection and repeat the edit to apply it. Click elsewhere or move the caret to dismiss the reminder. Changing tabs cancels any queued scroll movement for the previous file.
- **Search Everywhere** opens with **⇧⌘K** or **Ctrl+Shift+K**. Type to search, or select one of the eight filters with ↑, ↓ and Return. A setting result focuses the control so you can review it before making a change. History is opt-in. Use `history:invoice` to search only saved versions. Choosing a text result selects the match and opens any enclosing folds. [Search scopes and limits](#search-scopes-and-limits) cover larger documents.
- **New Private Tab** opens with **⇧⌘N** or **Ctrl+Shift+N**. A keyhole marks private drafts. They have no recovery. Split shows a second view of the private draft and never picks a hidden private tab as a partner. You can still choose the other file yourself. Leaving a private draft clears its Find and Replace fields and restores the previous regular search. Save exports a regular file. Explicit exports, the system clipboard and external input services can retain text.
- In **Settings → Keyboard Shortcuts**, remap or reset a command. **Global Scratchpad Shortcut** is off by default. Choose N, J or M with **⌥⌘** on macOS or **Ctrl+Alt+Shift** elsewhere. AirEdit opens the primary scratchpad at the end. If you switch apps with the note still open, use the shortcut again to resume at your selection. Escape cancels a pending open, or saves an open capture and asks the desktop to bring your previous app back to the front. If you switch apps while saving, AirEdit leaves that app in front. Switching to another tab ends quick capture and leaves note autosave on. Use **New Scratchpad** and **Switch Scratchpad** to manage other notes.
- **Review Disk Changes** opens an editable draft using the last saved version, your edits and the current file on disk. Independent changes are combined. Use **Keep current**, **Use original**, **Use disk** or **Keep both** for each conflict. You can also edit the draft, undo a choice or invoke **Review Disk Changes** again for keyboard access to the same controls.
- **Apply to tab** rechecks both versions and applies the changes in one undoable step. A selection between two separate edits stays selected. Use **Save** when ready to write the file.
- If the original tab or the file on disk changes during review, choose **New Review** to compare the latest versions. The previous draft stays open as **Earlier**. Its manual edits remain there for reference. **Retry** checks whether the original versions are available again. Use **Save As** for a separate copy, including reviews of autosaved notes and read-only originals. If deleting or inserting repeated lines makes another edit ambiguous, choose which version to keep.
- **Review limits** are 32 MiB and 2,000,000 lines per version, including a 32 MiB limit on the file read from disk. The generated draft can contain up to 36 MiB, 300,000 edits and 2,000 conflicts. Use **Compare with File** for larger changes or if the original is unavailable.
- Original versions over 2 MiB share a 48 MiB allowance for new copies across open documents. If a recovery checkpoint would exceed 384 MiB, AirEdit tries again without those optional large originals. It keeps your draft text in the retry. If that still exceeds the limit, the previous checkpoint stays in place.
- **Settings → Files & Encoding → Automatic clipboard history** starts off in each window. Turn it on to remember Copy and Cut from regular text tabs. AirEdit keeps the last 20 distinct selections of up to 64 KiB each in memory. It skips private tabs and never watches other apps. You can also use **Copy Selection to Local Clipboard History** with the switch off. Choose **Paste from Local Clipboard History…** to filter the list and insert at your cursors. One Undo reverses the insertion. **Clear Local Clipboard History**, turning the switch off or closing the window clears the list. The system clipboard is separate.
- **Paste Special** (⇧⌘V on Mac, Ctrl+Shift+V on Windows and Linux) offers actions based on the copied text. Try it with spreadsheet cells, an SQL query, a timestamp or a log. **Spreadsheet to JSON rows** keeps the first row and leading zeros. **Spreadsheet to JSON records** uses the first row as keys and requires data below it. In a regular editable tab, copy a JSON object or array and choose **Browse JSON to paste a value…**. Open a branch, filter by a key or visible value, then press Return to insert just that value. You can also paste a whole branch. Strings keep their quotes and numbers keep their precision. If text is selected, the value replaces it. Escape cancels and one Undo restores the previous text. The clipboard text and selection can each be up to 2 MiB. Ordinary paste still uses ⌘V or Ctrl+V.
- **Edit CSV or TSV as Table**, **Browse JSON Tree**, **Compare Two New Inputs** and **Choose Layout** are available from Commands. [Browse JSON Changes](#browse-json-changes) finds a changed value by name, path or content. [Compare JSON by key](#compare-json-by-key) matches reordered records. The arrow beside a difference copies that change into the pane it points to. Undo then targets the receiving file. Save each file separately. A comparison refresh leaves the caret and selection alone while you edit by key. A table shares its source file's edits, save and undo. Double-click a cell or press Return to edit it. Shift+Return inserts a line break, Return applies the edit and Escape cancels. **Source** returns to the document.
- In a CSV or TSV table, **Headers** pins the first row as column names while keeping row 1 editable. Use the separator picker to preview comma, tab, semicolon or pipe without rewriting the source. Read-only tables support inspecting and copying cells.
- **Copy and paste in a table** with ⌘C and ⌘V on Mac or Ctrl+C and Ctrl+V on Windows and Linux. Select one starting cell or a rectangle matching the copied rows and columns. AirEdit reads tab-separated cells and keeps line breaks inside quoted values. It rejects pastes that would run outside the table or cross a missing cell. One Undo restores the entire selection. Save writes the changes to the source file. Open a CSV or TSV and select **Edit in Table** beside the path, or right-click the file in Files or its tab. Select **Source** to return to the text. Tables support fully loaded documents up to 128 MiB, 1,000,000 rows, 8,000,000 fields and 1,024 columns. For a paged file over 32 MiB choose **Edit Entire File** first. Paste up to 2 MiB at a time. A selection transfer supports 100,000 cells and individual edited values support 64 KiB.
- Log highlighting is available for `.log`, `.stacktrace` and the Log language.
- Use **Folder Edit Timeline** to preview and selectively restore eligible previous edits. These journals contain readable changed text in the local history directory. Use **Pause or Resume Local History** to control future captures.
- Use **New Window** for an independent editor with the current theme, font and shortcuts. Windows launched from the command line read the last saved view preferences. Each window has its own open tabs. Opening a folder brings up Quick Open. Pass a folder and a file together to show the file beside its folder tree. For a normal launch, AirEdit processes up to 128 path arguments in batches, including aliases. Files that finish loading after you start typing open in background tabs. CLI flags include `--new-window`, `--wait` to exit after the last tab closes, `--stdin` or `-` for up to 8 MiB of UTF-8 input, and `--` before literal paths. Piped input preserves pinned and configured blank tabs. If the session is full, the command exits with status 2. Use `--new-window --stdin` to read the input in a separate window. Ordinary independent windows have their own recovery files. Use **File → Recover Closed Window** or `--recover-window` to reopen the newest available draft from an independent window. Up to 12 additional recovery slots are available. Private tabs, `--wait` windows and `--new-window --stdin` input have no recovery. Save before closing them.
- **Windows Portable ZIP** runs without installation. Use **Extract All** in File Explorer. Open **AirEdit.exe** in the top level of the extracted **AirEdit Portable** folder. The **App** subfolder contains the editor. The launcher keeps settings and recovery in **AirEditData** beside it. Close AirEdit before moving the whole folder, and keep it somewhere private and writable because drafts may contain readable text.

### Preview a paste or selection

Paste as usual. When AirEdit recognizes structured text, choose **Preview format** to see the result alongside your document. **Apply** changes just that range. Undo reverses the conversion separately from the paste. Dismiss the suggestion or cancel the preview to keep the original paste.

- To inspect existing text, select it and choose **Edit → Format → Data Lens** or right-click the selection. With no selection, Data Lens checks for a URL or timestamp under the caret, then falls back to the document.
- Try JSON with two or four spaces, SQL, XML, CSV records, tab-separated spreadsheet cells or a timestamp in local time and UTC. The available actions depend on the text. Previews run locally and require one editable range up to 2 MiB in a regular text buffer.
- Turn off **Settings → Editor → Smart paste** to hide automatic suggestions. Private tabs and macro recording skip them. **Highlight matches** controls the other occurrences shown when you double-click a word.
- In a log view, choose **Errors** for grouped messages and stack frames. Choose a result to jump to its line. For configuration files, **Inspect Configuration** lists masked values. Choose a key to reveal just its line.

### Sort, filter and freeze a table

Select a cell and open **View** in the table toolbar. Use **Headers** if the first row contains column names. Sorting orders numeric values by magnitude. A column filter keeps matching rows. **Freeze column** repeats the selected column beside the row numbers as you scroll. Drag a column boundary to resize it.

Sorting and filtering change the view. Editing a cell still updates its original record in the source. Choose **Show source order** before pasting a block of cells. Switching header interpretation clears the sort and filter.

### Working with the Files sidebar

To create an item, right-click a folder or select it and press **Shift+F10**. Choose **New File…** or **New Folder…**, enter a name and press **Return**. **Escape** cancels before creation. An existing name stays selected so you can correct it without changing the original file. New files open in the editor. A new folder stays selected so you can add something inside it.

From Commands, use **New File in Folder…** or **New Folder…**. AirEdit uses the focused tree item’s directory, then the active file’s directory inside the project, then the project root. Hover over the heading to verify the full path. Enter one name at a time. Folders can be empty. Hidden or ignored items may be absent from Files even after creation. Both commands can be assigned a shortcut in Settings.

Press **⇧⌘E** on Mac or **Ctrl+Shift+E** on Windows and Linux to focus **Filter Files in Sidebar**. An existing custom binding takes priority. If you haven’t opened a folder, AirEdit asks you to choose one. Type part of a filename or path. For example, `src/main java` finds files whose relative paths contain both terms, including files in collapsed folders. The number beside the clear button counts matching files.

Click a folder to move keyboard focus into Files. Use **←** to collapse it or go to its parent and **→** to expand it or enter it. With the tree focused, typing a name starts a new filter. **Space** activates the focused row.

Press **Return** in the filter to open the first match or **↓** to browse the results with the arrow keys. Press **Escape** in the filter or the results to clear the search and restore your folders and scroll position. Press **Escape** again to return to the editor. If you opened a different file while following the active file, the tree reveals that file. Filtering searches indexed paths, so it can’t find files excluded from the workspace index.

Drag the right edge to resize Files. Double-click the divider to fit the widest expanded entry. When space is tight, Files shortens long names and tries to keep the part that distinguishes neighboring files. Scroll sideways to see the full names. **Shift+F10** opens the focused row’s menu without resetting horizontal scroll. Moving to a shorter name brings it back into view. AirEdit remembers the width and whether the pin follows the active file when local sessions are enabled. Narrowing the window temporarily limits the width.

Click a folder name in the path above the editor to search that folder and its subfolders. You can also right-click it and choose **Quick Open Here…**. Click the filename for Git History, Compare and Copy Path. If the path is shortened, click the ellipsis to choose a parent folder.

To compare any two files, right-click the first file in Files or its tab and choose **Select for Compare**. On the second file, choose **Compare with “…”** using the first file’s name. The first file appears on the left. Neither file needs to be open first. AirEdit uses live edits from open tabs and leaves saving to you. **Clear Compare Selection** removes the mark. Changing projects clears it too.

For keyboard access, focus Files with **F6**, select a file and press **Shift+F10**. You can also run **Compare with File** in Commands. The marked file appears first if it differs from the active file. Filter by folder or filename and press **Return**. **Compare with Active File** puts the active document on the right.

Use **Open to the Side** to read or edit both files without a comparison. If there are already two panes, the file replaces the opposite pane. Its previous document stays open in a tab. **Copy Relative Path** copies a file or folder path from the project root.

Use **Browse Current Path…** (⇧⌘J on Mac, Ctrl+Shift+J on Windows and Linux) to choose a parent folder with the keyboard. Return opens the selected folder’s file list. Escape returns to the editor. Regular Quick Open still searches the full workspace. If you already assigned this shortcut, your custom binding takes priority.

In Files, right-click a folder or select it with the arrow keys and press **Shift+F10**. Choose **Find in Folder…** or **Replace in Folder…** to limit the search to that directory. Changing folders keeps the text you typed and clears the previous preview. Run Preview again before applying changes. The same menu offers **Quick Open Here…**, **Copy Path**, **Refresh Files**, **Fit Sidebar to Contents** and **Reset Sidebar Width**. Refresh updates both Files and Quick Open.

In short windows, Compare and JSON Tools may have room for just one search panel. Starting a search inside the tool temporarily hides the folder results. Close the tool search to bring them back. If you shrink a window while typing in the folder search, that field keeps focus.

### Find and review changes from the keyboard

Open **Find** with **⌘F** on macOS or **Ctrl+F** on Windows and Linux. For **Replace**, use **⌥⌘F** or **Ctrl+H**. Press Enter for the next result or Shift+Enter for the previous one. Escape returns focus to the pane.

If Find would cover a match, AirEdit moves the text below the search field. Previous, Next and Close stay in place until you dismiss Find. In split view and with word wrap, Find starts above the text. Replace affects the active pane.

In **Compare**, choose **Left** or **Right** to search that file. Unified shows the match in the combined view. Switch to **Side by side** to replace text in an editable file. In **JSON Tools**, search either **Input** or **Output**. Replacements edit Input only. The formatted result refreshes from the edited input.

The headers in **Split** and **Compare** show each file’s path within the workspace and, when space permits, its own line and column. If two files have the same name, look for the folder after the dot. Click a header to focus that editor or right-click it for the file menu. The disk button saves just that side. **Close comparison** leaves both source tabs open.

In Compare, **red ≠** marks a pair of lines with different text. **Green ±** counts lines found on just one side. A minus marks a left-only line, a plus marks a right-only line, and a dot marks the gap opposite it. These colors also apply to Unified. Git patches keep the usual red deletions and green additions.

Compare updates automatically after edits. Choose **Rescan** next to **Swap sides** to check both current buffers immediately, including unsaved edits. In a narrow window, look for the circular arrow. The result uses the active rules, including **Ignore whitespace**. A rescan never reloads from disk or saves either file.

In a side-by-side comparison, **F7** and **F8** move to the previous or next change. If you put the caret in unchanged text, navigation starts from there in that pane. Use **Shift+F7** to copy the selected change left and **Shift+F8** to copy it right. The counter sits between Previous and Next. Hover over a toolbar or transfer arrow to see its current shortcut.

When you scroll between distant changes, the counter shows a total such as **3 changes**. Neither copy shortcut can change a block hidden above or below both panes. Use **F7** or **F8** to select the previous or next change from where you scrolled, even after **Swap Sides**. Check the highlighted row and the counter, such as **2 of 3**, before copying.

To change these keys, go to **Settings → Keyboard Shortcuts → Remap a shortcut** and search for **Compare**. You can also assign keys to **Rescan**, **Swap Sides** and **Ignore Whitespace**. Choose **Use profile default** to reset one command. The Compare shortcuts work while a comparison pane has focus. In a search or key field, return to the pane first. On macOS the **Compare** menu shows the current assignments. While typing in Find or Replace, Undo edits that field. Click a center arrow to copy a change directly. If a pending copy stops because you left Compare or changed the selection, return to the pane, check the change and copy again.

To copy just a price when the quantity changed too, right-click the underlined digits in **Side by side**. Choose **Copy Underlined Text to Left** or **Copy Underlined Text to Right**. You can also put the caret on the underline and press **Shift+F10** or the **Menu** key. Check the destination and use Undo there if needed. AirEdit leaves saving to you. The center arrows and **Shift+F7/F8** still copy the whole block.

The narrow overview marks changed lines in red and one-sided lines in green. When you copy a difference, look for the check on the receiving side. Use **Rescan** to refresh the comparison after editing.

Pan horizontally in either pane, use Shift+wheel or drag either horizontal scrollbar to move both views together. Each side stops at its own edge. Jumping to a difference can reveal different columns to keep both changed values visible. If AirEdit scrolls to reveal a matching pair and asks you to review it, both files are still unchanged. Check the values and repeat the copy action to apply it. To change only one underlined value, use its menu. A whole block may include other edits outside the window.

Side by side and Unified show underlines on corresponding lines in a change, including consecutive rows. A stronger line marks the selected change. AirEdit pairs lines only when each side has the same number of rows and each line fits within 32 KiB. Dense edits can share one underline. When the whole line changes, use the block controls. On a wide line, navigation brings the first marked text into view. A short line brings you back to the left edge.

If two files have the same name, look for the folder beside each name. Click a pane header to focus that file, or right-click for its tab menu. The underline shows the active file. A dot marks unsaved edits.

**Swap sides** moves each file with its caret, selection and scroll position. It keeps the same difference selected when both source ranges still match. If repeated text makes the new comparison ambiguous, select the difference again before copying.

In **Unified**, press ↑ or ↓ to read one line at a time. The outlined gutter marks the current row. The footer shows **Added** or **Removed** with its source line number. Unchanged lines show both numbers. Press F7 or F8 to move to the previous or next change. Page Up and Page Down move by a screen, and Home and End reach the first and last lines.

When you scroll through unchanged lines in a text comparison, the toolbar shows the total, such as **3 changes**. Copy arrows return as a difference comes into view. **Next change** and **Previous change** start from the visible text. Switch between **Unified** and **Side by side** to keep reading the same section. Scroll horizontally on either side to pan both files together. A shorter pane stops at its own edge. Keyboard focus stays where you left it.

On a Mac trackpad, you can scroll part of a line in the editor, with or without word wrap. In **Compare**, both panes and their transfer arrows follow small movements together. The matching side pauses over lines that exist in only one file. Comparisons by key keep each file’s order and scroll independently on the vertical axis.

You can keep typing while **Compare** reads two open documents. AirEdit refreshes any side you edit and waits for the latest differences before enabling transfers. Press and release the arrow beside a change to copy it into the other pane. To cancel, release away from the arrow. After a line copy, typing continues at the end of the last copied line. **Undo** acts on the receiving pane. Save each file separately.

In **Find in Files**, enter a search and press Return. With results available, press ↓ in the search field to enter the list. Use ↑ and ↓ to move, ← and → to collapse or expand a group and Return to open a result. AirEdit selects the first match on that result row. An ellipsis marks omitted text on a long line. Highlighting follows the match in the original file, even if the preview shows a tab as a space or a line break as ↵. If the file changed, run the search again to refresh the positions.

In **Review Changes** or **Review Undo**, press → on a file to inspect individual lines or blocks, ↑ or ↓ to move and Space to change the selection. Use ← to return to the file list. Pressing Space on a file changes the entire file selection. Check the counts on the **Save** or **Undo** button before confirming. Escape closes the panel.

Open **Folder Edit Timeline** from Commands and search by filename or UTC date. Each batch shows the number of recorded changes. For edits spanning several files, a filename search brings the matching file into the label. Select a batch to preview what can still be restored. Escape cancels a pending review.

AirEdit can follow repeated edits and multiline blocks past unrelated insertions or deletions. **Moved lines** start unchecked. The preview shows the current position, the recorded line when it differs and nearby text to help distinguish repeated edits. Check the desired changes and choose **Undo**. AirEdit rechecks the remaining edits and leaves them unchecked. If a match is missing, duplicated unexpectedly or out of order, or an immediate neighbor changed, AirEdit skips the affected file. Older block journals and edits beyond the matching limits rely on fixed positions.

A return mark represents a line break. Previews show up to 4,096 UTF-8 bytes per side of a block. With local history enabled, the timeline retains up to ten batches of up to 4 MiB each. **Undo Last Folder Edit** can restore a whole eligible batch in the current session, including when it exceeds the journal limit.

### Preview project formatting

Use **Edit → Format → Choose SQL Dialect…** to set Generic SQL, PostgreSQL or SQL Server for the current tab. Format Selection, Format Document and the formatting preview use that choice. Recorded SQL actions remember the dialect. Select an individual SQL statement before running Format SQL inside a PL/SQL routine.

**Tools → Validate YAML or TOML** checks syntax locally on documents up to 2 MiB. The first problem moves you to the line and shows its column. YAML validation checks syntax and duplicate simple scalar keys. It stops at 100 nested levels or 300,000 parsing events. Neither check validates your application's schema.

**Tools → Inspect Configuration · Masked Values…** covers the editor and lists up to 2,000 simple key names and line numbers in YAML, TOML, INI, environment, properties and configuration files. Search by key. Selecting a row or pressing Escape returns to plain source, where the values are visible. This visual mask leaves the file and its normal history and recovery behavior unchanged.

Use **Edit → Format → Preview Formatting…** on a JSON, SQL or XML document up to 2 MiB. Select a region first to preview just that section. Compare shows the proposed version alongside your source. Opening the preview leaves your source untouched.

Choose a language and run **View → Remember or Reset Folder Language…** to map the extension in this folder. Run the command again to remove the rule. **Tools → Browse XML Outline…** opens a searchable list of elements. Pick one to jump to it. **Tools → Validate JSON** checks JSONC without changing its comments and validates JSON Lines or NDJSON one record at a time. Select one of the first 100 reported errors to locate the record.

Opening a normal text file reads matching EditorConfig indentation rules in the file loader. Those rules affect new edits and tab display. Use the indentation control in the status bar or **Edit → Indentation → Change Indentation…** to switch between tabs and spaces. **Change Tab Width…** adjusts the display of hard tabs from 1 to 16 columns while keeping the indentation step. **Use Project Indentation** rereads the saved file’s rules. Neither command rewrites text. With four-column steps and eight-column hard tab stops, pressing Tab twice in leading whitespace now produces one tab. Undo restores the intermediate four spaces.

When regular Open or Compare cannot read an unmarked file as UTF-8 text, AirEdit tries the matching project `charset` for Latin-1, UTF-16 LE or UTF-16 BE. An explicit encoding, a byte-order mark or readable UTF-8 takes precedence. Use **Open with Encoding** if the bytes could be read more than one way. Folder searches skip this lookup and recovery keeps the recorded encoding. Automatic paging above 32 MiB supports UTF-8 only. For other encodings use an explicit choice within the 128 MiB input and decoded-text limits.

Run **Apply EditorConfig in New Draft** on a saved document up to 2 MiB. The command uses your current text, including unsaved changes. Continue typing to cancel an outdated result. A successful preview opens a separate draft only if the text, encoding, line endings or indentation would change. When no width is specified, `indent_size = tab` uses the document’s current tab width. The source stays untouched. Use Save As to keep a copy.

The preview reads small local .editorconfig files and supports indentation, trailing whitespace, final newline, line endings, Unicode encodings and Latin-1. A Latin-1 preview stops if the result contains characters it cannot save. Section matching covers nested alternatives, escaped names, filename classes and signed 64-bit numeric ranges. AirEdit checks up to 32 parent directories and 512 sections, with 64 KiB per configuration file and 4 KiB per pattern. Ranges are matched without generating every number. It does not run project code or automatically format on save.

### Check spelling

Choose **Edit → Check Spelling…** on a regular editable document. Select up to 32 KiB for a shorter review. AirEdit looks up `spelling_language` in the saved file’s project when you open the picker. For example, `spelling_language = en-GB` recommends the British English dictionary on a Mac that has it installed. Type a language name or code to filter the list. If a requested regional dictionary is unavailable, the picker offers a local UTF-8 word list instead. You can also choose a word list on Windows and Linux. Use one word per line, up to 4 MiB and 400,000 entries.

## Saving and comparing documents

- Typing reuses the last UTF-8 cursor position, and the gutter follows the display's line count. Rapid vertical wheel events share a frame. While you edit, AirEdit copies unsaved drafts in short steps and writes the recovery file in the background. A completed checkpoint replaces the previous one. A private tab is never included. On Quit the window stays responsive while AirEdit finishes saving the session. Type again to keep the window open.
- **Save** and **Save As** let you keep typing while the file is written. The saved version contains the text from when you pressed Save. Later edits keep the unsaved dot. Press Save again to queue the latest version. Both sides of Compare can save independently. For another Save As or private export, wait for the current write to finish.
- Closing a tab during a save waits for that revision. New edits keep it open. If a large edit interrupts a save or the selected encoding cannot represent the text, the original file stays intact. Check the message and save again. Finish file and folder writes before quitting.
- UTF-8 files over 32 MiB open in pages. Use **Edit Entire Large File** in Commands or the page toolbar to edit, undo, redo and save up to 128 MiB. **Compare with File** loads the full document on each side. Finish any outstanding page edits first. Both the page copy and whole-file editor keep the current selection and caret. If you navigate to a different page during loading, run the command again there. For files above 128 MiB the toolbar offers **Edit Page**. The footer shows the current page, total pages, caret offset in the file and the line endings on that page. Hover over the page number for the byte range.
- Text Compare allows 128 MiB and 8 million lines per side. In side-by-side mode, scroll horizontally to edit a field in a very long row directly in either pane. For large fixed-width exports, Compare stores repeated columns once per block. You can still edit both originals. For large imports, Compare looks beyond nearby rows to keep later changes separate. Above the syntax highlighting limit, side-by-side Compare shades visible changed rows in unwrapped text without allocating a style buffer for the entire file. Adjacent edits or ambiguous repeated text can still form one block. Inspect the highlighted block before copying it. Use Unified for a read-only view with both line numbers, then switch to Side by side to edit or transfer changes. The 288 MiB open-text budget covers all tabs. Compare reuses unchanged blocks and line indexes across large text snapshots. Memory for snapshots, line offsets and undo is separate from the open-text budget.
- **Complete Symbol** can suggest nearby identifiers from the active document without a server. With a configured server it uses server suggestions. **Append Named Macro** adds saved steps to the current recording after recording stops. Replay the combined sequence or save it under another name. **Rename Named Macro** keeps the assigned shortcut.
- Folder review shares 20,000 additional preview rows across a scan. Select individual rows for fully displayed, line-aligned replacements. A multiline undo can be selected by block. Truncated previews still use file-level selection.
- In Split or JSON Tools, drag the divider to give one pane more room. In Compare, drag the six dots above the copy arrows. Double-click the grip to balance the panes. Swapping sides keeps the wider pane with its file. JSON Tools remembers separate widths and heights while the tab stays open.
- From Commands, choose **Enlarge Active Pane**, **Shrink Active Pane** or **Balance Panes**. On macOS these are also in View. Assign keys in Settings → Keyboard Shortcuts. **Reduce Motion** makes pane adjustments, tab changes and panel transitions immediate.
- Use the arrow keys in a dropdown or type the first letters of an option, then press Return. Repeating a letter cycles through matches. Escape closes the menu and returns focus to the previous control.

## Navigating the workspace

Open Commands with **⌘⇧P** on macOS or **Ctrl+Shift+P** on Windows and Linux. Type the bold command names to use these features.

### Explorer and Settings

In Files, the first header button alternates between **Collapse all folders** and **Expand all folders**. The target button reveals the active file and follows tab changes. Click it again to stop following. **Pin Tab** keeps a tab in place. Filter files directly below the heading. The scrollbars appear independently when the visible tree overflows. Use the wheel, trackpad, Shift+wheel, or drag the scroll thumb. Opening the sidebar with following enabled reveals the selected path after layout.

Press **F6** to move to the next visible pane, or **Shift+F6** to go back. This works in Files, each side of a split or comparison, Find, Find in Files and the Git views. In a comparison by key, press **F6** in the right pane to visit the rule fields. JSON includes the array path. CSV and TSV start with the record key. On keyboards with media keys you may need Fn. You can reassign **Focus Next Pane** and **Focus Previous Pane** in Keyboard Shortcuts.

In a split, each file has a compact header with its path and a dot for unsaved changes. Line and column appear when there is space. Closing either pane keeps both files open. When you show those files again, each returns to its previous caret and scroll position. Two views of the same file share the focused pane’s position when you close the split.

Use **Files → Close Folder**, **File → Close Folder** or the root folder’s context menu to clear the navigator. This keeps documents and unsaved edits open. Hiding the sidebar instead keeps the folder attached.

Windows batch scripts with `.bat` and `.cmd` extensions are recognized automatically.

In Files, the filled row marks the open file. An outline shows the keyboard cursor. Use ↑ and ↓ to browse, ← to collapse a folder or go to its parent, and → to expand it or visit its first child. Home, End, Page Up and Page Down move further. Press Enter to open a file, Shift+F10 to see its actions, or Escape to resume editing.

In **Edit CSV or TSV as Table**, use the arrow keys to move. Hold Shift to select a rectangle. The outlined cell is the one that **Edit Cell**, Enter or F2 will edit. Tab continues on the next row and Shift+Tab goes back. Home and End jump within a row. Hold Command on macOS or Ctrl on Windows and Linux with Home or End to reach the first or last cell. Copy uses the rows and columns in file order, even if you selected them backwards.

In a trusted repository, use **Git History** to review commits or **Changes** to prepare a commit. Use the arrow keys to browse and Enter or Space to open a commit or file. F6 moves between lists, the diff, the commit message and the search or filter field.

- In **Git History**, choose a branch, filter the list or open history from a file to follow that path. If you start from **Changes**, select the file and click the branch name. History opens on **All files**. Choose **Current file** to follow the selected path. Browsing another branch leaves your checkout alone. Each changed text file shows added and removed line counts. Click the short commit ID to copy the full ID from the details pane. In the commit list, press ⌘C or Ctrl+C to copy the outlined commit’s ID without opening it. Click **Changed files** to give the patch more room.
- In **Changes**, click the **Staged** or **Unstaged** heading to fold the list. Left collapses the current group and Right expands it. The patch stays visible. If its file is hidden or another file has the keyboard outline, staging that file or hunk stays disabled until you select it again.
- To stage part of a modified text file, click **Stage hunk** beside that section of the diff or focus its header and press **Shift+Return**. Open the staged version and use **Unstage hunk** or the same shortcut to reverse it. If the patch has changed on disk, refresh and review it again. For additions, deletions and binary files, use the file action. **Unstage File** also works before the first commit.
- **Filter changed files** matches any part of the path, ignoring case, across pages of 1,000 entries. Press Return or Down to browse matches, or Escape in the field to clear the filter. With the list focused, use Shift+← and Shift+→ to change pages. Refresh to pick up changes made in another app. Git output is limited to 2 MiB per command.
- **Stage All** includes unstaged files across all pages. **Commit** includes staged files across all pages. If your filter hides files that either action would affect, AirEdit disables that action. Clear the filter and review the files before continuing.

**Settings** opens over your current document. Click outside the card, use the close button or press Escape to return. **Editor** contains inline switches for wrapping, indentation, pairing, guides and whitespace. **Appearance** contains the font picker, size, line spacing, theme, density and reduced motion.

### Review and recover folder edits

Editable result tabs in the main session keep their source paths, row mapping and draft text on disk across restarts. Save the results tab to review. AirEdit checks the originals before writing. If a source changed, keep the draft open and run a fresh search.

Use the checkboxes beside changed lines to apply part of a file. Save the same results tab again to review the remaining edits. Single-line replacements and macros with aligned lines support line selection when the preview shows every changed line. Truncated and multiline file previews use file selection.

Click **Review Undo…** after applying changes, or choose **Undo Selected Folder Lines…** in Commands. Select lines or multiline blocks and press **Undo**. You can review the remaining changes again. Session review supports up to 20,000 changed lines or blocks per file and 8 MiB of changed text per batch. Closing the window ends the temporary session. Eligible batches remain in **Folder Edit Timeline** across restarts when local history is enabled.

### Save a comparison or macro

- Open **Comparison Rules…** in a file comparison. Save a completed JSON, CSV or TSV comparison by key. Choosing its name reapplies the format, array path, key and ignored fields to the current pair of files.
- After recording, choose **Save Recorded Macro…** and **Assign Macro Shortcut…**. Bind a digit from 1 through 9 with ⌥⌘ on macOS or Ctrl+Shift on Windows and Linux. **Run Named Macro…** edits the selection or active document. **Load Named Macro…** also makes the steps available for folder review.
- The main session stores up to 32 named macros and 32 rules, each up to 64 KiB. Saved replacements and search terms are readable in the local session file.

## History and batch edits

### Recover a single change

Right-click a named file tab and choose **Local History**. Choose a UTC timestamp. The left pane shows the previous contents in read-only mode. The right pane shows the current buffer, including unsaved edits. Drag along **Snapshots** and release to load a version, or focus the timeline and use the left and right arrow keys.

Click a changed line that has a corresponding line in the saved version. Check the proposed change beside **Restore only this line**. For example, you can restore a price from 224 to 187 while keeping the new destination on the adjacent line. To take the entire changed block, use **Copy to Right**. Undo reverses the transfer. Save writes the result. An empty prior version can restore a deletion.

AirEdit captures the contents of an existing file before overwriting it in the main session, including ordinary folder edits. Local history works outside Git. It keeps up to 20 versions per path, 1,000 total and 64 MiB of text across files. Files larger than 4 MiB and automatic scratchpad saves are excluded. Stored versions contain readable text in the per-user state folder, normalized to UTF-8 and LF. Versions follow the original path. **Pause or Resume Local History** controls future captures. **Clear Local History for This File** removes the selected file’s saved versions.

### Change several files from one tab

1. Run **Find in Files**, select a folder and run Find. Choose **Edit Results** at the bottom of the results panel. Matching lines appear once per source line, even when the same word occurs twice.
2. Edit the text after each vertical separator. Keep the file and line prefixes, row order and row count intact. The editor checks each row against the original file and byte span. Use normal typing, multicursor, undo, or Replace All. Save opens **Review Changes**. **Save As** exports the result sheet separately.
3. Click a file to inspect its changes. Uncheck files to exclude them. **Back to edits** returns to the sheet. The **Save** button states how many changes and files will be written. Review checks revisions, disk versions, original text and encoding. A changed source needs a fresh search. A partially applied sheet also needs a fresh search for the remaining files.
4. **Undo Last Folder Edit** restores the last batch from a private temporary file during the current session. Undo preflights all affected files and refuses stale content. Each write is atomic per file. A disk error can stop a batch partway through. The app reports how many files were written.

Editable sheets support single-line matches, up to 20,000 rows or 4 MiB of result text. When the search includes unsaved edits, **Edit Saved** creates a sheet only from saved results. Save the other tabs and search again to include them. Mixed line endings are excluded from folder writes. Use the normal folder replacement preview for multiline transformations. Use **Save As** to keep a standalone copy of the sheet.

### Compare files and review evidence

- **Compare Folders** scans two directories on a worker. Filter the path list for changed, left-only, right-only or moved files. Choose a changed text pair for side-by-side editing and transfer, or a one-sided file to open it. Move candidates have identical content. Hidden and ignored entries are excluded. The scan limits each side to 15,000 files and uses a 512 MiB total hashing budget with 32 MiB per hashed file. The summary reports unchecked pairs.
- **CSV by key** and **TSV by key** are in the comparison mode picker. Use a column from the header as the unique key and list ignored columns separated by commas. AirEdit matches reordered rows and headers, handles quoted fields, and transfers individual cells or complete missing rows. Both sides need the same headers. The limit is 16 MiB and 1,000,000 cells per side, with up to 20,000 changes.
- **Explain Selected Difference** opens a local report with the before and after text, line numbers, and the identity and ignored fields for keyed changes. **Preview Redacted Difference** replaces text matching your regex with repeatable aliases across both sides. Inspect the preview before sharing. Only matched strings are masked. The original files stay on disk and you control what is copied.
- In **Follow Log File**, pin a baseline then use **Counts** or **Compare Log Error Counts**. AirEdit normalizes timestamps and request, trace and span IDs. The report shows changed counts and sample lines from each window. Rotation and clipping affect these numbers.

### Repeat an edit

Use **Start Recording Text Edits**, run Replace All and text transformations such as Trim Lines, Sort Lines or Uppercase, then **Stop Recording Text Edits**. Recording captures up to 32 supported steps for this session. **Replay Recorded Edits** applies them to the selection or entire buffer in one undo step. **Review Recorded Edits in Folder** uses the open project and a filename glob such as `*.txt`. Inspect the preview and choose which files to write. Each input and intermediate result is limited to 2 MiB. Folder previews retain at most 16 MiB of transformed output.

### Workspaces, large files and language tools

- **Save Named Workspace** remembers named tabs, cursor offsets, active file, folder, split companion, layout and toolbar order. It also remembers an eligible pair of files in Compare. If prompted, include the current Find text only if you are comfortable saving it as plain text on this device. **Open Named Workspace** adds these files to the current window. Existing edits stay open. Up to 25 named workspaces are stored with the local session. **Delete Named Workspace** removes the saved tab list.
- **Edit Current Large File Page** opens an editable copy of the visible UTF-8 page. Save from that tab to confirm **Apply Edited Page to Large File**. AirEdit streams the original prefix and suffix with the changed page into a temporary file and checks the original disk stamp before replacement. This needs free disk space for the new copy. Mixed line endings on the edited page block application. Undo in the copy affects that tab only. Use a backup to recover a previous large file. A restored draft or Save As produces a standalone page copy.
- **Choose Language Server** selects an installed executable for the current language and session. **Go to Definition**, **Complete Symbol**, **Language Diagnostics**, and **Preview Rename Symbol** run on demand for saved files up to 8 MiB. Only run a language server you trust with the project and current buffer. AirEdit requests confirmation, uses local standard input and output, and stops the server after the request or ten seconds. Support depends on server capabilities. This release accepts plain-text completions, project-local definitions, pushed diagnostics and single-file rename previews. Review the proposed rename in Compare and transfer the desired changes. No language server is bundled.

## Navigating crowded tabs

When filenames match, AirEdit adds the folder that distinguishes them. For example, `api/src/lib.rs` and `web/src/lib.rs` appear as **lib.rs · api** and **lib.rs · web**. The tooltip shows the full path of a regular file.

The tab bar fits each filename and leaves room for the unsaved dot, so the close button stays in place as you type. A long comparison tab keeps the compare icon and shortens its title around the part that distinguishes the files.

When tabs overflow, **Switch Tab** appears beside the **+** button. Swipe horizontally on the trackpad to browse the single row without changing the active file. Turn the mouse wheel over the tab bar to move one file at a time. Diagonal trackpad gestures follow the stronger direction. Switching to the next file just beyond the edge slides it into view. **Reduce Motion** makes the switch immediate.

Drag a tab by its name. A vertical line shows where it will land. Hold near the left or right edge to reach files outside the window. Move closer to the edge to scroll faster. You can drop after the last file in the empty space beside it. Press Escape or release outside the strip to cancel. Pinned tabs stay together. Moving a background tab keeps your current document active.

Open **Switch Tab** at any time with **⇧⌘A** on macOS or **Ctrl+Shift+A** on Windows and Linux. You can change the shortcut in Settings. The picker starts on the current tab and shows pinned and unsaved states. Search by name or type a folder and filename in either order, such as `web orders`. Use the arrow keys and Return to select a tab or Escape to cancel. Private tabs hide their folders.

- **View → Tabs → Toggle Recent-First Switching** puts recently used tabs first in Switch Tab and Ctrl+Tab. Turn it off to follow the tab strip again.
- Cycle forward using **Ctrl+Tab** on all platforms, **⌘ + grave accent** on macOS or **Ctrl + grave accent** on any platform. Add **Shift** to go backwards. The grave accent shares the tilde key on a US keyboard. The operating system may reserve that combination for switching windows.
- The command palette also lists **Next Tab** and **Previous Tab**. Selecting a different document brings its tab into view.

## Match reordered records

Open **Compare with File** or **Compare Two New Inputs**. In the comparison layout menu, choose **Suggest matching keys…**. You can also search for **Compare · Suggest Matching Keys…** in Commands. Type to filter while the check runs, or press Escape to cancel.

- AirEdit looks for a column or property with a distinct, nonblank value in every row on both sides. Both files must share some values. A result such as **9,999 of 10,000 paired** counts matching keys against the larger set. Paired records can still have different prices or other changed fields.
- Choose a field to compare all properties. Choose a separate **Ignore** option to skip the listed fields, such as timestamps or request IDs. Nothing is excluded automatically. The picker supports up to ten keys and lists any optional exclusions alongside them.
- In JSON, check the path beside the key. The picker considers a root array or arrays reached through objects. It skips arrays inside other arrays. A key compares the selected record set only. Review the rest of the file in text mode.
- Both CSV or TSV inputs need a header with the same unique names. Column order may differ. Suggestions support up to 512 columns, up to 512 properties per JSON record and up to 16 MiB per input. To enter another field yourself, select **CSV by key**, **TSV by key** or **JSON by key**.

## Browse JSON changes

Open two JSON documents in **Side by side**. In Commands (⌘⇧P or Ctrl+Shift+P), choose **Browse JSON Changes**.

1. Search for a key, the old or new value, or a path such as `orders[317].price`. Array positions start at zero. A key containing a dot uses brackets, as in `order["unit.price"]`. Search covers every page of the current branch. Use **Previous page** and **Next page** for more than 100 results.
2. Press Return to open a branch or show a result. With an empty search field, use → to expand and ← to return to the previous level. **Select this branch** highlights the entire object or array. Escape closes the picker.
3. To copy a single field, right-click its highlighted value or press **Shift+F10**. Choose **Copy JSON Value to Left** or **Copy JSON Value to Right**. Both values must be on single lines within the same text change.
4. To copy an entire nested object or array, open it and choose **Select this branch**. Right-click inside the highlight or press **Shift+F10**, then choose **Copy JSON Branch to Left** or **Copy JSON Branch to Right**. The branch must exist on both sides. It can span several changes. AirEdit copies the source formatting inside the branch and leaves surrounding fields untouched.

Keep the start of each selection visible while copying. The center arrows and **Copy Block** always apply to a text change. **Undo** applies to the receiving file. Save each file separately.

The browser ignores object property order and whitespace between tokens. It pairs arrays by position. For reordered arrays, use [JSON by key](#compare-json-by-key). The browser accepts valid JSON with unique property names, up to 2 MiB combined, 100,000 visited values and 64 levels. Text Compare has its own larger limit.

## Compare JSON by key

Open **Compare with File** and choose **JSON by key** in the layout menu.

1. Leave **Array** blank for a root array, or enter an object path such as `/data/orders`. Both documents use the same path.
2. Enter a unique **Key** such as `orderId`. String and numeric keys are distinct. Duplicate and missing identifiers block transfers.
3. Enter comma-separated top-level fields such as `timestamp, requestId` in **Ignore**. Reordering records and changing object property order have no effect. Nested arrays use positional matching. Numbers are compared by their source spelling.
4. Use F7 and F8 to jump between changes. **Copy to Left** or **Copy to Right** transfers the selected JSON value into the original document. Added or removed properties and records transfer as a complete property or record, including any ignored fields inside a new record. Missing items append at the destination. Undo reverses the transfer. Save each side separately.

Keyed comparison accepts up to 16 MiB per side, 250,000 comma and opening delimiter bytes per side, and 20,000 changes. Standard text comparison uses a 128 MiB per-side limit.

## Reading and investigation

Open the command palette with ⌘⇧P or Ctrl+Shift+P.

- AirEdit checks common document, archive and media signatures before opening them as text. Choose **Inspect bytes in Hex Viewer** to examine the file on disk. RTF also has an explicit source option. For recognized documents and media with matching extensions, **Open in default app…** asks for confirmation. On macOS, **Preview in Quick Look…** is available for eligible documents, audio and video. Other apps control playback and editing.
- Choose **Preview image** for a read-only PNG, JPEG, GIF or WebP snapshot. Drag to pan, use **+** or **−** to zoom and press **0** to fit. You can also zoom with ⌘+wheel on Mac or Ctrl+wheel on Windows and Linux. Previews use the first frame and accept up to 16 MiB and 12 megapixels, with a maximum edge of 8,192 pixels and a decoder memory budget. Integer PCM WAV files up to 16 MiB offer **Preview waveform**. No playback starts in the editor.
- In an SVG source tab choose **Tools → Preview SVG** for a read-only snapshot of the current text, including unsaved edits. It supports static shapes, gradients and clipping up to 512 KiB, 4,096 elements and 48 nested levels. Text, scripts, linked resources, filters and embedded images are unsupported. Up to four media previews can stay open. Close the preview to return to editing.
- **Open Hex Viewer…** opens a separate, read-only tab on the file on disk. You can also right-click a file in **Files** and choose **Open in Hex Viewer**. When a file can’t be decoded, **Open with Encoding…** lets you retry the same file without browsing again.
- In Hex Viewer, choose **Hex** to find bytes such as `41 49 52 00 FF`, or **Text** to find exact UTF-8 text. Press Enter for the next match, Shift+Enter for the previous match and Escape to cancel a search. **Go to Byte** accepts decimal offsets or hexadecimal offsets beginning with `0x`. Both start at zero.
- Click in the hex or ASCII column. Drag or hold Shift with the arrow keys to extend a selection. **Copy Hex** copies up to 64 KiB as hex pairs. **Text Dump** opens the visible bytes as a separate text report.
- **Follow Log File…** tracks a text log on disk. Filter by literal text or enable **Use regex**. Turn off **Follow latest** to keep your scroll position while the log updates, or choose **Pause** to freeze the snapshot. Pin a baseline, then choose **Compare** to review both snapshots or **Copy new** to copy additional matching occurrences. The last 512 KiB and 5,000 matches define the window. **Find in File** opens a separate search across the file on disk. A matching line that has already scrolled out can affect the count.
- **Markdown Preview** switches between Source, Split and Preview for headings, lists, tasks, quotes and code. MDX components remain source text. The preview accepts up to 1 MiB.
- **Open Scratchpad** autosaves a local Markdown note in the session folder.

## Checking for updates

Choose **Check for Updates…** in Commands or **Settings → Advanced**. On macOS you can also use Help. The main window checks daily by default. When a newer stable release is available for your platform, **Update available** appears in the status bar. Turn off **Settings → Advanced → Check daily for updates** to check manually. In 1.0.0 the switch started off. Upgrading enables checks for old profiles with no recorded check. **Release Details** opens the matching GitHub release, **Download** opens the AirEdit downloads page, and **Later** dismisses the notice. You decide when to download and install.

Checks use the system copy of curl to request a small [release metadata file](https://astricx.com/airedit/updates.json). The server sees an ordinary network request, including the IP address. The app sends no device ID, document data, account, OS or installed version. Matching happens locally. Editing works offline and when curl is unavailable.

## Desktop targets

AirEdit runs from source during development. See [the planned packages and verification steps](releases.md) for macOS, Windows and Linux.

## Run locally

With a Rust toolchain installed, run from source on your current platform.

```sh
cargo run --locked
cargo run --locked -- --demo
cargo run --locked -- notes.md config.toml
```

Rust 1.89 or newer and CMake 3.28 or newer are required to build FLTK from source. On macOS use the Apple command-line tools. On Windows use x64 MinGW and the Rust GNU host toolchain. On Linux use a C++ compiler, pkg-config, and the X11, Pango, and Cairo development libraries. The Linux build uses X11 and works in a Wayland desktop that provides XWayland.

The [native display helper](../src/buffer/binding.cpp) builds against the pinned FLTK headers when available. It accelerates large tab switches with and without word wrap and draws change backgrounds for large comparisons. Without matching toolkit headers or a compatible runtime ABI, the editor uses the standard buffer attachment and retains the gutter markers.

## Icons and attribution

AirEdit uses a folded blue, indigo and violet asterisk with a hexagonal opening on a white tile. `scripts/app-icons.py` generates the platform sizes from `assets/app-icon/source.png` with Pillow and macOS `iconutil`.

Hugeicons provides the controls. Material Icon Theme provides file icons for tabs, Quick Open, and folder replacement results. AirEdit embeds and caches the selected SVGs through FLTK. [Icon sources and licenses](../assets/icons/README.md)

Open **Third-party Icon Licenses** from the command palette to read the full notices. On macOS the same command is in Help, and the app bundle includes copies of both files.

AirEdit is based in part on the work of the [FLTK project](https://www.fltk.org/). JetBrains Mono NL and AirEdit Mono, derived from JetBrains Mono Regular, are redistributed under the [SIL Open Font License](../assets/licenses/JetBrains-Mono-OFL.txt).

## Appearance and workspace

- **Change Theme** offers White, Slate, System, and High Contrast. New profiles use System, which follows the desktop appearance on supported platforms and detects Windows contrast mode. Existing theme choices stay in effect. Use **Import Custom Theme** to load a JSON palette. See [theme examples and import instructions](themes.md) for the format and version differences. Omitted colors inherit from the selected base.
- JetBrains Mono is the default editor font. **Settings → Appearance** (⌘, or Ctrl+,) lets you preview installed fonts, change the size from 10 to 30 pt and adjust line height. Use the search field to narrow the list. Escape or Back returns to Appearance without applying a new font. Changes also apply to both Compare panes. Command/Ctrl with `+`, `-`, or `0` changes or resets the size.
- Right-click a tab for pinning, bulk close, and restore. Drag to reorder within a pin group, or middle-click to close. Hover over a file tab to see its full path. **Toggle Split Editor** shows another open document beside the current one. With just one document open, the two panes share its text and scroll independently.
- **Toggle Visible Whitespace**, **Toggle Indentation Guides**, **Toggle Auto Indentation**, **Toggle Bracket and Quote Pairing**, and **Toggle Read-only Document** are available from Commands. Hold **Option+Shift** on Mac or **Alt+Shift** on Windows and Linux, then drag straight down to add a cursor in the same column on each row. Drag sideways to select a rectangular block. Type to edit all rows and press **Esc** to return to one cursor. Use **Toggle Fold at Cursor** to collapse or expand a block while continuing to edit.
- AirEdit watches the active file’s folder for external changes and checks each file again when you return to its tab. **Reload File from Disk** asks before discarding unsaved edits. If you keep typing during the reload, AirEdit keeps your newer changes. For regular files it keeps your place by line and character, retains a matching short selection and refreshes open split and Compare views. If you switch tabs while a comparison runs, its result opens in the background.
- The command palette offers JSON/XML/SQL formatting, JSON validation, text comparison, Base64, URL component encoding, case conversion, line tools, UTC timestamp conversion, SHA-256, and regex testing. See [language editing](language-editing.md).

## Editing

- Use Left or Right to move to the start or end of a selection. Hold Shift to extend the selection by whole characters, including joined emoji and accented letters. With no selection, Backspace and Delete remove a whole character in the editor, editable Compare panes and JSON input. On macOS, an underline marks text still being composed. Confirm the conversion before switching tabs or panes. With multiple cursors, one Undo reverses the entire conversion.
- On Windows and Linux, press **Ctrl+Shift+P**, then type **Print** or **Export as PDF**. Windows also has a **Windows (Ctrl+P prints)** preset in **Settings → Keyboard Shortcuts → Change shortcut profile**. It keeps **Ctrl+Shift+O** for Quick Open. The Native, Sublime Text and Notepad++ profiles keep **Ctrl+P** for Quick Open. Custom shortcuts take priority.
- Choose **File → Export as PDF…** to save the current selection, or clear the selection to export the entire text document. Use **File → Print…** for the system printer and paper options. Both commands wrap long lines, number the pages and accept up to 2 MiB of text and 500 pages. Private tabs and paged files are excluded. You can assign shortcuts for the two commands separately.
- PDF export creates a separate A4 document with the current code font at 10 pt, up to 128 MiB. You can keep editing during export. The PDF uses the text captured when you started. The Mac export includes text tags for complex scripts. Check the exported file in your reader before relying on copy or search for joined emoji, Tamil or Arabic. Windows needs Microsoft Print to PDF, and Linux needs FLTK with Pango. If the PDF service is unavailable, check the destinations under **Print…**.
- Find and Replace supports case matching, regular expressions and capture groups such as `$1`. Plain replacements insert the text literally. In an editable document or pane, Find navigates every match. On a large result set you can step through the first matches while the count finishes. For example, “2 of 4,096+” means Find is still counting. **Replace** and **Replace All** become available when the count is complete. **Replace All** processes the whole selected document or pane. Undo reverses that edit in one step.
- **Find in Files** searches the chosen folder. Set **Include** and **Exclude** with comma-separated patterns such as `*.rs,*.toml` and `vendor/**`. Choose the sliders beside **Subfolders** to check file types and folders. To include a single type, clear **All file types** and check the extension. In **Folder tree**, clearing a parent excludes the whole subtree. Check a child to include just that subtree again. The counter updates as you select and counts candidate filenames before file size, encoding and content checks. A partial inventory is labeled when enumeration stops early or skips entries. **Reset types and folders** leaves your typed patterns intact. Choose **Done** and run Find or Preview. Turn off **Subfolders** to search just that directory. Shift+Return or Shift+Enter adds a line break to a search or replacement. Each field accepts up to 64 KiB.
- Find uses a snapshot of eligible unsaved files in the folder, up to 8 MiB per file and 32 MiB of unsaved text overall. Select a result to jump to the source. **Skipped** explains up to 500 omissions. **Expand** gives the results more room and **Reduce** restores the panel.
- **Replace** opens a preview. Select changes before writing to disk. Fully displayed single-line previews support individual matches, including several on one line. Check the **Save** button for the number of changes and files. AirEdit rechecks file versions and excludes unsaved, mixed-ending and unsupported files from these writes.
- **Multi-cursor editing** supports Option/Alt-click, adding the next occurrence, selecting all occurrences, and adding a cursor above or below. Type, paste or delete at up to 1,000 cursors. Use the arrow keys, Home or End to move them together. Hold Shift to select at every cursor. Up and Down remember the desired column across short lines. They use the document’s tab stops and follow logical lines even when wrapping is on. Enter, Tab, Shift+Tab and bracket pairing work across distant selections. One Undo or Redo covers the entire edit. Press Esc to return to one cursor.
  - **Copy** and **Cut** join nonempty selections in document order, one per line. **Paste** inserts the clipboard contents at each cursor. Right-click or press **Shift+F10** for these commands. Closing the menu with Escape keeps your cursors. On Windows and Linux, **Ctrl+Insert**, **Shift+Delete** and **Shift+Insert** also copy, cut and paste.
  - Hold **Shift+Option** on macOS or **Shift+Alt** on Windows and Linux and drag to select a column. Drag in either direction. AirEdit skips folded rows and keeps the first 1,000 rows from where you started. Inside a tab, a cursor snaps to the nearer edge. A short line gets a cursor at its end.
  - When Backspace or Delete at multiple cursors would join a line to hidden text, the first press opens the affected blocks. Review the cursors and press the key again to continue.
  - In documents up to 256 KiB, every selection has a highlight. In editable files above 256 KiB, the primary selection keeps its highlight and the other selections have an underline.
- **Large File Mode** opens UTF-8 text larger than 32 MiB in read-only pages. Use Previous and Next to change pages or End to see the last records. AirEdit restores the saved page when you reopen a session. If you click rapidly or reverse direction, AirEdit skips pending intermediate pages.
  - **Go to Byte** starts at the caret’s position on disk. Offsets start at zero and count any UTF-8 byte order mark and both bytes of CRLF line endings. Type a value up to the file size, such as `196608` or `196,608`. If a byte falls inside a UTF-8 character or a CRLF line ending, the caret moves to its start, even across page boundaries. Cancelling, entering an invalid offset or keeping the current one preserves your page and Find selection.
  - Enter a query in Find and press Enter to search the file from disk. A plus after the count means the scan is still running. Use Enter and Shift+Enter to move forward and back. Esc cancels the search. Find searches one line at a time, including long records. It selects matches up to 192 KiB in full across a page boundary.
  - **Partial** or **Incomplete** means Find skipped lines. Check the status bar for the reason. Lines over 1 MiB need a pattern with a maximum match width of 1 MiB or less. For example, try `AER-[0-9]{4}` in place of `AER-.*`, or turn off regex and search for the ID. Lines containing invalid UTF-8 or NUL bytes are skipped.
- Click a chevron in the line-number gutter to collapse or expand a block. The editor keeps original line numbers and saves the entire file. **Toggle Fold at Cursor**, **Fold All Blocks**, and **Unfold All Blocks** are available in Commands. Find and Go to Line reveal folded targets. Syntax-aware folding covers brace-based blocks, Python and YAML indentation, and Markdown headings in files up to 256 KiB.
- Open **Compare with File** to compare the active tab with an open tab, a file on disk, clipboard text, or its last saved version. Clipboard and saved snapshots are read-only. When both files have the same name, check the folder shown in each header before copying a change. In side-by-side Compare, scroll either pane. The shorter side waits at an insertion or deletion until you reach the next shared line. Use the left or right arrow beside a difference to copy that block into the destination tab. Each arrow lines up with the row it changes. AirEdit prepares transfers over 256 KiB in the background. If the source changes, select the difference again after Compare refreshes. If several JSON or table values changed on one line, click the value or use Previous or Next to choose it before copying. You can also right-click a changed line and choose **Copy to Left** or **Copy to Right**. From either pane, use F7 or F8 to select a change, then Shift+F7 to copy it left or Shift+F8 to copy it right. Read-only destinations are unavailable. Undo acts on the receiving tab. Use Shift and the wheel to scroll long lines in Unified view. Save that tab to write the changes. Swap exchanges the panes. Compare supports editable files up to 128 MiB each. Type in either side-by-side pane. Both panes share the source tabs’ undo history and unsaved edits. Use the save icon above either pane or press ⌘S / Ctrl+S in the focused pane. The diff refreshes after edits. Unified is a review view. **Git History** and **Git Changes** work with an installed local Git. The Changes tab shows the working tree and index, stages selected files or text hunks, and creates local commits.
- **JSON Tools** opens a separate copy of your selection or JSON document. Edit the input, then choose **Format & Validate** or **Minify**. Larger previews run in the background. During small edits, **Previous result · Updating…** keeps your place. Wait for the new result before copying or exporting it. Invalid input clears the result. Input and formatted output each support syntax colors up to 2 MiB. Inputs over 256 KiB start with horizontal scrolling. Use **Toggle Word Wrap** in Commands to change both panes for this tab without changing your editor settings. F6 and Shift+F6 move between panes. Choose **Tree** to browse the focused pane, filter its keys or array positions and select the matching value. Press ⌘S / Ctrl+S to export the focused pane. Saving output leaves any edited input unsaved. Closing a changed tool tab offers to save its input. By default, quitting asks too, and the input stays out of session recovery.
- **Settings → Files & Encoding → Recover JSON Tools input** is off by default. Enable it in the main window to include changed inputs in local session drafts. After a successful checkpoint, quit or crash recovery reopens each input as an editable, unsaved JSON document with its caret. Incomplete JSON is preserved. This leaves your original document untouched and excludes the generated output. With this setting on, Quit keeps those drafts automatically. Turning it off excludes open tool inputs from the next checkpoint. Previously recovered documents are regular tabs. Close them and discard changes to remove them from the session.
- **Settings** groups theme, accent, density, font, spacing, motion, and optional minimap controls.
- Quick Open fuzzy-matches open files and files in the selected folder. Choose **Open Folder** from Commands to set the search root. When opening a single file without a folder, AirEdit starts with its containing folder. The scan honors ignore files, runs in the background, and caps the file index at 100,000 files within 400,000 entries. The picker displays the best 500 results as you type.
- **Draft recovered · Unsaved** means your edits are in a local recovery draft. **Saved to file** means AirEdit wrote your changes to disk. Turn on **Settings → Files & Encoding → Ask before quitting with unsaved edits** to confirm before leaving edits in recovery. Cancel and save first if another app needs to see them.
- A dot marks changed files and untitled drafts. One process owns the main session. Independent windows keep separate recovery files. Session files are local and contain unsaved draft text. Keep `session.json` and `session.lock` as regular files. AirEdit skips recovery if either path is a symbolic link or another special file. Set `AIREDIT_STATE_DIR` to a private test directory to keep a test session separate. The earlier `RUSTYPAD_STATE_DIR` override remains supported. Existing installations reuse the RustyPad state folder in place, including its session lock, drafts, history and scratchpad.
- SQL and PL/SQL share colors across editable documents, Compare and visible portions of large editable files. Quoted names, nested comments, decimal prices and parameters keep their own styles. A preview that starts inside a long comment or string can miss its opening delimiter.
- The status bar switches syntax language, encoding, line endings, and theme. AirEdit colors the entire document up to 256 KiB and uses bounded previews for larger files. Unchanged text retains its colors as you type while a background worker updates syntax and fold markers. Rust and small JSON documents use incremental Tree-sitter parsing. Beyond 32 KiB a single pass colors JSON without keeping a syntax tree in memory. Other languages use the bundled Syntect grammars or the registry fallbacks.
- For larger editable files, the editor and both Compare layouts color common tokens on screen. This avoids a full-document style allocation. A block comment starting far above the view may lose its context. A view spanning more than 64 KiB of source falls back to plain text. Paged previews remain plain.
- AirEdit preserves UTF-8 and UTF-16 byte-order marks and uniform line endings. Use **Open with Encoding** for Latin-1, Windows-1252, Shift JIS or UTF-16. For UTF-16 without a byte-order mark, set the project charset or choose LE or BE explicitly. Saving keeps it unmarked. Converting a different encoding to UTF-16 writes a byte order mark. AirEdit prompts before normalizing mixed line endings and checks for external changes before replacing a file on disk.

### Search scopes and limits

Use Quick Open for file names and paths. In a project with more than 512 indexed files, typed queries and folder-specific lists run on a background worker. Quick Open shows up to 500 results from the index and recent files. Quick Open Here uses the current project index, so ignored or unindexed files may be missing. You can press Return while it is looking up a name. Editing the query cancels that pending selection.

Search Everywhere also finds text in live edits and untitled tabs. Open text takes priority over saved copies. Private tabs are excluded. Choose a filter from the empty search box or type its prefix directly.

While **Reading files…** is visible, you can already select a match from an open tab. Results from saved files appear below the existing results. Your selection and scroll position stay in place. Type a new query to cancel the previous search.

| Enter | What it finds |
| --- | --- |
| `open:shipment` | Matching text or names in open tabs, including unsaved edits |
| `folder:shipment` | The current project, including open drafts of files under that folder |
| `notes:meeting` | Saved and open scratchpads |
| `recent:invoice` | Recent files and open versions of those files |
| `symbols:getShipment` | Likely declarations by name, including common methods, functions, types and SQL objects |
| `commands:open` | Commands and their current shortcuts |
| `settings:word wrap` | The Word wrap control in Editor settings |
| `history:invoice` | Local history snapshots only |

Use Return to select a result and Escape to return to the editor. If two files share a name, the result includes a distinguishing folder. Each matching line gets one result. Where a symbol is recognized, the selection prefers its declaration. If the file or draft has changed, AirEdit jumps to the line and asks you to search again before selecting text. If the loaded page has changed, repeat the search on the new page.

- Terms are literal and case insensitive, with a limit of 256 UTF-8 bytes. Symbol detection can miss multiline signatures. Use Find in Files for regular expressions and replacement previews.
- Open tabs share a 288 MiB allowance, up to 128 MiB per tab. AirEdit searches the active tab first, then unsaved edits, then other tabs. Private tabs are excluded. A document over the remaining allowance can still match by name.
- For a paged log, results show the loaded page and the line on that page. Choose **Find in entire file** to search beyond it. Use the Open filter to see this action for other open logs. AirEdit reads the full log only when you choose that action.
- Closed files are searched for text up to 2 MiB each. An explicit history search can read saved versions up to 4 MiB each. A query stops at 200 results, 15 per source, 12,000 directory entries or 4,000 files. The disk scan budget ranges from 32 to 64 MiB depending on the amount of open text searched.

### macOS accessibility

With VoiceOver or Switch Control enabled, AirEdit supplies the focused editor’s name, text, insertion line and selection to AppKit. Files with the same name include the folder suffix shown on the tab. Paged files include the current page and total. In side-by-side Compare, the label identifies the side, file, read-only state and selected change, including the affected lines on that side. Between changes, it gives the total without implying a selection. Unified Compare reports the focused change, source line numbers and a short excerpt. Tables report the active cell, its position and the selection dimensions. JSON Tools identifies the input and the read-only output separately. Large documents expose up to 32 KiB around the cursor. Private tabs use a generic label and withhold the document and Find text.

Find and Replace expose the focused field and selection. The command palette includes the selected result and its position in the list. Settings reports keyboard focus and the state of the editor and appearance switches. In prompts, AppKit receives the focused field and selection or the action name and dialog context. Private input values and selections stay out of this accessibility mirror. These are in-process accessibility checks. Full navigation and speech through a live screen reader still need testing.

### Keyboard shortcuts

Open **Settings → Keyboard Shortcuts** to see the current profile, alternate keys and assigned macros. Use ↑ and ↓ in the Settings sidebar to change sections. Tab moves into the selected section. Shift-Tab moves back. Space toggles the focused switch and Escape returns to the editor. Use Page Up, Page Down, Home or End to move through the shortcut list. The command palette shows the preferred shortcut for each bound action. Hover over a compact toolbar button to see its shortcut.

To change a key, choose **Remap a shortcut**, select a command and type a key combination or an action name. On macOS, ⌃ means Control, ⇧ means Shift and ⌘ means Command. Try typing “Ctrl + Shift + J” in the Mac picker or “Alt + Shift + J” on Windows or Linux. A conflict shows the command that owns the key and keeps the picker open. Reopening a command selects its current assignment. Enter keeps it. Choose **Use profile default** to restore just that command.

The global scratchpad key appears beside its setting. If it is unavailable at startup, AirEdit keeps the saved choice inactive. Select it again to retry, choose another key or select **Off** to clear it. Remapping the command that opens this picker is separate from setting the system shortcut.

| Action | macOS | Windows and Linux |
| --- | --- | --- |
| Quick Open | ⌘P or ⇧⌘O | Ctrl+P or Ctrl+Shift+O |
| Browse Current Path | ⇧⌘J | Ctrl+Shift+J |
| Paste Special | ⇧⌘V | Ctrl+Shift+V |
| Search Everywhere | ⇧⌘K | Ctrl+Shift+K |
| New Private Tab | ⇧⌘N | Ctrl+Shift+N |
| Command Palette | ⇧⌘P | Ctrl+Shift+P |
| Settings | ⌘, | Ctrl+, |
| New Tab / Open File | ⌘N / ⌘O | Ctrl+N / Ctrl+O |
| Save / Save As | ⌘S / ⇧⌘S | Ctrl+S / Ctrl+Shift+S |
| Save All | ⌥⌘S | Ctrl+Shift+F12 |
| Close Tab / Reopen Tab | ⌘W / ⇧⌘T | Ctrl+W / Ctrl+Shift+T |
| Quit AirEdit | ⌘Q | Ctrl+Q |
| Filter Files in Sidebar | ⇧⌘E | Ctrl+Shift+E |
| File Inspector | ⇧⌘I | Ctrl+Shift+I |
| Focus Next Pane / Focus Previous Pane | F6 / ⇧F6 | F6 / Shift+F6 |
| Switch Tab | ⇧⌘A | Ctrl+Shift+A |
| Next Tab / Previous Tab | ⌃Tab / ⌃⇧Tab | Ctrl+Tab / Ctrl+Shift+Tab |
| Find | ⌘F | Ctrl+F |
| Find and Replace | ⌥⌘F | Ctrl+H |
| Find in Files | ⇧⌘F | Ctrl+Shift+F |
| Next Match / Previous Match | F3 / ⇧F3 | F3 / Shift+F3 |
| Go to Line | ⌘L | Ctrl+G |
| Toggle Line Comment | ⌘/ | Ctrl+/ |
| Format Document | ⌃⇧F | Alt+Shift+F |
| Format Selection | ⌃⇧S | Alt+Shift+S |
| Format SQL | ⌃⇧Q | Alt+Shift+Q |
| Format JSON | ⌃⇧J | Alt+Shift+J |
| Format XML | ⌃⇧X | Alt+Shift+X |
| Change Indentation | ⌃⇧I | Alt+Shift+I |
| Add Next Occurrence | ⌘D | Ctrl+D |
| Select All Occurrences | ⇧⌘D | Ctrl+Shift+D |
| Add Cursor Above / Below | ⌥⌘↑ / ⌥⌘↓ | Ctrl+Alt+↑ / Ctrl+Alt+↓ |
| Undo | ⌘Z | Ctrl+Z |
| Redo | ⇧⌘Z | Ctrl+Shift+Z or Ctrl+Y |
| Increase / Decrease / Reset Font Size | ⌘+ / ⌘- / ⌘0 | Ctrl++ / Ctrl+- / Ctrl+0 |
| Previous / Next Change in Compare | F7 / F8 | F7 / F8 |
| Copy change to Left / Right in Compare | ⇧F7 / ⇧F8 | Shift+F7 / Shift+F8 |

Quick Open works in every profile. Native and Sublime Text use ⌘D or Ctrl+D to add the next occurrence. The Notepad++ profile uses that shortcut to duplicate the current line or selection.

## File and preview limits

See [which operations work at each size](large-files.md#limits-by-operation). Whole-file editing supports up to 128 MiB. Folder Replace honors ignore rules and bounds a scan to 30,000 entries, 256 MiB inspected, or 500 matching files. Each file has a base allowance of 40 preview rows plus the unused portion of a shared 20,000-row budget. The preview reports hidden changes. Individual files are replaced atomically. If a write fails mid-batch, the result reports how many files were written. Large File Mode displays about 192 KiB at a time. Paged Find keeps up to 4,096 nearby match ranges and 32,768 checkpoints. These limits bound the index, not the match count. It can revisit other matches by reading from the nearest saved position.

## License

AirEdit is available under the [MIT License](../LICENSE). The bundled fonts and icon families retain their own licenses.

## Windows build

The x64 Windows releases use MinGW. The pinned FLTK headers conflict with the `copysign` intrinsic in Visual Studio 2026. Install x64 MinGW-w64, CMake, Ninja and Rustup. Make sure `gcc`, `g++`, `windres` and `ninja` are on PATH. From the project root in PowerShell, use the following commands for the current shell.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal
$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu'
$env:RC = (Get-Command windres.exe).Source
$env:CMAKE_GENERATOR = 'Ninja'
cargo build --locked
python scripts/check-cli.py
python scripts/check-launcher.py
```
