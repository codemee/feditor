**English** | [繁體中文](README.md)

# FEditor

A cross-platform text editor with scripting macros, modeled after EmEditor and written in Rust.

- **Smooth with big files**: files of hundreds of MB and millions of lines open and edit directly.
- **Tabs and freely splittable panes**: tabs can be dragged around, and the built-in **preview** (Markdown, CSV, JSON, ...) and **terminal** can be placed in any pane just like tabs.
- **Friendly to CJK text**: Traditional Chinese IME support, aligned full-width characters, and automatic detection of Big5, GBK, Shift_JIS and other encodings.
- **Extensible**: JavaScript macros (recordable), preview plugins, custom color schemes and syntax highlighting.
- **Interface**: separate color schemes for light and dark (18 built in, including Dracula, Nord and Catppuccin), and the interface language can be Chinese or English.

## Download and install

Download the archive for your platform from [Releases](https://github.com/codemee/feditor/releases):

- **Windows**: download `feditor-windows-x64.exe` and run it (a single file: no installation and nothing to unzip).
- **macOS** (Apple Silicon): download `feditor-macos.dmg`, open it, and drag `FEditor.app` onto the "Applications" shortcut next to it. It is not notarized, so the first time you open it, right-click it in Finder and choose "Open", or run `xattr -dr com.apple.quarantine FEditor.app`.
- **Linux**: download `feditor-linux-x64.tar.gz` (`feditor-linux-arm64.tar.gz` on ARM machines), unpack it and run `./feditor`; it can live anywhere. It needs glibc 2.35 or later, such as Ubuntu 22.04, Debian 12 or anything newer. To get the icon in the application menu, taskbar and file manager, open the "Interface" page of the settings panel and tick **Desktop integration → Add to the application menu**; untick it to remove. If you move FEditor later, the menu entry's path is updated on the next start.

You can also open files from the command line (`feditor path/to/file`; when the file does not exist yet, a blank document opens with the tab named after it and marked unsaved, and the file is created when you save) or drag files from the file manager into the window (several at once, one tab each). Dropping a **folder** shows the "Open file" dialog starting in that folder. Dropping files or folders onto a **terminal** pastes their paths at the cursor instead (several are separated by spaces; a path with spaces or special characters is quoted by that shell's rules) and does not open tabs. See the [changelog](CHANGELOG.en.md) for what changed in each version.

**Work with terminals from the command line**: everything lives under `feditor terminal`, and every subcommand has its own `--help` (for example `feditor terminal send --help`).

| Subcommand | Purpose |
|---|---|
| `feditor terminal send` | Send text or keys to a terminal |
| `feditor terminal new` | Open a new terminal (optionally sending content) |
| `feditor terminal name ID` | Look up a terminal's current name from its id |
| `feditor terminal list` | List all terminals (id, name, folder) |

> As the first word, `terminal` is always the subcommand, whatever files the folder contains. To open a file that happens to be named `terminal`, write `feditor ./terminal` or `feditor -- terminal`; files opened from the file manager or Finder arrive as full paths and are not affected. The old `--send` and `--new-terminal` flags have been removed (typing one points you to the new form).

**Send text or keys to a terminal from the command line**: `feditor terminal send` hands the content to the running FEditor, which feeds it to the chosen terminal (it neither raises the window nor changes the focus or the tab being shown). It is meant for scripts, other programs and other terminals, for example to give the Claude Code in one terminal a command produced elsewhere.

| Option | Description |
|---|---|
| `-t NAME`, `--terminal NAME` | The terminal's name: the first part of its tab label, the default "Terminal 2" or the name you gave it (case-insensitive; a default name can also be written as just the number `2`). **Writing `id:7` means an id** (`#7` works too, but `#` starts a comment in PowerShell and bash, so it has to be written `-t "#7"`; `id:7` needs no quotes): ids are unique and do not change when a terminal is renamed; get one from the `--from` prefix, `terminal list` or the `FEDITOR_TERMINAL` environment variable. Without it, the current terminal is used, or the only one if there is just one |
| `--from` | Prefix the content with `[from SENDER #ID to RECEIVER #ID] ` so the receiver knows who sent it, how to reply, and which terminal it is itself (the `to` id). Only works inside a FEditor terminal (it recognises itself through the `FEDITOR_TERMINAL` environment variable). Always the English words `from` and `to`, whatever the interface language |
| `--as ID` | Name the sender explicitly (`7`, `id:7` or `"#7"`); implies `--from` and ignores `FEDITOR_TERMINAL`. When replying, use the `to` id of the message you received, for example `--as id:5` |
| plain text, `--text TEXT` | Typed in as is; no Enter is appended (use `--text` when the text starts with `-`) |
| `-k KEY`, `--key KEY` | Send a key: `Enter`, `Esc`, `Tab`, `Space`, `Backspace`, `Delete`, `Up` / `Down` / `Left` / `Right`, `Home`, `End`, `PageUp`, `PageDown`, `F1`-`F12`, letters and digits, optionally with `Ctrl+`, `Shift+`, `Alt+` (for example `Ctrl+C`) |
| `-e`, `--enter` | Send Enter, the same as `-k Enter` |
| `--paste` | Send the text as a "bracketed paste": the newlines of multi-line text are not taken as Enter, which suits interactive programs such as Claude Code (add `-e` to submit). When the program has not enabled bracketed paste it is the same as the normal way |
| `--delay MS` | How long to wait between the `--paste` text and the following key (for example Enter); without it the wait scales with the text length (200 ms + 1.5 ms per character, at most 8 s); a number fixes the wait and `0` means no wait. Programs such as Codex take an Enter that arrives too soon after a paste as a newline and do not submit, so longer text needs a longer wait |
| `-f FILE`, `--file FILE` | Send the content of a file as the text (the last newline is dropped); no command-line length limit |
| `--stdin` | Read the text from standard input (the last newline is dropped); works with pipes and `<` redirection (in PowerShell use `Get-Content -Raw` to keep the newlines). Empty input is reported as an error rather than sending an empty string |

Text and keys are sent in the order given on the command line; a newline in text is Enter by default, so lines are submitted one by one (usually what you want for a shell). When the terminal cannot be found, several match the name, or FEditor is not running, the reason is shown (with the names of the existing terminals) and the exit code is 1.

```text
feditor terminal send -t Server "cargo run" -e      # run cargo run in the terminal named "Server"
feditor terminal send -t 2 -k Ctrl+C                # interrupt the program running in "Terminal 2"
feditor terminal send -t 2 --file prompt.txt --paste -e   # paste a whole file as one multi-line message, then submit
Get-Content prompt.txt -Raw | feditor terminal send -t 2 --stdin --paste -e   # the same, read from a pipe
```

> FEditor on Windows is a windowed program: `feditor terminal send` in PowerShell or cmd does not wait for it to finish, and an error message may appear after the prompt is back; to get the exit code in a script, use `Start-Process -Wait -NoNewWindow`.

**Running a program in a new tab**: `feditor -e PROGRAM ARGS…` opens a terminal tab that runs it directly, and the tab closes when the program ends; `feditor --open-terminal` opens a shell. Add `--cwd FOLDER` to choose the starting folder (`-e` must come last). An FEditor window that is already open is used and brought to the front; otherwise FEditor starts. For example `feditor --cwd ~/code/app -e htop`.

**Open a new terminal from the command line**: `feditor terminal new` asks the running FEditor to open a new terminal. Like `terminal send`, it does not raise the window, and the input focus stays in the pane it was in. On success it prints the new terminal's name.

| Option | Description |
|---|---|
| NAME | Written directly after it; without it the default "Terminal N" is used. Fails if a terminal with that name already exists |
| `-s SHELL`, `--shell SHELL` | The shell to run (program plus arguments); the default terminal from the settings if omitted |
| `-d DIR`, `--cwd DIR` | The starting folder; the folder this command is run in if omitted |
| `--text`, `-k`, `-e`, `--paste`, `--delay`, `-f`, `--stdin`, `--from` | Same as `terminal send`; the content is sent in order once the terminal is open (plain text here is the name, so use `--text` for text to send) |

```text
feditor terminal new Review                          # just open a terminal
feditor terminal new Server -d ~/code/app --text "cargo run" -e   # open it and run a command
```

**Send to a FEditor on another machine in the LAN (experimental)**: `feditor terminal send|list|name --host ADDRESS` puts content into a terminal on another machine. **Machines must be paired first**: unpaired machines cannot message each other, even if one knows the other's address. **The content is not encrypted, so it only suits a trusted network** (Tailscale is encrypted itself); it is off by default.

| Step | Where | How |
|---|---|---|
| 1 | Both machines | Tick "Allow LAN messages (experimental)" on the "LAN" page of the settings panel; you can change "This machine's name" (the host name by default, told to the other side when pairing) |
| 2 | The machine that will receive | Under "Wait for another machine to pair" press "Add pairing" to show a **pairing code** (20 letters and digits, valid for 5 minutes, single use, at most 5 tries) and the **addresses** at which the other machine can reach this one (the LAN and Tailscale IPs); the "Command" button beside an address copies the whole pairing command, and hovering over it shows an explanation |
| 3 | The other machine | `feditor pair ADDRESS --code CODE [--name ALIAS]` (or fill in the address and code under "Pair with another machine" in the settings panel). `--name` is the name this machine gives to the other; without it the other's own name is used |
| 4 | Either paired machine | `feditor terminal send --host ADDRESS -t TERMINAL "text" -e`; **both can message each other** and no key has to be typed any more |

```text
feditor pair 192.168.0.150 --code ABCDE-FGHJK-LMNPQ-RSTUV --name Office
feditor terminal list --host 192.168.0.150
feditor terminal send --host 192.168.0.150 -t Review "look at src/main.rs" --paste -e
                    ↓  "Review" over there receives: [from MachineA@192.168.0.5 to Review #5] look at src/main.rs
feditor machines                          # list paired machines (name, id, time paired)
feditor machines rename Office "Boss Mac"   # rename
feditor machines remove Office              # remove (neither side can message the other afterwards; pair again)
```

- When pairing, each side remembers the other's **name and a key that belongs to this pair only** (in `lan_machines.conf` in the config folder, mode 0600). **No address is stored**, so every send names the address with `--host`. The new key is masked with the pairing code before it is sent, so someone sniffing the network cannot see it.
- Text sent with `--from` is prefixed with its source (`[from MachineA@192.168.0.5 #3 to Review #5] `): the machine name is the one settled at pairing and the address is the connection's source, both filled in by the receiver and not settable by the sender; `#3` is the sender's terminal id, so whoever receives it (an AI assistant in particular) can tell which machine and which terminal it came from (to reply, use `--host` with that address and `-t id:3`; when the sender's receiving port is not the default 49800 the prefix reads `MachineA@192.168.0.5:50123 #3`). **Text sent without `--from` goes in as is, like between local terminals, with no prefix**, so it can be sent straight to a shell as commands; use `--from` when messaging an AI assistant. Whether to prefix is decided by the sender's `--from` alone; the receiver has no switch for it.
- A paired machine can put text into **all** of this machine's terminals (there is no per-terminal switch), so pair only with machines you trust.
- Only `send` (text and keys), `list` and `name` work; no opening files, installing, opening new terminals or `--from`.
- Only private ranges (10.x, 172.16–31.x, 192.168.x), `100.64.0.0/10` (used by VPNs such as Tailscale) and local connections are accepted. For the design and limits see the [design proposal](docs/lan-messaging.en.md).

**Letting terminals talk to each other**: for example the Claude Code in terminal A hands a job to another Claude Code in terminal B, which reports back when done.

```text
A: feditor terminal send --from -t Review "look at src/main.rs" --paste -e
                    ↓  B receives: [from Dev #3 to Review #5] look at src/main.rs
B: feditor terminal send -t id:3 "looked, all fine" --paste -e     ← reply by id, no need to know the name
```

| Command | Purpose |
|---|---|
| `feditor terminal name ID` | Look up a terminal's **current name** from its id (up to date even after a rename), for example to find out who `#3` is. For yourself: `feditor terminal name $FEDITOR_TERMINAL` (`$env:FEDITOR_TERMINAL` in PowerShell). Fails if no terminal has that id |
| `feditor terminal list` | List all terminals, one per line: `#id`, name, current folder (tab-separated) |
| `feditor --instance NAME` | The instance name (letters, digits, `-`, `_`; default `default`). Use a different name per FEditor to run two side by side without interference (for example a test build and the release); works in every mode, put it first. The `FEDITOR_INSTANCE` environment variable does the same. Terminals opened by FEditor carry it, so `feditor` commands run inside them find the same FEditor automatically. The legacy `--port N` still works and equals `--instance port-N` |
| `feditor --wait FILE` | Wait until the file's tab is closed before exiting, for programs that call an editor such as `git commit`: `git config --global core.editor "feditor --wait"`. When no FEditor is running it starts a separate window of its own; closing that file's tab ends the command and the window stays open. **Exit code**: `1` if the file was closed with unsaved changes (you chose "Don't save"), which makes git abort the commit; `0` otherwise (also `0` when you edited and saved) |
| `feditor skill list` | List the skills bundled with this version (name and a one-line summary). `feditor skill show` without a name does the same |
| `feditor skill show NAME [FILE]` | Print that skill's `SKILL.md`, or one of the files it ships (for example `feditor skill show feditor-extend references/macros.md`); the `feditor-` prefix may be left out (`terminal`, `extend`). When an agent finds its installed skill older than `feditor --version`, or has none, this gives it the content that matches the installed FEditor |
| `feditor uninstall KIND NAME` | Remove a macro, preview plugin, syntax file, color scheme or project command rules from the config folder (confirmed in the window; see "Installing macros, plugins, syntax files, color schemes and project command rules" below) |
| `feditor install KIND FILE` | Put a macro, preview plugin, syntax file, color scheme or project command rules into the config folder (see "Installing macros, plugins, syntax files, color schemes and project command rules" below) |

**Teaching AI coding agents to use FEditor**: the "Skill" page of the settings panel installs the skills that ship with FEditor into an AI coding agent (the content is built into the program; no network needed). One group per skill:

| Skill | Teaches the agent to |
|---|---|
| `feditor-terminal` | Drive terminals with `feditor terminal`: tell it "run codex in terminal 1" and it knows how; it also messages terminals on another machine with `--host` (LAN messages, experimental) |
| `feditor-extend` | Customize FEditor: write macros, preview plugins, syntax files, color schemes and project command rules and install them with `feditor install`. Ships reference docs and examples |

| Item | Description |
|---|---|
| Claude Code, Codex | One row each, showing a status such as "Installed", "Not installed" or "Not detected"; use "Install", "Update" and "Remove". The locations are `~/.claude/skills` and `~/.codex/skills` (the `CLAUDE_CONFIG_DIR` and `CODEX_HOME` environment variables are honoured) |
| Update all | "Update all" at the top of the page updates every installed skill that is out of date at once. FEditor also checks at startup and, if any are out of date, shows a dialog with "Update all", "Open settings" and "Later" |
| Custom folder | "Install to folder…" and "Remove from folder…": for example `.claude/skills` in a project; the skill goes into a folder named after it (`feditor-terminal`, `feditor-extend`) inside that folder |
| Safety | Only the skill's own files are touched; a `SKILL.md` with the same name that is not FEditor's is neither overwritten nor deleted; removing deletes only the files FEditor wrote and keeps anything you added |

After installing, restart the agent (or start a new conversation) so it loads the skill.

### Installing macros, plugins, syntax files, color schemes and project command rules

`feditor install KIND FILE [--name NAME]` puts a file at a fixed place in the config folder (it is what an AI coding agent uses with the `feditor-extend` skill). FEditor must be running; its window shows a **confirmation dialog** with the kind, the destination and the whole content (scrollable), and nothing is written until you press "Install" (the default button is "Cancel"). The command waits for your answer.

| Kind | File | Goes to | Afterwards |
|---|---|---|---|
| `macro` | `.js` | `macros/` | Shows up in the macro panel right away |
| `preview` | `.js` | `previews/` | Loaded **immediately**, no restart of FEditor needed |
| `syntax` | `.conf` | `syntax/` | Takes effect **immediately**, files that are already open pick it up, no restart needed (only a file you copy into the folder by hand needs a restart) |
| `theme` | `.conf` | `themes/` | Shows up **immediately** in the settings panel's scheme list; just pick it |
| `project` | `.toml` | `project-commands/` | Takes effect **immediately**; the runtime list on the status bar shows the new commands |

- **Removing**: `feditor uninstall KIND NAME` (NAME is the file name without extension; for syntax files the file type name, e.g. `Pascal`, works too) shows a confirmation dialog (default button "Cancel") and only deletes that one file after you press "Remove". You can also press the remove button next to an entry in the settings panel (preview, color scheme, syntax and project command lists), or the trash icon in the macro panel. Removal takes effect **immediately, no restart of FEditor needed**: syntax goes back to its previous coloring, a theme using the removed scheme falls back to the default scheme, a plugin is unloaded, project command rules are no longer used.
- **Applying the examples**: the "Examples" page of the settings panel lists the examples that ship with FEditor (macros, preview plugins, syntax, color scheme, Go project commands), split into "Will be applied" and "Skipped"; click a file name to read the whole file, and one button installs them all and they take effect immediately. An example is skipped, never overwritten, when you already have a file with that name or one that does the same job (same language, a scheme with the same name, a plugin for the same extension, …).
- **Safety**: the name may only contain letters, digits, spaces, `-`, `_` and `.`, with no path; the content is checked with FEditor's own parsers and a broken file is not installed; when a file with the same name exists the dialog says it will be overwritten; the size limit is 256 KB.
- How to write these files: [Macro manual](docs/macros.en.md), [Preview plugins](docs/preview-plugins.en.md), [Customization and the settings file](docs/customization.en.md), [Project command rule files](docs/project-command-rules.en.md). For the protocol see [Command line and single-instance communication](docs/cli-ipc.en.md).

> Limits: `FEDITOR_TERMINAL` only exists in terminals **opened after** this change (restart an existing shell); environment variables may not survive ssh or WSL; with several FEditor windows (`-n`), only the first one (the one holding the socket) receives commands. For the protocol and transport details see [Command line and single-instance communication](docs/cli-ipc.en.md).
>
> By default Codex lets several windows share one background process, so the `FEDITOR_TERMINAL` seen inside it can belong to another terminal. In a **PowerShell terminal**, typing `codex` automatically switches to the embedded server (`--no-daemon`), so it reads its own id (restart `codex` for it to take effect); cmd, bash and zsh have no such protection, so rely on the `to #ID` in the message and `--as`. Why, and the details: [Codex and environment variables](docs/codex-daemon-env.en.md).

## Basics

Operations are driven by **toolbar buttons**; there are no menus. Buttons show only icons, with the text description (and shortcut) in the tooltip.

The buttons of **confirmation dialogs** (unsaved changes, rename, delete, install and so on) have **access keys**, shown as an underlined letter, for example <u>S</u>ave, Do<u>n</u>'t save, <u>C</u>ancel. In a dialog without a text box, pressing the letter alone is the same as pressing that button; in a dialog with a text box (for example rename) the letter would be typed into the box, so press **Alt+letter** instead. Enter always presses the first button and Esc cancels. Letters never repeat within one dialog; the Chinese interface puts the letter in parentheses, as in "儲存(<u>S</u>)".

| Button | Shortcut | Description |
|---|---|---|
| New / Open / Save / Save As | Ctrl+N / O / S / Shift+S | Basic file operations; unsaved changes are asked about before closing or switching documents |
| Find & Replace | Ctrl+F (replace Ctrl+H), F3 / Shift+F3 | Opens the find panel, searching the current document (see below) |
| Find in a Folder | Ctrl+Shift+F | Opens the same panel with the scope set to a folder |
| Terminal (`>_`) | Ctrl+Shift+` (new), Ctrl+` (cycle focus) | Adds a terminal tab (see below) |
| Preview (eye) | Ctrl+Shift+P | Toggles the preview pane (see below) |
| Macro panel / rerun | F5 (rerun) | Run, set a shortcut for, edit and delete macros; a failed macro rolls back all changes |
| Record macro | | Starts / stops recording keys and input and saves them as a macro |
| Settings (⋯, left of the window buttons) | | Interface language, appearance, color scheme, font, font size, display options; the "About" page shows the version |
| Font size | Ctrl +/-, Ctrl+wheel, Ctrl+0 | Adjusts the font size; when the preview pane has the focus it adjusts the preview's font size |
| Tabs | Ctrl+W close, Ctrl+Tab / Ctrl+Shift+Tab switch | See below |

**On Windows there is no system title bar; the toolbar doubles as the title bar**:

![The toolbar in a wide window](docs/images/titlebar-wide.png)

- The app icon is on the far left; minimize, maximize (restore) and close are on the far right. Empty toolbar space **drags the window** and a **double-click** maximizes or restores it; hovering over the maximize button shows the Windows 11 Snap Layouts flyout.
- The window can be resized by dragging any edge or corner.
- When the window is narrow and the toolbar does not fit, button groups move into the `»` drop-down starting from the right; settings and the window buttons stay pinned to the right and are never hidden.

  ![The toolbar in a narrow window](docs/images/titlebar-narrow.png)

- The taskbar and Alt+Tab still show "file name - FEditor"; the version number is on the "About" page of the settings panel.
- macOS keeps the system red/yellow/green buttons, with the toolbar on a transparent title bar and room left for the buttons; see [macOS: the toolbar doubles as the title bar](docs/macos-titlebar.en.md).
- On Linux the toolbar doubles as the title bar as on Windows, and the window looks like other GNOME programs:
  - The window has rounded corners and a shadow; corners are square when maximized (no shadow on X11).
  - Minimize, maximize and close are round buttons with icons from the system theme. Their position and order follow the GNOME setting; restart FEditor after changing it.

  ![The window on Linux](docs/images/linux-window.png)

- For the technical details see [Custom title bar and Windows 11 Snap Layouts](docs/windows-titlebar.en.md) and [Linux: rounded window and window buttons](docs/linux-window.en.md).

The left of the status bar shows the file path; the right shows this file's format settings: **language** (syntax highlighting), **encoding** (with BOM), **line ending**, and **reload** (re-read the file with a chosen encoding when auto-detection got it wrong), plus the caret position "Line X, Col Y" (whether a full-width character counts as 1 or 2 columns is a setting). Above the status bar is the **output panel** for messages about opened files, warnings, errors and macro output; it is collapsed to one line by default and pops open temporarily when an error appears.

## Tabs and panes

- Each opened file is a tab with its own caret, selection and undo history. Opening a file that is already open switches to it instead of duplicating it. Unsaved tabs show a small red dot at the far right of the tab (replaced by × on hover).
- **The tab bar is always shown**, even with a single pane and a single tab: the layout doesn't jump as the number of panes changes, and a terminal can always be renamed by double-clicking its tab.
- **Double-click a tab to rename the file**: only the base name is selected at first, and pressing Enter really renames the file on disk. An invalid name, an existing file with that name, or another tab already showing that file is explained in the dialog and nothing is overwritten. For a tab that was never saved, double-clicking opens "Save As".
- **Split panes**: drag a tab to the left, right or bottom of the editor area to split off a new pane in that direction (the area is previewed while dragging); drop it in the middle of another pane to add it to that pane's tab bar. Panes can be split again and again in any combination, the gaps can be dragged to resize, and a pane never gets smaller than 240×140 points. Press Esc while dragging to cancel.
- **Switch panes with the keyboard**: `Alt+Arrow` moves the input focus to the nearest pane in that direction (the preview pane and terminals count too); when several panes lie in that direction, the one directly facing the current pane wins, then the upper and the left ones. When there is no pane that way the keys go to the editor as usual (`Alt+Up/Down` move the line). The modifier can be changed on the "Shortcuts" page of the settings panel to `Ctrl+Alt`, `Ctrl+Shift` or `Alt+Shift`, or turned off.
- The pane with the accent-colored border has the **focus** (click to change it); find, save, macros and the status bar act on its current tab. Closing the last tab of a pane closes the pane; you can also press the button at the right end of the tab bar to close a pane, and its tabs (terminals included) are closed with it; unsaved documents are asked about first (with "Don't save all" when more than one is unsaved).
- When tabs do not fit there is no scroll bar: thin `<` `>` arrows on both sides scroll (the mouse wheel works too), and the `v` "Choose a tab" dropdown on the right picks one directly.
- **Reorder tabs**: drag a tab along its own tab bar and drop it to insert it there (a line marks the insertion point while dragging; Esc cancels). At the bottom of the "Choose a tab" dropdown the tabs can be sorted by name, ascending or descending (case-insensitive, numbers compared by value).
- **Remembers where you left off**: after closing and reopening, all panes (their tabs, the active tab, carets, divider ratios, the preview pane and terminal tabs) are restored; files that no longer exist are skipped. Terminals come back as fresh shells, starting in the folder they were in and running the same shell.
- **AI agents resume their conversation**: if an AI agent such as Claude Code or Codex was still running in a terminal when you closed FEditor, the next start runs its "resume the last conversation" command in the restored terminal (`claude --continue` for Claude Code, `codex resume --last` for Codex), resuming the most recent conversation in that folder. Turn it off under "AI Agent" on the Settings → Terminal page; the "Agent table…" button opens `agents.conf` to add your own agent or replace a built-in command (restart after editing). See [AI agent resume](docs/agent-resume.en.md).
- **External change detection**: when another program changes a file, it is reloaded automatically if you have no unsaved changes (the caret is kept); otherwise you are asked, and a background tab is marked "(changed on disk)" and asks when you switch to it. When a file is deleted or moved, its tab is marked "(deleted)", the content is kept, and saving recreates the file.

## Preview

The **eye** button on the toolbar opens a preview pane to the right of the current pane, showing a preview of the **document that currently has the focus**, updated as you type, and also when another program changes the file (the editor reloads it automatically). There is only one preview pane in the whole program, shared by all documents. **The preview of Markdown scrolls together with the editor**: scroll one side and the other follows to the matching passage (it can be turned off on the "Preview" page of the settings).

The kind of preview is decided first by the file type chosen under "Language" in the status bar, so a new, unsaved document set to Markdown can be previewed as you edit. With "Auto" the file extension decides, and the content is examined only when there is no extension. "設定檔" (config files) and "HTML/XML" cover several formats; when the extension does not tell them apart, the content decides between TOML and YAML, and whether it is an SVG.

| File | What the preview looks like |
|---|---|
| Markdown (`.md`) | Headings, bold / italic, links, lists, quotes, code blocks, tables (with column alignment), local images; of the HTML only `<kbd>`, `<picture>` / `<img>` (picking the image for the light or dark theme) and `<br>` are understood |
| CSV, TSV | A table with draggable column widths |
| JSON, TOML, YAML | A collapsible tree; on a syntax error, the line and column of the error |
| SVG | The drawing itself, updated as you edit; scales with the preview font size (Ctrl +/−, Ctrl+wheel), scroll when zoomed in |
| Diagram files: Mermaid (`.mmd`, `.mermaid`), DOT (`.dot`, `.gv`) | The whole file drawn as one diagram, updated as you edit; copying, saving and scaling work as for diagrams in Markdown (see below) |

More about the Markdown preview: the **front matter** between `---` lines at the top is drawn as a tinted block with colored bold field names; a code block with a language (` ```rust `, ` ```py `…) is **syntax highlighted** with the editor's color scheme; quotes, tables and inline code each have their own background, and lines and headings have more room.

A ` ```mermaid ` code block in Markdown is drawn as a **flowchart, sequence diagram, pie chart, state diagram**, etc. (in your editor font, no network, following the dark / light theme). Move the mouse over a diagram and **Copy** and **Save** buttons appear at its top-right corner: copy the Mermaid source, the text inside it, the image or the SVG, or save it as an SVG / PNG file (right-click opens the same lists). If it cannot be drawn, the source and the reason are shown. ` ```dot ` blocks (also ` ```graphviz ` and ` ```gv `) are drawn as **DOT (Graphviz) graphs** too, without installing Graphviz; Mermaid and DOT diagrams all scale with the preview font size. See [Mermaid and DOT preview](docs/mermaid-preview.en.md).

- **Math**: `$E = mc^2$` (inline, baseline aligned with the text beside it) and `$$…$$` (display, centered) in Markdown are drawn as typeset LaTeX formulas, also in headings, quotes and tables; the color and size follow the preview, and **Copy** / **Save** buttons appear over a formula: copy its LaTeX source, image or SVG, or save it as an SVG / PNG file. A mistake shows the source and the reason. See [Math preview](docs/math-preview.en.md).

Links in the preview: URLs, e-mail addresses and the like go to the default browser; a link to a **local file** (a relative path is relative to the document's folder) opens in a new editor tab, or switches to it if it is already open; an `ssh://` link first shows the host, user and port, and runs `ssh` in a new terminal tab only after you press "Connect" (the `ssh` command must be installed). While the preview pane has input focus (click it), you can browse the Markdown preview with the keyboard:

| Key | Action |
|---|---|
| Home / End (also with Ctrl) | Very top / very bottom |
| PageUp / PageDown | One page up / down |
| Up / Down | A small step |
| Space / Shift+Space | One page down / up |

The preview pane can be dragged anywhere in the layout, and clicking it lets Ctrl +/- adjust its own font size. To preview other file types, write a JavaScript **preview plugin** (see [Preview plugins](docs/preview-plugins.en.md)); `examples/previews/` has ready-made ones, for example JSON Lines (`.jsonl`) as a table.

## Terminal

The `>_` toolbar button (Ctrl+Shift+`) adds a terminal running the system's default shell (`$SHELL` on Unix; on Windows PowerShell 7 first, then Windows PowerShell, then cmd).

- **A terminal is a kind of tab**: its label is "Terminal 1", "Terminal 2", ..., with the icon of the shell it runs in front (see below), and you can **double-click the label to name it yourself** (leave it empty to go back to the default). When a program (such as Codex CLI) sends a notification (a bell) while the terminal is unfocused, a bell icon appears at the far right of the tab and the taskbar button flashes if the window is in the background (a notification can be a bell character or an OSC 9, OSC 777 or OSC 99 sequence); when a program asks for focus reporting FEditor tells it whether the terminal has the focus, which is how such programs know whether to notify. The label starts with the terminal's name (the default "Terminal 2", or the name you gave it), followed by what it is doing now: a title set by the program inside (such as Claude Code) reads "Terminal 2 · ✳ Claude Code" and goes back to the folder when the program exits, so two terminals in the same folder can still be told apart. The label follows the shell's current folder and reads "Terminal 2 · feditor" ("Server · feditor" for one you named "Server") (supported for PowerShell, cmd and the shells on macOS / Linux; on Windows also for shells that send OSC 7 such as Git Bash, but not yet for WSL); adding a terminal while the input focus is in a terminal starts it in that terminal's current folder. Drag the tab like a text tab: drop it in the middle of another pane to join that pane's tab bar, or at a pane's side to split it into a new pane. While another tab is shown, the shell keeps running in the background.
- **Close a terminal tab with `Ctrl+W`**: while a terminal has the focus, `Ctrl+W` closes its tab, just like a text tab. When something is still running under the shell (a running `ping`, Claude Code, ...) it asks first, because closing ends that program too; a shell sitting at its prompt closes right away. To turn it off, untick "Ctrl+W" in the settings panel's Terminal group and `Ctrl+W` goes to the shell as usual (delete the previous word). Closing with the tab's ✕ asks the same way when a program is running.
- **Default terminal and the list of shells**: next to the toolbar's terminal button is a dropdown arrow listing the shells found on this machine (Windows: PowerShell 7, Windows PowerShell, cmd, Git Bash, WSL, Nushell; macOS / Linux: the ones that exist among `$SHELL` and `/etc/shells`); each entry has that shell's icon in front (on Windows taken from the executable itself, the same as in File Explorer; elsewhere a generic terminal icon) to tell them apart. Pick one to add a terminal with it, affecting only that terminal. The button itself uses the **default terminal** (the "Terminal" group of the settings panel; choose from the same list or write your own command; unset means the system default). Terminals that are already open are not affected by later changes to the setting.
- **Open as administrator (Windows, for emergencies)**: when you briefly need full privileges (changing system settings, reading or writing a protected folder, ...), **hold Ctrl** and click the toolbar's terminal button, or hold Ctrl and pick a shell in the dropdown. Windows shows User Account Control (UAC); the terminal opens after you press "Yes". It is meant for short emergencies, to be closed when you are done: **it is not saved in the session, does not appear after restarting FEditor, and does not come back as a normal-privilege terminal**.

  ![Left: an administrator terminal (shield, orange label and frame; `net session` shows an empty list). Right: a normal terminal (the same command is denied)](docs/images/elevated-terminal.png)

  | Item | Details |
  |---|---|
  | How to tell it apart | A shield in front of the tab, the whole label in orange, "(Admin)" after the name, and a thick orange frame around the terminal |
  | Check that it really is administrator | Type `net session`: an administrator sees "There are no entries in the list.", a normal user "Access is denied." |
  | Pressing "No", or waiting too long | The terminal area shows the reason; it gives up after 2 minutes |
  | Closing | Press the tab's ×, or type `exit` inside; the administrator processes end with it |
  | `feditor file` inside it | The file is opened by the normal-privilege FEditor, so files only an administrator can read or write fail to open. To edit such files, open a separate FEditor as administrator with `feditor --instance admin` |
  | `feditor terminal send` | Refused with an error, so that normal-privilege programs cannot use it to run commands as administrator |
  | Limits | Windows only; it may fail to connect when UAC asks for another administrator's name and password (not tested) |

  Design, and what was and was not done about security: [The administrator terminal](docs/elevated-terminal.en.md).
- Ctrl+` cycles the focus through the terminals and returns to where you were after the last one. The tab closes when the shell exits (type `exit`) or you press its ×.
- Supports colors, full-screen programs, IME, copy and paste (Ctrl+C copies when text is selected and interrupts otherwise), mouse-drag selection and wheel scrolling. Colors follow the current color scheme, and text whose contrast with its background is too low is adjusted until it is readable.
- **The Windows build bundles Microsoft's newer ConPTY**: the one built into Windows swallows the questions programs ask the terminal (background color and so on), so programs such as Codex cannot tell whether the terminal is light or dark and use the wrong colors. FEditor embeds Microsoft's ConPTY in the executable and unpacks it to `%LOCALAPPDATA%\feditor\conpty\` the first time a terminal is opened; nothing to install, and the terminal's environment variables are not changed. For the license see [Third-party notices](THIRD-PARTY-NOTICES.md).
- When a program asks for mouse reporting (vim, htop and the like), mouse events are sent to it; holding Shift still lets you select text.
- **URLs**: hold Ctrl and move the mouse over a URL (`http`, `https`, `ftp`, `file`) and the whole URL is underlined and the pointer becomes a hand; click to open it in the default browser. URLs that wrap over several rows work too. This holds while a program such as Claude Code or Codex has mouse reporting on: a Ctrl+click on a link is handled by FEditor and is not sent to the program. Hyperlinks a program marks with OSC 8 (the text and the address can differ) open the same way with Ctrl held, and the tooltip shows the real address; only `http`, `https` and `mailto` open. When a program asks for the terminal's foreground or background color (OSC 10 / 11), FEditor answers with the current color scheme; when a program asks to copy with OSC 52, the text goes to the system clipboard (requests to read the clipboard are not answered).
- **Search**: press Ctrl+F while a terminal has the focus (the same as in the editor) and a search bar appears in its top-right corner. While a full-screen program such as vim or less is running, Ctrl+F still goes to the program. It searches as you type, ignoring case and including the history scrolled out of view; matches are highlighted, Enter finds the earlier match, Shift+Enter the later one, and Esc closes it.
- **Running Codex in a PowerShell terminal**: by default Codex lets all windows share one background process, so the commands it runs can read the `FEDITOR_TERMINAL` of **another terminal** (and `--from` then names the wrong sender). FEditor's PowerShell terminals (7 and 5.1) therefore define a `codex` function: you type `codex` as usual, and it adds `--no-daemon` automatically, so Codex uses its embedded server and the commands inherit this terminal's own environment: each terminal reads its own `FEDITOR_TERMINAL` (and `PATH`). The cost is that a Codex started this way does not share the background process, so windows cannot see each other's sessions.

  | Item | Details |
  |---|---|
  | What actually runs | `codex --no-daemon …your arguments` |
  | When it takes effect | A `codex` **newly started** in a FEditor PowerShell terminal; one that is already running must be restarted |
  | What it does not do | Runs unchanged outside a FEditor terminal; leaves a function or alias of your own called `codex` alone; does not add it again when you already pass `--no-daemon` or use `--remote`; changes neither environment variables nor `PATH` |
  | cmd, bash, zsh, WSL | No such protection: when replying, use the `to #ID` of the message with `--as`, which is always right |

  To check it yourself: in a FEditor PowerShell terminal type `codex`, then `!echo $env:FEDITOR_TERMINAL`; it should be this terminal's id. Why, how it was verified and the alternatives: [Codex and environment variables](docs/codex-daemon-env.en.md).

## Editing

- **A custom-drawn editor area** that draws only the visible lines, so it stays smooth however large the file is. Chinese and other full-width characters always take two columns so that letters and digits line up from row to row; the caret moves by "character" (combining marks and emoji count as one).
- **Common operations**: arrow keys, Home / End, Ctrl+arrows (by word), Shift to select, Ctrl+Z / Y undo and redo, Ctrl+X / C / V. Enter keeps the previous line's indentation; double-click selects a word and triple-click a line.
- **Line operations**: Alt+Up / Down move a line, Shift+Alt+Up / Down duplicate it, Ctrl+Shift+K deletes it, Ctrl+/ toggles a comment, Ctrl+] / Ctrl+[ indent and unindent.
- **Drag and drop text**: press on selected text and drag to move it to where you release (a line marks the drop position and a translucent copy of the text follows the pointer; hold Ctrl, Cmd on macOS, when releasing to copy instead; Esc cancels). A move is a single undo step. **Windows**: you can also drag text in from a browser or another program, into the editor (inserted where you release) or into a terminal (pasted).
- **Multiple carets and rectangular selection**: Ctrl+click adds a caret, Ctrl+D selects the next occurrence of the same text, Alt+drag selects a rectangle, Esc returns to a single caret.
- **Word wrap**, **syntax highlighting** (Rust, C/C++, Java/C#, JavaScript/TypeScript, Python, Go, Shell, SQL, CSS, Lua, JSON, TOML/INI/YAML/.env, HTML/XML, Markdown, Mermaid, DOT and more; pick the language by hand in the status bar, or define your own), **line numbers** and **showing whitespace** can all be toggled in the settings panel.
- **Undo** works in units of "one operation": continuous typing and continuous deletion count as one step each; a single replace, replace all, and a whole macro are one step each.
- **IME**: composition text is drawn at the caret with an underline and does not pollute the undo history; the candidate window sits at the composition.
- **File format**: the encoding is detected automatically (BOM → UTF-8 → Big5, etc.), the original line ending (CRLF / LF / CR) is remembered and restored on save; saving writes a temporary file and renames it, a character the target encoding cannot represent makes the save **fail** instead of being silently replaced, and overwriting is refused when the file had bytes that could not be decoded.

## Find & Replace

- Find, replace, and find in a folder are all in the **same panel** (docked to one edge of the window and taking that whole edge, on the right by default; drag the dotted grip at the left end of the input row to move it to the top, bottom, left or right edge, and drag the divider between it and the other panes to resize it): Ctrl+F opens it and searches the current document, Ctrl+Shift+F opens it with the scope set to a folder, and Ctrl+H also expands the replace field.
- The scope is switched with the "folder" button on the second row: when off, the current document (including unsaved content) is searched as you type; when on, a folder is searched (by default the folder of the current tab's file, which you can change), the "include subfolders" button next to it (off by default) decides whether subfolders are entered, and Enter or the search button starts the search. In current-document scope the second row also has an "in selection" button: select text first, then press it, and find, replace and the hit list work only inside that text (searching wraps around inside it); the editor tints the range, and switching tabs cancels it.
- Results are shown in two tables: stacked vertically in a narrow panel, and when the panel is wide enough (about 880 points or more) the hits sit to the right of the input field and options with the file list under them; counts and progress follow the table titles. The top one lists the files (file name and number of hits; folder scope only), the bottom one lists the hits of the selected file (line number and the text around the match, with the match highlighted). In folder scope the results appear while the search is still running; click a file or a hit to open it with the caret on the match; when a table has focus the arrow keys, PageUp / PageDown and Home / End move through the hits, and F3 / Shift+F3 move to the next / previous result.
- Tab in the search or replace box only moves between those two boxes; the other buttons are meant to be clicked with the mouse.
- Three options: regular expression, match case (off by default), whole word; it wraps around when nothing is found. Hovering over the "regular expression" button shows a syntax cheat sheet.
- Regular expressions use Rust `regex` syntax (guaranteed linear time, so a badly written pattern cannot hang the program); in the replacement `$1` and `${name}` insert groups, `\n` and `\t` stand for newline and tab, and a literal `$` is written `$$`.
- Changes made by replacing can be undone with Ctrl+Z: a single replace and replace all are one step each.
- **Folder scope** accepts a file name filter (such as `*.rs;*.toml`), runs in the background and can be stopped at any time. It detects encodings automatically and skips binary files, files over 20 MiB, and `.git` / `target` / `node_modules`; at most 5000 results are listed (every match is one result, so a line with three matches lists three).
- **Folder scope can replace too**: select a row in the table and press "replace this match" to open that file, replace in its tab (undoable) and move on to the next result; "replace all" asks first: files already open in tabs are changed in their tabs (undoable, not saved yet), the other files are written to disk directly (keeping their encoding and line endings; this cannot be undone).

## Context menus

Right-clicking these places opens a menu with only the items that make sense there:

| Where | Items |
|---|---|
| Editor | Cut / Copy / Paste / Select all; **Surround with** (built-in brackets, quotes and Markdown marks, or type your own prefix and suffix, save it to the menu, and edit or remove it later); **Remove surrounding** (detected automatically, or type the prefix and suffix to remove); search only in the selection, search the selected text or the word under the caret, search in folder; Convert (case, sort lines, remove duplicate lines, reverse lines); line operations; Code (comment, indent, format); Macros; Open link when the caret is on a link |
| Tabs | Rename; close this / others / left / right / all tabs (asking for each unsaved one); copy full path, copy file name; reveal in the file manager; open the folder in a terminal |
| Terminal | Copy, Paste, Select all, Find, Clear scrollback; "Open in the editor" when the selection is an existing file path (understands `path:line:col`); open the selected text in a new tab |
| Search results | Copy full / relative path, reveal in the file manager, exclude this file from the results; the hit table adds copy the text of this line and copy path and line number |
| Markdown preview | Copy the Markdown source of this block (the block is found from where you clicked); diagrams and formulas keep their own copy and save lists |

- While the program running in a terminal asks for mouse reporting (vim, htop, Claude Code and the like), the right button belongs to that program and no menu opens; hold Shift while right-clicking to get FEditor's menu.
- Custom "Surround with" items are stored in the settings file as `wrap_custom = prefix|suffix` (one per line, at most 30) and are shown apart from the built-in ones.
- For the design and implementation see [Context menus](docs/context-menus.en.md).
## Appearance and settings

The "⋯" on the right of the toolbar (left of the window buttons) is the **settings** panel; its last page, "About", shows the version:

- **Interface language**: a three-state button (follow system / Chinese / English), effective immediately.
- **Appearance**: a three-state button (follow system / light / dark).
- **Color scheme**: choose one for light and one for dark **independently**. 11 dark schemes are built in (EVA is the default, plus Dracula, Monokai, Solarized Dark, One Dark, Nord, Gruvbox Dark, Tokyo Night and three Catppuccin flavors) and 7 light ones (Default Light, Solarized Light, GitHub Light, One Light, Gruvbox Light, VS Code Light+, Catppuccin Latte). "Edit current scheme..." lets you adjust all 41 colors (including the terminal's 16) and save the result as a custom scheme.
- **Font**: only monospace fonts are listed; the default is the operating system's default monospace font. Adjust the **font size** in the panel or with the shortcuts; the two stay in sync. The terminal's **font** and size can be set separately (the "Terminal" group of the settings panel); by default it follows the editor's font.
- **Display options**: line numbers, highlighting the current line, showing whitespace, syntax highlighting, word wrap.
- **File Explorer / Finder context menu**: tick "Add to the context menu" on the "Interface" page of the settings panel (labelled "File Explorer" on Windows and "Finder" on macOS) and the context menu of a file gains "Open with FEditor", while a folder (and the empty space inside a folder) gains "Pick files to open with FEditor...", which shows the "Open file" dialog starting in that folder. On Windows it is written to the current user's registry (no administrator rights needed), and the new Windows 11 context menu shows it under "Show more options"; on macOS a folder also gains "Open in FEditor terminal", which opens a terminal tab in that folder (one for each folder you selected), and three Finder services are generated in `~/Library/Services`, found in the "Services" submenu (to have them in the "Quick Actions" submenu too, tick them in System Settings → Privacy & Security → Extensions → Finder). Untick to remove. If the program moves or the interface language changes, the entries are refreshed on the next start. There is no such feature on Linux yet. You can also give several paths on the command line: `feditor a.txt b.txt folder`. When a FEditor is already running, starting with paths (including from the context menu) hands the paths to it and brings its window to the front instead of opening a new window; otherwise it starts itself. Starting without paths (for example from the Start menu) always opens a new window. The FEditor instances coordinate over a local socket (a Unix domain socket on Linux and macOS, AF_UNIX on Windows; no network port is used and only the same user can connect). To run two independent FEditors side by side, separate them with `--instance NAME`; see [Command line and single-instance communication](docs/cli-ipc.en.md).

  On macOS there are two ways in, and they differ:

  | | "Open With" | "Services" (the switch above) |
  |---|---|---|
  | Setup | none — it is there once `FEditor.app` is installed | tick "Add to the context menu" in the settings panel |
  | Files | FEditor is listed for text-like files | every file gets "Open with FEditor" |
  | Folders | not available | "Pick files to open with FEditor…" |
  | Where | right-click → "Open With" | right-click → "Services" |
  | Also | "Get Info" can make FEditor the default app for a file type; files can be dropped on the Dock icon | |

- **Automatic runtime environment (Python)**: when you open a `.py` file the status bar (left of the language) shows the Python it found, e.g. "Python 3.12.1 · .venv". Search order: (1) from the file's folder upwards, look in every level for a virtual environment folder (`.venv`, `venv`, `env`, which must contain `pyvenv.cfg`), stopping at the level that has `.git`, the home folder or the disk root, so another project's environment is never used; (2) the environments that `VIRTUAL_ENV` and `CONDA_PREFIX` point to; (3) the global `python3`/`python` on `PATH` (on Windows also the `py` launcher, excluding the Store's fake shortcut). Every candidate is checked in the background by running `--version`, so a broken environment is skipped; results are cached for 30 seconds (5 seconds when nothing was found) and the search also repeats when the window comes back to the front, so an environment you just created in a terminal shows up quickly; when nothing is found there is a search-again button next to it, and the search runs in the background and never blocks the window. That status bar cell is a dropdown (set apart by separators on both sides); open it to see all candidates with their versions, pick another interpreter by hand (remembered per project in the settings file as `runtime.<project folder>`), go back to "Auto", or "Search again". **When a terminal is opened**, if a project virtual environment was found (or an interpreter was picked by hand) the shell's `PATH` gets it in front and `VIRTUAL_ENV` is set, so `python` in the terminal is the project's (no `activate` needed; works for pwsh, cmd, bash and zsh); terminals that are already open do not change, reopen them to apply it. The search rules are data (`Rule` in `ui/src/runtime_env.rs`), so supporting another language only needs another rule.
- **Run the current file in the terminal**: the "Run" button next to the toolbar's terminal button (a terminal prompt with a small play triangle at the bottom right; the dropdown beside it sets the **command-line arguments**, remembered per file in the settings file as `run_args.<file path>`, appended after the file as typed and parsed by the terminal's shell, so quoting and variables follow that shell's rules; pressing Enter in the field or "Run" runs right away) runs the current file in a terminal tab with the environment chosen (or found automatically) in the status bar; a Python file runs `<interpreter> "file"`. Unsaved changes are saved first, and a file that was never saved cannot be run; Python and shell scripts whose interpreter can be told are supported: the first-line shebang is checked first (`#!/bin/bash`, `#!/usr/bin/env zsh`...), then the extension (`.sh`/`.bash` use bash, `.zsh` uses zsh, `.ps1`/`.psm1` use PowerShell (pwsh, then powershell), `.bat`/`.cmd` use cmd); **a file with an unclear extension and no shebang is not treated as a runnable script**, so the status bar shows nothing and the run button is greyed out. A shell script's interpreter is only looked up on `PATH`; on Windows, bash skips the `bash.exe` in `system32` and `WindowsApps` (those are WSL entry points) and uses the real `bash.exe` inside the Git folder that `git-bash` (a scoop shim also works) belongs to, then Git's default install folders, is checked in the background the same way, shows its version in the status bar and can be changed by hand (Python and each shell are remembered separately). The first run opens a terminal and later runs reuse the same one (no new terminal each time); before running again it sends Ctrl+C to stop the previous run that has not finished and changes to the file's folder; if that terminal was closed a new one is opened. The command is quoted correctly for the terminal's shell (bash/zsh, PowerShell, cmd).
- **Project commands (Rust, Python and JavaScript/TypeScript projects)**: when a file such as `.rs`, `.py`, `.js` or `.ts` is open, FEditor looks upwards from its folder for a project configuration file (`Cargo.toml`, `pyproject.toml`, `package.json`; the search stops at a folder with `.git`, the home folder or the disk root, as above) and puts the commands it can run in the "Project commands" section of the status bar dropdown; the Run button then uses it. Rust gets `cargo run` (`cargo run --example name` for files under `examples/`, `--bin name` under `src/bin/`), `cargo test` and `cargo build`; Python projects that use uv (a `uv.lock` or `[tool.uv]`) get `uv run file` and the `[project.scripts]` entries, poetry projects get `poetry run python file`, and scripts already installed in the project's `.venv` run directly. A single-file script with embedded PEP 723 metadata (`# /// script`) gets `uv run file`; `test_*.py` and `*_test.py` files get a command that tests just that file when the project has pytest; the `scripts` in `package.json` become `npm run name` (the tooltip shows what each really runs) and Run only starts one after you have picked it in the list. Beyond 12 commands the rest go under "More…". **When the tool a command needs (`cargo`, `uv`, `poetry`, `npm`) is not on the system or cannot run, no item that could not run is offered**; the list only has one pale line of text (for example "Found a project configuration (pyproject.toml, uv.lock), but uv is not installed") with an install hint in its tooltip; press "Search again" after installing it. The default is still the interpreter (Rust has none, so the first project command is used); a project command picked by hand is remembered per project in the settings file, and picking an interpreter or "Auto" cancels it. The search only reads configuration files and checks that the tool works (`--version`); **it never runs a command from the project**; extra arguments go to the program itself (after `--` where the tool needs it). **You can add other kinds of projects**: all these commands come from TOML rule files, and your own go in the `project-commands` folder of the settings folder, see [Project command rules](docs/project-command-rules.en.md); the design is in [Project commands](docs/project-commands.en.md).
- **Open by default (double-click opens in FEditor)**: tick "Open files in FEditor when double-clicked" under "Open by default" on the settings panel's Interface page, then tick which categories FEditor should take over: source code (`.py .rs .js .c .go .sh .ps1 .css`...), config files (`.json .toml .yaml .ini .env`...), markup (`.html .xml .md`...) and plain text (`.txt .log .csv`); hover a category to see its extensions. Only source code and config files are ticked by default. Files that are executed when double-clicked (`.bat`, `.cmd`, `.exe`...) are not included. Unticking it (or a category) restores everything.
  - **Windows**: written to the current user's registry (no administrator needed). FEditor appears in the "Open with" list of these extensions and under the system's "Default apps"; extensions that have no default program yet are set to FEditor directly. **Extensions you already chose a default program for cannot be changed by a program on Windows**; FEditor lists which ones they are and opens the system's "Default apps" page (on FEditor) so you can change them yourself.
  - **macOS**: uses Launch Services to make FEditor the default handler of the content types of these extensions; the original handlers are kept in `file-assoc-backup.txt` in the settings folder and restored when you untick it. It needs the packaged `FEditor.app` (in the Applications folder).
  - **Linux**: writes `~/.local/share/applications/feditor.desktop` and, in `~/.config/mimeapps.list`, puts FEditor first for these MIME types (the previous ones stay behind it; removing FEditor restores them).
  - Settings file: `file_assoc = true|false` and `file_assoc_groups = code,config` (category names: `code`, `config`, `markup`, `text`). While it is on the setting is applied again at every start, so it follows the app if it is moved.
- **The system's default terminal (Windows, macOS, Linux)**: tick "Make FEditor the system's default terminal" under "System terminal" on the settings panel's Terminal page, and terminal programs started outside FEditor run in an FEditor tab. Untick to restore the previous setting. The system's registration decides whether it is on: if you later pick another terminal in the system settings, FEditor does not take it back. (This is not the "Default terminal" setting, which chooses the shell that new terminals inside FEditor run.)
  - **Windows**: double-clicking a `.bat`, `.cmd` or `python.exe` in File Explorer, or starting `cmd` or PowerShell from Run or the Start menu, opens an FEditor terminal tab instead of a separate console window (added to a pane that already has a terminal, if there is one); FEditor starts by itself when it is not open. Requires Windows 11 or Windows 10 22H2 and a recent [Windows Terminal](https://aka.ms/terminal) (only its system components are used, its window does not open).
  - **Limits on Windows**: programs run as administrator keep their own console window; the default terminal list in Windows Settings does not show FEditor (that list only takes packaged programs); these tabs are not saved in the session and have no `FEDITOR_TERMINAL` and similar variables. If FEditor is moved or deleted, Windows falls back to the classic console window.
  - **macOS**: there is no system-wide "default terminal"; what can be set is what runs `.command`, `.tool` and extensionless Unix executables double-clicked in Finder. FEditor first asks whether to run or edit the file (Enter runs it; "Always run, don't ask again", or unticking "Ask before running" in the settings, stops asking), then opens a terminal tab and runs it from your home folder. `.sh` files still open for editing. FEditor also takes over `ssh://` links: it shows the host, user and port, and runs `ssh` in a new terminal tab only after you press "Connect" (web pages can send such links too, so it asks every time). Requires the packaged `FEditor.app` (in the Applications folder). Programs that ask for the Terminal app by name are not affected.
  - **Linux**: when the desktop opens a terminal, or runs a program that needs one (a `.desktop` file with `Terminal=true`), it opens in an FEditor tab. Works directly on KDE; other desktops need `xdg-terminal-exec` (included since Ubuntu 25.04), and ticking the box tells you if it is missing. Ctrl+Alt+T on Ubuntu 24.10 and earlier and on KDE does not follow this setting; [here is how to change it](docs/default-terminal.en.md#33-differences-between-desktops).
  - How it works: [The system's default terminal](docs/default-terminal.en.md).
- **Terminal command (Windows)**: tick "Add the feditor command" under "Terminal command" on the Interface page and the folder FEditor is in is added to your **user** `PATH` (nothing else is changed, and it is not added again if that folder is already in `PATH`). Terminals that are already open must be restarted. **FEditor's built-in terminals do not need the tick**: when one opens, the folder holding the `feditor` command is put at the very front of that terminal's `PATH` (if it is already in `PATH` the existing entry is moved to the front, never duplicated; only that terminal is affected). After that, type `feditor file` in any terminal to open it. Unticking removes only that folder from your user `PATH`. If the app is moved, untick and tick again to point `PATH` at the new folder.
- **Terminal command (macOS, Linux)**: tick "Add the feditor command" under "Terminal command" in the settings panel's Interface page and a tiny `feditor` script is created in `~/.local/bin` (it starts the app in the background so the terminal returns to the prompt right away); after that, type `feditor file` in the terminal to open it, and when FEditor is already running the file goes to that window. A reminder dialog appears when it is added: `~/.local/bin` must be in your `PATH`; if it is not, add `export PATH="$HOME/.local/bin:$PATH"` to `~/.zshrc` (`~/.bashrc` for bash) and restart the terminal. Unticking removes it; only a script FEditor created itself is touched, a different file with the same name is never overwritten or deleted. If the app is moved, the next start updates the path inside the script.

  If FEditor is missing from "Open With" after an upgrade, make sure `FEditor.app` is the new version (an old copy keeps its old registration); if needed, re-register it with `lsregister -f`.
- **Tab width and spaces instead of Tabs**: "Tab width" in the "Editor" group of the settings panel is the default column count (4 by default); the settings panel's "File types" page lets you pick one file type from a dropdown (a syntax highlighting language, such as Python or Go) and give it its own width, every type without one uses the default, and the close button on its right removes the setting. Ticking "Use spaces" under "Typing Tab" makes the Tab key pad with spaces up to the next tab stop and multi-line indent add a Tab width of spaces (shared by every file type); Tab characters already in a file are left alone, and unindent removes either kind.
- **Convert indentation**: two toolbar buttons, "Tabs to spaces" and "Indentation spaces to Tabs", convert by the Tab width of the document's file type; with a selection only the selected lines are converted, otherwise the whole document. Tabs to spaces pads each Tab up to the next tab stop; spaces to Tabs only touches the leading indentation (one Tab per Tab width, a remainder smaller than that stays as spaces), so spaces used for alignment in the middle of a line are left alone. Macros can use `editor.run("tabsToSpaces")` and `editor.run("spacesToTabs")`.
- **Auto indent**: when you press Enter, a line ending in an opening bracket `{ ( [` (or a colon `:` in Python) indents the next line one more level, and pressing Enter between a pair of brackets (`{|}`) opens three lines with the caret on the indented middle one; typing `}`, `)` or `]` at the start of an otherwise blank indented line removes one level. Brackets inside strings and comments are ignored, and inside block comments or multi-line strings Enter only copies the indent. The rules come from the file type (Rust, C/C++, Java/C#, JavaScript/TypeScript, Go, CSS and JSON use brackets; Python uses the colon; other types just copy the previous line's indent; custom languages set `indent = brace|python|none`). The indent characters follow "Spaces instead of Tab" and the Tab width. The switch is "Auto indent" in the settings panel's editing page (on by default); turning it off goes back to just copying the previous line's indent.
- **Reformat**: the toolbar's "Reformat" button, `Alt+Shift+F` in the editor, or `editor.run("reformat")` in macros. With a selection only the selected lines are processed, otherwise the whole document; it is one undo step. Languages that use brackets get their indentation recomputed from the bracket depth (the depth is always counted from the top of the file, so selecting just a part still lines up) and trailing whitespace removed; lines inside block comments and multi-line strings are left alone. JSON is pretty-printed completely (key order kept; JSON with comments falls back to the bracket rules). Python and other types with no depth rule only get trailing whitespace trimmed and the leading indentation converted to the current setting.
- **Wrap the selection in text**: the `[ - ]` button next to "Reformat" on the toolbar opens the common choices: double quotes, single quotes, backticks, parentheses, square brackets, curly braces, angle brackets, bold (`**…**`), a Markdown code block (a ``` line before and after); below them you can type your own text for before and after (`\n` is a newline, `\t` a Tab). With a selection, one text goes before and one after, and **the selection stays on the original text** so you can wrap it again; with no selection a pair is inserted and the caret stays between them; with multiple carets or a rectangular selection each selection is wrapped on its own. The keyboard focus returns to the editor afterwards and the selection is not cleared. It is one undo step. In macros it is `editor.wrap(before, after)`, and it is recorded too.
- **Recently opened files**: the last 10 files you opened are remembered (newest first, stored as `recent = path` in the settings file). The dropdown arrow next to "Open" on the toolbar lists them (the file name plus the folder in pale text, the full path in the tooltip), one click opens one; the list can be cleared at the bottom. What counts is what you open yourself: the Open dialog, dropping on the window, hand-over from Explorer / Finder, the command line, opening from this list, and Save as; restoring the previous tabs, jumping from a search result and editing a macro do not. A file in the list that cannot be opened (deleted, moved) is removed from it with an explanation. **Windows**: right-clicking FEditor's icon on the taskbar shows a "Recent" category in the jump list; one click opens the file in FEditor (handed to the running window when there is one, whatever program the file is normally opened with); files that no longer exist are not listed, and an item you remove with "Remove from this list" is not added back. **macOS**: right-clicking the Dock icon lists the recent documents (managed by the system; needs the packaged `FEditor.app`), one click opens it; clearing the list clears the system's too. On Linux there is only the toolbar dropdown for now.
  - **Wrapping inside brackets**: when the safe margin is enabled (the "Safe margin" checkbox in the settings panel), Reformat also handles round and square brackets (call arguments, arrays): needless line breaks are joined back into one line, and what does not fit (goes past the safe margin) is broken inside the brackets. `{ }` (code blocks) are left alone, strings and trailing comments are never split, and a bracket group that contains a comment, a blank line or `{ }` is not joined. How the next line lines up depends on the language's "wrap style": `align` lines up with the first argument after the opening bracket (arguments fill each line, the closing bracket stays after the last argument); `hang` breaks right after the opening bracket, one argument per line indented one level, with the closing bracket on its own line. By default Python, C/C++ and Java/C# use `align`; Rust, JavaScript/TypeScript and Go use `hang` (with a trailing comma after the last argument). To change it: in the settings panel's "File types" page pick a file type and change its "Wrap style" (choose "Default" to go back to the language's own default); you can also write `wrap_style.<language name> = align|hang` in the settings file (e.g. `wrap_style.Rust = align`), and a custom language file can set `wrap = align|hang` and `trailing_comma = true|false`. Without the safe margin nothing is joined or broken.
- **Margin guide**: tick it to enable (on by default) and set a column (80 by default); from the right edge of that column on, the whole area to its right is tinted faintly, so on a line that runs past the guide the extra characters land in the tinted area. Columns match the display: a full-width character counts as two; the column is remembered while the guide is unticked. In the settings panel the unit of a number field (pt, cols) is written outside the field, so you only type the number.
- **Terminal**: the font size (Ctrl +/- adjusts it when a terminal is clicked, independent of the editor and the preview), the minimum contrast between text and background (can be turned off), whether tab titles show the busy spinner, and the default terminal (chosen from the detected list of shells, or your own command with arguments).
- Settings live in the config folder (Windows `%APPDATA%\feditor\`, macOS `~/Library/Application Support/feditor/`, Linux `~/.config/feditor/`); the settings panel has buttons that open the scheme and preview plugin folders directly.

The formats of custom color scheme files, custom syntax definitions and the settings file are in [Customization and settings file](docs/customization.en.md).

## Macros

Macros are JavaScript files in the `macros` folder of the config directory, one `.js` file each.

- The macro button on the toolbar opens the macro panel: run, set a shortcut (Alt/Ctrl combinations), edit the source, set the file types it applies to, rename, delete; "Show shortcuts" at the bottom of the panel opens the "Shortcuts" page of the settings panel, which lists the built-in shortcuts and those given to macros. F5 reruns the last one.
- **Recording**: after pressing the record button, the keys and input that follow are recorded; press it again to stop, name the macro, and it is saved as editable JavaScript (continuous typing is merged into one statement). Mouse actions are not recorded.
- Running a macro is **one undo step**; when it fails, the text and selection are restored to how they were before. Macros run in a sandbox with time (5 s) and memory (64 MiB) limits and cannot read or write files or use the network.

The full API and the header markers are in [Macros](docs/macros.en.md); examples are in `examples/macros/`.

## Known issues

- The IME has only been verified on Windows; macOS and Linux are untested.
- The macOS `FEditor.app` is not notarized and has not been fully tested. Right-click a file in Finder → "Open With" lists FEditor (declared as an Alternate editor for text-like files, so it does not take over the default app) and opens the file; dropping files on the Dock icon works too.
- In WSL (WSLg) the Chinese in the window title bar shows as boxes: this happens when the system locale is `C.UTF-8` (no Chinese locale installed) and is not a FEditor problem. Set `LANG` to an installed Chinese locale (for example `zh_TW.UTF-8`) and restart FEditor. Without root you can generate the locale in your home folder with `localedef -i zh_TW -f UTF-8 ~/.local/share/locale-gen/zh_TW.UTF-8` and add `export LOCPATH="$HOME/.local/share/locale-gen"` and `export LANG=zh_TW.UTF-8` to `~/.profile`.
- A single very long line (hundreds of thousands of characters) makes that line slow; above about 1,000,000 lines the vertical scroll position has limited precision (a 4-million-line, 346 MB file opens and can be edited, but the line spacing visibly jitters).
- While the IME has the focus on Windows, some Ctrl+Alt+letter combinations are swallowed by the IME.
- The terminal is experimental and is best tested on Windows so far.

## Documentation

- [Macros](docs/macros.en.md): the macro library, recording, and the full JavaScript API.
- [Preview plugins](docs/preview-plugins.en.md): write plugins to preview more file types.
- [Customization and settings file](docs/customization.en.md): custom color schemes, custom syntax, the settings file format, font details.
- [Project command rules](docs/project-command-rules.en.md): teach "Run in terminal" about more kinds of projects.
- [How the editor works](docs/internals.en.md): design and implementation details of the editor area, IME, file watching, sessions, the terminal and more.
- [What you need to know to build a terminal](docs/terminal-guide.en.md): PTY, escape sequences, input and output, IME and the Windows pitfalls, with debugging tips.
- [The system's default terminal](docs/default-terminal.en.md): how Windows hands console programs over to FEditor, why Windows Terminal is needed, how it works on macOS, and the limits.
- [The administrator terminal](docs/elevated-terminal.en.md): Ctrl+click "New terminal" to open a terminal running as administrator: why a separate helper is needed, the wire format, what was and was not done about security, and the limits.
- [AI agent resume](docs/agent-resume.en.md): how Claude Code and Codex in a terminal resume their conversation on restart: how it works, the `agents.conf` table format, matching rules and limits.
- [Command line and single-instance communication](docs/cli-ipc.en.md): the protocol behind the `feditor terminal` subcommands, terminal ids, and alternative transports.
- [Design proposal: messaging a FEditor on another machine in the LAN](docs/lan-messaging.en.md): extending `feditor terminal send` to the LAN: feasibility, security requirements, pairing and encryption, phases (not implemented).
- [macOS: the toolbar doubles as the title bar](docs/macos-titlebar.en.md): transparent title bar, aligning the traffic lights and full screen handling, written so it can be applied to other eframe apps.
- [Linux: rounded window and window buttons](docs/linux-window.en.md): rounded corners, the shadow, and button icons and placement that follow the system.
- [Custom title bar and Windows 11 Snap Layouts](docs/windows-titlebar.en.md): folding the title bar into the toolbar, resizing from the window edges, and what it took to make the Snap Layouts flyout appear.
- [Troubleshooting log: the window shakes while dragging its edge](docs/troubleshooting-resize-jitter.en.md): backend comparisons and validation of DX12/DirectComposition, replacing OpenGL and removing the one-pixel maximization exception.
- [Voice input](docs/voice-input.en.md): how voice input tools such as Quick Write find FEditor's text inputs, what each part does and what to watch for.
- [Troubleshooting log: random color blocks on math formulas](docs/troubleshooting-math-color-blocks.en.md): diagnosing the GPU misreading fully transparent texture tiles, and the workaround.
- [Context menus](docs/context-menus.en.md): the items of each context menu, the special handling in the terminal and the preview, and the settings-file format of custom surround items.
- [Development guide](docs/development.en.md): project layout, design decisions, building, testing, releasing.
- [Changelog](CHANGELOG.en.md).
- [Third-party notices](THIRD-PARTY-NOTICES.md).

## License

[GPL-3.0-or-later](LICENSE), Copyright (C) codemee. Bundled third-party components keep their own licenses; see [Third-party notices](THIRD-PARTY-NOTICES.md).
