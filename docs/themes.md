# Choose or make a theme

[Task guides](README.md) · [Appearance and fonts](guide.md#appearance-and-workspace)

Open Commands (⇧⌘P or Ctrl+Shift+P) and run **Change Theme**. **System** follows supported desktop appearance settings. Choose **White**, **Slate** or **High Contrast** for a fixed palette. In **Settings → Appearance**, try a font and adjust size and line height.

## Import a palette

1. Save [Harbor](../assets/themes/harbor.json), [Parchment](../assets/themes/parchment.json) or [Iris](../assets/themes/iris.json) as a JSON file. On GitHub, use **Download raw file**.
2. Choose **Import Custom Theme** and select the file. AirEdit 1.0.5 remembers up to 16 imported themes. Keep the original JSON if you want to use it in another installation.
3. Check a comment, a selected word, a Find result and removed lines in Compare. Change back to a built-in theme at any time.

## Create a variation

Save this as `lagoon.json`. Change one color at a time, then import the file again.

```json
{
  "name": "Lagoon",
  "base": "dark",
  "colors": {
    "accent": "#72E6C7",
    "selection": "#18534F"
  }
}
```

- Use UTF-8 JSON up to 16 KiB. Only `name` is required. Use 1–32 characters after trimming, without control characters.
- Choose `light` (default), `dark` or `highcontrast` for `base`. Omitted colors inherit. Changing `text` also sets the default syntax foreground unless you supply a syntax array.
- Use quoted `#RRGGBB` values for `background`, `chrome`, `text`, `muted`, `border`, `accent`, `selection`, `active_line`, `find` and `removed`. Unknown fields are rejected.
- Optional `syntax` takes exactly eight colors. Typical roles in order are plain text, keywords, strings or JSON keys, comments, named entities, constants, headings and JSON string values. Roles vary by language. See [Iris](../assets/themes/iris.json) for a full array.

## Manage the theme library

Use **Change Theme** to browse color samples and return to a saved palette. Keep up to 16 imports. Reusing a name prompts before replacement. **Export Current Theme…** writes the resolved colors to a new JSON file. **Remove Imported Theme…** removes the saved entry and leaves the original file alone. Removing the active import returns to System.
