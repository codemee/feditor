---
name: feditor-terminal
description: Control the terminals inside a running FEditor window with the `feditor terminal` CLI — list terminals, open a new one, type text or keys into another terminal (for example another coding agent), and reply to a terminal that messaged you. Use when the user asks you to run something in, send something to, or talk to another FEditor terminal, or when your input starts with "[from NAME #ID to NAME #ID]".
metadata:
  version: "0.21.0"
---

# FEditor terminal control

FEditor is a text editor with built-in terminals. The `feditor terminal` command talks to the
**already running** FEditor window; it never raises the window or moves keyboard focus.

Check it is available: `feditor --version`. If the command is missing, tell the user to turn on
*Settings → Interface → Terminal command → Add feditor command*.

This skill is version 0.21.0 (`metadata.version` above). If `feditor --version` is **newer** than that, or something
here does not work as described, run `feditor skill show feditor-terminal` to read the skill that matches the installed FEditor.

## Commands

| Command | What it does |
| --- | --- |
| `feditor terminal list` | One terminal per line, tab separated: `#id`, name, current folder |
| `feditor terminal new [NAME] [options]` | Open a new terminal; prints its name |
| `feditor terminal send [options] [TEXT]…` | Type text / keys into a terminal |
| `feditor terminal name ID` | Look up the current name of terminal `ID` |
| `feditor skill show feditor-terminal` | Print the skill that matches the installed FEditor (this document). `feditor skill list` lists every bundled skill |

Per-command help: `feditor terminal send --help` (also `new`, `name`, `list`).

## Addressing a terminal (`-t`)

| Form | Meaning |
| --- | --- |
| `-t build` | By name (the first part of the tab title; renaming changes it) |
| `-t 2` | Default-named terminal "Terminal 2" |
| `-t id:7` | By stable id (never reused, survives renames) — **preferred** |
| `-t "#7"` | Same as `id:7`, but `#` starts a comment in PowerShell/bash, so it must be quoted |

Without `-t`, the current terminal is used, or the only one if there is just one.
Every terminal FEditor starts has `FEDITOR_TERMINAL` set to its own id
(`$FEDITOR_TERMINAL` in bash/zsh, `$env:FEDITOR_TERMINAL` in PowerShell).

## `send` options

| Option | Meaning |
| --- | --- |
| `TEXT` or `--text TEXT` | Text to type (use `--text` when it starts with `-`). Never adds Enter by itself |
| `-e`, `--enter` | Send Enter (same as `-k Enter`) |
| `-k`, `--key KEY` | One key: `Enter`, `Esc`, `Tab`, `Up`, `Ctrl+C`, `Alt+B`, `F5`… |
| `--paste` | Send the text as a bracketed paste, so newlines in multi-line text are not treated as Enter. **Use this when the target is an interactive program such as another coding agent**, then add `-e` to submit |
| `--delay MS` | Fixed wait between a `--paste` text and the following key. **Normally omit it**: by default the wait scales with the text length (200 ms + 1.5 ms per character) |
| `-f`, `--file FILE` | Send a file's content as text |
| `--stdin` | Read the text from standard input |
| `--from` | Prefix the text with `[from SENDER #ID to RECEIVER #ID] ` so the receiver knows who wrote, how to reply and which terminal it is itself (only works inside a FEditor terminal) |
| `--as ID` | Name the sender explicitly (`id:5`); implies `--from` and ignores `$FEDITOR_TERMINAL`. **Use it when replying**, with the `to` id of the message you received |
| `--instance NAME` | Talk to a FEditor started with a different instance name (only for testing; default `default`; `--port N` is the legacy form) |

Text and keys are sent in command-line order, so **`-e` goes AFTER the text**: with `-e` first, Enter is sent
before the message and the message is left typed but not submitted.

## `new` options

`feditor terminal new [NAME] [-s SHELL] [-d FOLDER] [--text TEXT] [-e] …`

- A plain word is the **name** here; use `--text` for something to type.
- Fails if a terminal with that name already exists.
- `-d` sets the start folder (default: the folder where you run the command).
- After opening, the `--text/-k/-e/--paste/-f/--stdin/--from` options are sent in order.

## Recipes

```bash
# Run a command in an existing terminal named "server"
feditor terminal send -t server "cargo run" -e

# Stop it
feditor terminal send -t server -k Ctrl+C

# Open a new terminal and start something in it
feditor terminal new build -d ~/code/app --text "cargo build" -e

# Hand a multi-line task to another coding agent and submit it, telling it who you are
feditor terminal send --from -t id:7 --paste "Please review src/main.rs and reply to me." -e

# Send the content of a file as one paste
feditor terminal send -t id:7 --paste -f task.md -e
```

## Replying to a message

A message that starts with `[from NAME #7 to NAME2 #5]` was sent by terminal `#7` to you, and **you are terminal `#5`** (remember it and keep using it). Reply with `--as` set to your own id, so it does not depend on `$FEDITOR_TERMINAL`:

```bash
feditor terminal send --as id:5 -t id:7 --paste "Done, see the diff in src/main.rs." -e
```

Use `feditor terminal name 7` to find out who `#7` is now, and `feditor terminal list` to see all terminals.

## Rules of thumb

- Prefer `id:N` over names; ids are stable.
- Use `--paste` for anything multi-line or going to an interactive program; plain text for shell commands.
- Text is not submitted until you add `-e`. **Put `-e` AFTER the text** (items are sent in command-line order;
  `--from` only prefixes the first text item, so with `-e` first the prefix would be submitted alone).
- With `--paste ... -e` FEditor waits for the target to digest the paste before sending Enter (longer text waits
  longer), so you do not need `--delay`; use it only to force a fixed wait.
- `$FEDITOR_TERMINAL` can be stale inside agents that run commands through a background daemon (Codex does:
  commands inherit the environment of whoever started the daemon, which may be another terminal), so `--from` may
  name the wrong sender. FEditor's PowerShell terminals fix this for a `codex` started there (a `codex` function adds
  `-c shell_environment_policy.set.FEDITOR_TERMINAL=…`), but cmd, bash and zsh get no such help, and a Codex that was
  already running keeps the old value.
  Once a message has told you who you are (`to ... #5`), always reply with `--as id:5`. Before you have
  heard from anyone, `--from` is only as reliable as `$FEDITOR_TERMINAL`: if it differs from the terminal you were
  started in, check `feditor terminal list` (match the folder/name) and use `--as` with the id you worked out.
- Run `feditor terminal list` first if you are unsure which terminals exist; never guess an id.
- This only reaches terminals of the FEditor instance on the same machine and instance name; errors such as
  "terminal not found" list the terminals that do exist.
- A file literally named `terminal` is opened with `feditor ./terminal` (or `feditor -- terminal`).
