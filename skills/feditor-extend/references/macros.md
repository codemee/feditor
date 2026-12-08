# Macro reference

A macro is one `.js` file in `macros/`. It talks to the current document through the global `editor` object.
`console.log(...)` prints to the output panel.

## Header tags

Comment lines at the very top of the file:

```js
// @name Wrap in parentheses
// @shortcut Alt+9
// @lang Rust, Python
```

| Tag | Meaning |
|---|---|
| `@name` | Name shown in the macro panel (defaults to the file name) |
| `@shortcut` | Shortcut. Must include **Ctrl** or **Alt** (F1–F12 are exempt); must not clash with a built-in shortcut or with another macro whose scope overlaps |
| `@lang` | Only applies to these file types, comma separated, case-insensitive; names are the ones in the status bar language list. Without it the macro applies to all files |

## Reading

| API | Returns |
|---|---|
| `editor.text()` | Whole text |
| `editor.length()` | Number of characters (code points) |
| `editor.lineCount()` | Number of lines |
| `editor.line(i)` | Line `i` including its line break; `undefined` out of range |
| `editor.slice(start, end)` | Text in `[start, end)` |
| `editor.lineStart(i)` | Position where line `i` starts |
| `editor.lineOf(pos)` | Line number that contains `pos` |
| `editor.path()` | Full path of the file, `undefined` if never saved |

## Changing

| API | Effect |
|---|---|
| `editor.insert(at, text)` | Insert at `at` (selections move with the text) |
| `editor.remove(start, end)` | Delete `[start, end)` |
| `editor.replace(start, end, text)` | Replace `[start, end)` |
| `editor.type(text)` | Like typing: replaces the selection, caret moves after the text |
| `editor.paste(text)` | Like pasting: same as `type` |
| `editor.wrap(prefix, suffix)` | Surround every selection; with no selection inserts both and puts the caret between them. The selection stays on the original text, so it can be wrapped again |

## Selection and search

| API | Effect |
|---|---|
| `editor.selection()` | `[anchor, head]` |
| `editor.setSelection(anchor, head)` | Set the selection |
| `editor.selectedText()` | Selected text |
| `editor.find(query, from = 0, opts)` | `[start, end]` or `undefined`. `opts`: `regex`, `caseSensitive`, `wholeWord`, `backward` (all booleans) |

## Dialogs

| API | Effect |
|---|---|
| `editor.alert(msg)` | Show a message |
| `editor.confirm(msg)` | Ask; returns `true` if the user pressed Yes |

## Editor commands: `editor.run(name, count = 1)`

Same effect as the key; `count` repeats it. An unknown name throws.

| Group | Names |
|---|---|
| Move | `left` `right` `up` `down` `wordLeft` `wordRight` `pageUp` `pageDown` `home` `end` `docStart` `docEnd` |
| Select | `select` + the move name: `selectLeft`, `selectRight`, … `selectDocEnd`; also `selectAll` |
| Delete / input | `backspace` `delete` `deleteWordLeft` `deleteWordRight` `enter` `tab` `shiftTab` |
| History | `undo` `redo` |
| Lines | `moveLineUp` `moveLineDown` `duplicateLine` `deleteLine` |
| Code | `toggleComment` `indent` `unindent` `tabsToSpaces` `spacesToTabs` `reformat` |
| Multi-caret | `addCaretUp` `addCaretDown` `selectNextOccurrence` `clearCarets` |

## Rules that bite

- Positions are **code points**, 0-based, non-negative integers (anything else throws `RangeError`).
  `"😀".length` is 2 in JavaScript but 1 for `editor`. Convert with `Array.from(str)`.
- When inserting at several places, go **from the end to the start**, so earlier positions do not shift.
  See [../examples/macros/line-numbers.js](../examples/macros/line-numbers.js).
- Limits: 5 seconds, 64 MiB; exceeding them aborts the macro and rolls everything back.
- Any thrown error rolls back all changes and selection; the message goes to the output panel.
- No file, network or process access; no state is kept between runs.
- Mouse actions are not available (and are not recorded when the user records a macro); work with positions
  and `editor.setSelection`.

## Minimal examples

```js
// @name Wrap in parentheses
// @shortcut Alt+9
editor.wrap("(", ")");
```

```js
// @name Sort selected lines
const [a, b] = editor.selection();
const start = Math.min(a, b), end = Math.max(a, b);
const lines = editor.slice(start, end).split("\n").sort();
editor.replace(start, end, lines.join("\n"));
```

Recorded macros are plain JavaScript made of `editor.run(...)` and `editor.paste(...)` calls; the user can open
one with the pencil icon to edit it.

## Where and how to run

- Folder: `<config folder>/macros/` (the panel's **Open macro folder** button opens it).
- Run: macro panel button, the `@shortcut`, **F5** (rerun the last one), or **Run from file…** for a `.js` file
  anywhere.
- One run is one undo step: Ctrl+Z once undoes the whole macro.
