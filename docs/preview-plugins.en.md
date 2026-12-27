**English** | [繁體中文](preview-plugins.md)

[← Back to the README](../README.en.md)

# Preview plugins

The preview pane supports Markdown, CSV / TSV, JSON / TOML / YAML, SVG, and Mermaid (`.mmd`) and DOT (`.dot`, `.gv`) diagram files out of the box. Other file types can be previewed with JavaScript plugins.

- **Preview plugins**: to preview other file types, write a JavaScript plugin and put it in the `previews` folder under the config directory (Windows `%APPDATA%\feditor\previews\`; the "Preview folder" button in the "Preview" group of the settings panel opens it), one `*.js` file per plugin; they are **re-read whenever the settings panel opens**. See `examples/previews/` (a log-file table, a JSON Lines table, an INI tree, a to-do list). Plugins run in the same sandbox as macros (time and memory limits, no file or network access, and no `editor`), so installing someone else's plugin is safe.
  - The header is declared in `//` comments: `@name` (optional, defaults to the file name), `@extensions` (the extensions it handles, comma-separated, case-insensitive, required), and `@output` (how to show the result, required).
  - A plugin defines a global function `preview(text, info)`: `text` is the whole file, and `info` is `{ path, name, ext }` (empty for unsaved documents). What it returns depends on `@output`:

    | `@output` | Return | Shown as |
    |---|---|---|
    | `markdown` | a Markdown string | like the built-in Markdown preview |
    | `table` | `{ header: [...], rows: [[...], ...] }` | a table |
    | `tree` | any JSON value (object, array, ...) | a collapsible tree |
    | `svg` | an SVG string | a drawing |
    | `text` | a string | monospaced text |

  - When a plugin handles an extension, it takes priority over the built-in preview (so you can even replace the built-in Markdown preview). Plugin errors (no `preview` function, an exception, a timeout, a wrong return shape, ...) are shown in the preview pane; a plugin with a bad header is skipped and the reason is shown in the output panel.
  - When the user picks a file type under "Language" in the status bar, that type decides: a plugin is used if its `@extensions` include an extension belonging to the type, so unsaved documents can be previewed by plugins too (`info` is empty then).
  - For now a plugin can only choose among these output forms, and calling external programs is not supported.

## Example: JSON Lines as a table

JSON Lines (`.jsonl`, `.ndjson`) has one JSON value per line and is common for logs and AI data. FEditor has no built-in preview for it; the example plugin [`examples/previews/jsonl-table.js`](../examples/previews/jsonl-table.js) turns it into a table. Download the file and install it with this command (or put it in the `previews` folder yourself):

```
feditor install preview jsonl-table.js
```

For example, this file:

```json
{"time": "12:00:01", "level": "INFO", "msg": "Server started"}
{"time": "12:00:05", "level": "ERROR", "msg": "Connection lost", "retry": 3}
```

is shown as (the first header, 行, is the line number):

| 行 | time | level | msg | retry |
|---|---|---|---|---|
| 1 | 12:00:01 | INFO | Server started | |
| 2 | 12:00:05 | ERROR | Connection lost | 3 |

- The columns are the union of the keys of all records, in order of first appearance; arrays and objects are shown as JSON text.
- A line that is not an object, or is not valid JSON, does not break the preview: the whole line goes into a last column, 其他內容 ("other content").
- At most 5000 rows are shown.

To change the result (keep only some columns, rename them, format times), edit the `preview` function.
