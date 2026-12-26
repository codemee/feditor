---
name: feditor-extend
description: Create JavaScript macros, preview plugins, syntax definitions, color schemes, and project command rules for FEditor, and install them. Use for edit automation, previews for unsupported file types, syntax coloring, custom themes, adding build/run/test commands for a kind of project to FEditor's Run in terminal list, or FEditor extension files.
metadata:
  version: "0.36.0"
---

# Extending FEditor

FEditor is extended by **plain text files** that live in its config folder. There is nothing to compile and no
API key. Pick the mechanism, write one file, install it (with `feditor install`, except for project command rules),
tell the user how to use it.

This skill is version 0.36.0 (`metadata.version` above). If `feditor --version` is **newer** than that, or something
here does not work as described, run `feditor skill show feditor-extend` to read the skill that matches the
installed FEditor (`feditor skill show feditor-extend references/macros.md` prints one of its reference files).

## 1. Pick the mechanism

| The user wants… | Use (`feditor install` kind) | Reference |
|---|---|---|
| to automate edits (transform text, insert boilerplate, bind a shortcut) | **Macro** `*.js` (`macro`) | [references/macros.md](references/macros.md) |
| to preview a file type FEditor cannot show (log → table, INI → tree, …) | **Preview plugin** `*.js` (`preview`) | [references/preview-plugins.md](references/preview-plugins.md) |
| syntax coloring / comment toggling / auto-indent for another language | **Syntax file** `*.conf` (`syntax`) | [references/syntax.md](references/syntax.md) |
| their own colors | **Color scheme** `*.conf` (`theme`) | [references/themes.md](references/themes.md) |
| build / run / test commands for another kind of project (Go, Make, …) in the "Run in terminal" list, or to change or turn off the built-in ones | **Project command rules** `*.toml` (**no install kind**, see section 2) | [references/project-commands.md](references/project-commands.md) |

If two fit (for example "show a CSV nicely"), prefer the one that needs no code: CSV/TSV, JSON, TOML, YAML,
Markdown and SVG already have built-in previews, so do not write a plugin for them.

Cargo, uv, PEP 723 scripts, poetry, virtual environments and `package.json` scripts already have project commands.

Markdown already renders LaTeX math and Mermaid/DOT code fences; these do not need a preview plugin either.

## 2. Install with `feditor install`

Write the file **outside** the config folder (a scratch or temp folder, or the project), then:

```
feditor install macro   wrap.js
feditor install preview log-table.js
feditor install syntax  lua.conf
feditor install theme   midnight.conf --name Midnight
```

What happens:

- FEditor must already be running (the command talks to the open window; add `--instance NAME` if the user runs a
  named instance, or inherit `FEDITOR_INSTANCE` from a FEditor terminal). If it is not running, open it through an
  available authorized app-launch tool or ask the user to open it before retrying.
- The window shows a **confirmation dialog** with the kind, the destination, the header and the first lines of the
  file; the default button is **Cancel**. The command **waits** (up to 2 minutes) until the user answers, so tell the
  user to look at the FEditor window. Exit status is 0 only when the file was installed.
- If the user cancels, do not retry; ask what they want changed.
- FEditor checks the file first with its own parsers (syntax and theme files, a preview plugin's header, a macro's
  `@shortcut`) and refuses broken ones; the error says why, so fix the file and run the command again.
- For JavaScript, installation checks the header/shortcut, not execution of the script. A successful install does
  not validate a macro's behavior or a preview function's JavaScript syntax and return value.
- The destination is fixed by the kind (`macros/`, `previews/`, `syntax/`, `themes/` in the config folder) and the
  file name is `--name` (or the source file's name) plus the right extension. The name may only contain letters,
  digits, spaces, `-`, `_` and `.`; no paths. Size limit 256 KB, UTF-8 text.
- Names are limited to 64 characters; no leading/trailing dot or space, consecutive dots, or Windows reserved names
  such as `CON`. Choose a descriptive plain file stem.
- An existing file with the same name is overwritten only after the user agrees (the dialog says so). Installing
  identical content again is a no-op that reports "already installed".

Config folder, if you need to tell the user where things live:

| System | Config folder |
|---|---|
| Windows | `%APPDATA%\feditor` |
| macOS | `~/Library/Application Support/feditor` |
| Linux | `$XDG_CONFIG_HOME/feditor` (`~/.config/feditor` when unset) |

Do not write into these folders yourself; `feditor install` is the supported way and the user's confirmation is part
of it.

**The one exception is project command rules**: `feditor install` has no kind for them. Show the user the file and the
destination (`project-commands/` in the config folder), and copy it there only after they agree, because a rule decides
which programs are executed. Steps: [references/project-commands.md](references/project-commands.md).

## 3. Hard limits to design around

- **Macros and preview plugins run in a sandbox** with a time limit (macros: 5 s) and a memory limit
  (64 MiB). They cannot read or write files, use the network, or run programs.
- Preview plugins do **not** get the `editor` object; only macros do.
- Macro positions are **Unicode code points, 0-based**, not JavaScript UTF-16 units. Use
  `Array.from(s).length`, not `s.length`, when computing offsets.
- A macro run is a single undo step and is rolled back entirely if it throws.
- Each macro run starts from a fresh global scope: no state is shared between runs.
- Syntax files and color schemes have **no code**; they are `key = value` files. Project command rules are TOML, also
  without code. A broken file is skipped and the reason goes to the output panel, so tell the user to look there if
  nothing shows up.

## 4. What the user does after installing

| Kind | Takes effect | Where to check |
|---|---|---|
| Macro | Immediately: macro panel (toolbar **Macro** button) lists it; run with its button, its `@shortcut`, or **F5** (rerun last) | Errors appear in the output panel at the bottom |
| Preview plugin | **Immediately** after `feditor install preview` (no restart) | A broken plugin shows the reason inside the preview pane; a bad header goes to the output panel |
| Syntax file | **Immediately** after `feditor install syntax` (files that are already open pick it up); no restart needed. A file copied into `syntax/` by hand is only loaded after **restarting** FEditor | Output panel |
| Color scheme | **Immediately** after `feditor install theme` (no restart) | Pick it in the dark/light scheme list; output panel for errors |
| Project command rules | After pressing **Search again** in the runtime list on the status bar; **restart** FEditor if that list is not there yet | The runtime list, with a file of that project open; output panel for errors |

The CLI installs extensions but cannot execute a macro or inspect a preview. If authorized UI tools are available,
use them to verify a small sample; otherwise give the user the exact action and expected result. Distinguish
installation success from observed behavior, and do not claim behavior you have not verified.

## 5. Workflow

1. Use the user's input and expected result, preferably with a sample line; ask only for missing details that matter.
2. Start from the closest file in the Examples table below and change it; they are known to load.
3. Write the file in a scratch location with a descriptive name (for example `wrap-quotes.js`).
4. Run `feditor install KIND FILE`, and tell the user to confirm in the FEditor window (project command rules: ask,
   then copy the file, see section 2).
5. Give the user the step from section 4, plus how to undo (macros: Ctrl+Z once; to remove an installed file use
   `feditor uninstall KIND NAME`, see below).
6. If it misbehaves, inspect the preview error or output-panel message and fix the reported cause.

## 6. Removing with `feditor uninstall`

```
feditor uninstall macro   wrap
feditor uninstall preview log-table
feditor uninstall syntax  lua
feditor uninstall theme   Midnight
```

Project command rules are not covered: delete the file from `project-commands/` after the user agrees.

`NAME` is the file name without its extension (for syntax, the language name shown in the file-type list also works). Like install, the FEditor window shows a confirmation dialog (default
**Cancel**) and the command waits for the answer; only that one file in the kind's fixed folder can be deleted, and
a missing file is an error. Removal takes effect immediately, no restart: syntax falls back to its previous coloring, a
theme in use falls back to the default scheme, a plugin is unloaded, the macro disappears from the macro panel.

## Examples

| File | Shows |
|---|---|
| [examples/macros/uppercase.js](examples/macros/uppercase.js) | Replace the whole text |
| [examples/macros/line-numbers.js](examples/macros/line-numbers.js) | Insert at many places (back to front), code-point offsets |
| [examples/previews/log-table.js](examples/previews/log-table.js) | `@output table` |
| [examples/previews/jsonl-table.js](examples/previews/jsonl-table.js) | `@output table` with columns collected from the data (JSON Lines) |
| [examples/previews/ini-tree.js](examples/previews/ini-tree.js) | `@output tree` |
| [examples/previews/todo-markdown.js](examples/previews/todo-markdown.js) | `@output markdown` |
| [examples/syntax/php.conf](examples/syntax/php.conf) | A language definition |
| [examples/themes/midnight.conf](examples/themes/midnight.conf) | A scheme that inherits from a built-in one |
| [examples/project-commands/go.toml](examples/project-commands/go.toml) | Project commands for Go modules |
