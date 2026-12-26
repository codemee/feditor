# Preview plugin reference

A preview plugin turns the text of a file into something the preview pane can show. It is one `*.js` file in
`previews/`; the settings panel re-reads the folder every time it opens.

Built-in previews exist for Markdown, CSV/TSV, JSON, TOML, YAML, SVG, Mermaid (`.mmd`)
and DOT (`.dot`, `.gv`). A plugin for the same extension
**overrides** the built-in one, so only do that on purpose.

## Header

Comment lines at the top of the file:

```js
// @name Log table
// @extensions log
// @output table
```

| Tag | Required | Meaning |
|---|---|---|
| `@name` | no | Display name (defaults to the file name) |
| `@extensions` | **yes** | Extensions to handle, comma separated, case-insensitive, no dots |
| `@output` | **yes** | How the result is shown: `markdown`, `table`, `tree`, `svg` or `text` |

A plugin with a bad header is skipped, and the reason goes to the output panel.

## The function

Define a global function `preview(text, info)`:

- `text`: the whole file as a string.
- `info`: an object with optional `path`, `name` and lowercase `ext` fields. Missing fields are **undefined**, not
  empty strings; for example a file without an extension has no `ext`. Use `(info.ext ?? "")` or
  `(info.name ?? "Untitled")` rather than calling string methods on a field that may be absent.

The return value depends on `@output`:

| `@output` | Return | Shown as |
|---|---|---|
| `markdown` | A Markdown string | Same as the built-in Markdown preview (so Mermaid, math, tables work) |
| `table` | `{ header: [...], rows: [[...], ...] }` | A table |
| `tree` | Any JSON value (object, array, …) | A collapsible tree |
| `svg` | An SVG string | A drawing |
| `text` | A string | Monospaced text |

Return a synchronous JSON-serializable result, not a Promise or `undefined`; the host serializes it with
`JSON.stringify`. For tables, every row must be an array. Cells may be strings or other JSON values (numbers and
booleans become text, `null` becomes an empty cell). Only the first 5000 rows are displayed; input over 5 MiB is
rejected before the plugin runs. These are preview limits, separate from the extension file's 256 KB install limit.

## Sandbox

- The same default limits as macros apply: 5 seconds and 64 MiB; endless loops are aborted.
- No file or network access, no running programs, and no `editor` object.
- Only the five output kinds above exist; a plugin cannot add its own widgets or call external programs.
- Errors (no `preview` function, a thrown exception, timeout, wrong return shape) are shown in the preview
  pane with the reason.

## Pattern

```js
// @name Key=value lines
// @extensions env
// @output table
function preview(text, info) {
  const rows = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const i = line.indexOf("=");
    rows.push(i < 0 ? [line, ""] : [line.slice(0, i), line.slice(i + 1)]);
  }
  return { header: ["Key", "Value"], rows: rows };
}
```

Tips:

- Split lines with `/\r?\n/`; files may use CRLF.
- Be tolerant: lines that do not match should still appear (for example in the last column) rather than throw.
- For something richer than a table or tree, return `markdown` (tables, headings, task lists, code fences,
  Mermaid and math all render).
- Start from [../examples/previews/](../examples/previews/): `log-table.js` (table), `jsonl-table.js`
  (table whose columns come from the data; for JSON Lines, which has no built-in preview), `ini-tree.js` (tree),
  `todo-markdown.js` (markdown).
