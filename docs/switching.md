# Switching editors

[Task guides](README.md) · [Shortcut reference](guide.md#keyboard-shortcuts)

Open Commands with ⇧⌘P on macOS or Ctrl+Shift+P on Windows and Linux. Open Settings with ⌘, or Ctrl+,. Go to **Keyboard Shortcuts → Change shortcut profile**.

| Coming from | First changes to try |
| --- | --- |
| Notepad++ | Pick **Notepad++** for Ctrl+D to duplicate. For Ctrl+P to print on Windows, the separate Windows print preset moves Quick Open to Ctrl+Shift+O. Use **Follow Log File…** for a live log. |
| Sublime Text | Try **Sublime Text** for ⌘D or Ctrl+D to add the next occurrence. Use **Quick Open** for a filename and **Toggle Split Editor** for two views. |
| VS Code | Start with **Native**, use Quick Open (⌘P or Ctrl+P), then **Remap a shortcut** for individual commands. Open a folder and try Find in Files. Configure a language server separately if needed. |

Profiles cover selected bindings. AirEdit does not install other editors’ extensions, themes or settings. Use [JSON themes](themes.md), named macros, snippets and local tools for customization. Keep your existing editor for workflows that need a particular extension.

## Navigate by keyboard

Use F6 and Shift+F6 to move between panes. In Settings, arrows select a section, Tab enters it, Space toggles a switch and Esc returns to the editor. **Unreleased** — press ⌘F or Ctrl+F in Settings to search, then choose a result to focus it.

## What feels different

AirEdit uses FLTK for its shared editor and custom controls. macOS has a system menu bar and Finder integration. Windows and Linux use in-window menus with Alt shortcuts. Right-click a file to reveal it in the platform file manager. System appearance, font rendering, focus and input methods can vary by desktop. Include your OS, display scale, theme and a short keyboard sequence when reporting a problem.
