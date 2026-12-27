**English** | [繁體中文](CHANGELOG.md)

# Changelog

## [Unreleased]

## [0.40.0] - 2026-12-27

### Security
- **Windows: `feditor terminal send` can no longer type into a terminal running as administrator.** It reports an error, both on this machine and from another machine in the LAN. Until now a normal-privilege program could use it to run commands there. `terminal list` still lists it.

### Improved
- **The preview now goes by the file type you choose**: pick a type such as Markdown or JSON under "Language" in the status bar, and a new document that has not been saved can be previewed as you edit, as can a file with the wrong extension. With "Auto" the extension still decides; for unsaved documents the type is detected from the content (JSON, for example). Choosing a type that has no preview (plain text included) shows no preview.
- **CSV, TSV, Mermaid and DOT are in the "Language" list**: choose one to preview a new document. Mermaid and DOT are syntax highlighted too.

### Fixed
- **`ssh://` links in the preview no longer go to the browser**, which cannot open them: FEditor shows the host, user and port, and runs `ssh` in a new terminal tab after you press "Connect". This works on Windows, macOS and Linux, and FEditor does not have to be the default terminal.

## [0.39.0] - 2026-12-27

### Added
- **FEditor can be the system's default terminal on Linux too**: "System terminal" on the settings panel's Terminal page. When the desktop opens a terminal, or runs a program that needs one, it opens in an FEditor tab. Works directly on KDE; other desktops need `xdg-terminal-exec` to be installed. See [The system's default terminal](docs/default-terminal.en.md#3-linux) for how desktops differ.
- **`feditor -e PROGRAM ARGS…`** opens a terminal tab that runs a program directly, `feditor --open-terminal` opens a shell, and `--cwd` chooses the folder (on all three platforms). They use the FEditor window that is already open, or start FEditor.
- **macOS: `ssh://` links can connect in FEditor.** When FEditor is the system's default terminal it also takes over `ssh://` links: it shows the host, user and port, and runs `ssh` in a new terminal tab after you press "Connect". If FEditor is already your default terminal, this is added when you upgrade (another app you chose for `ssh://` is left alone).
- **macOS: "Open in FEditor terminal" in the Finder context menu of folders**, in the "Services" submenu. It comes with "Add to the context menu" on the settings panel's Interface page and is added when you upgrade.

### Fixed
- The `feditor` command now finds the running FEditor in environments without a `USER` variable, such as containers.

## [0.38.0] - 2026-12-26

### Added
- **The settings panel has an "Examples" page** that applies the examples shipped with FEditor (macros, preview plugins, syntax, color scheme, Go project commands) with one button. It first lists which ones will be applied and which are skipped because you already have them; existing files are never overwritten.
- **Project command rules can be installed with `feditor install project FILE`** and removed with `feditor uninstall project NAME`; both take effect immediately, no restart. The confirmation dialog lists the commands the rules run. Installed rules can also be removed on the "File types" page of the settings panel.

### Improved
- **The install and remove confirmation dialogs show the whole file**, with scrolling when it is long and syntax coloring as in the editor, instead of only the first lines.
- Dialogs with a very long message scroll, so the buttons always stay inside the window.
- In tree previews such as JSON, "…and N more" can be clicked to show more.
- **The Linux builds run on older systems**: they are now built on Ubuntu 22.04 and need only glibc 2.35 or later (for example Ubuntu 22.04, 24.04 or Debian 12). The x64 build used to need glibc 2.43 and did not start on Ubuntu 24.04.

### Fixed
- **Linux: "FEditor is not responding" no longer appears while a file dialog is open**, whether you are opening files, saving as, choosing a folder or running a macro from a file. While you choose, the FEditor window is dimmed and says it is waiting for you; it returns to normal when you are done.
- **Waiting for your answer to a macro's `editor.alert` or `editor.confirm` no longer counts as not responding**, nor towards the 5-second time limit (which used to abort the macro). The dialogs now use FEditor's own style and have a "Stop macro" button; Linux no longer needs zenity for them.
- **Linux: saving a preview image as SVG or PNG** no longer counts as not responding while the file dialog is open.
- **Linux, macOS: Chinese text in Mermaid and DOT diagrams no longer turns into boxes.** Diagrams could only fall back to Windows' Microsoft JhengHei for Chinese; they now look for a Traditional Chinese font on the system (such as Noto Sans CJK TC or PingFang). Windows uses the same lookup instead of a fixed font file path, and still prefers Microsoft JhengHei.
- **The SVG preview now shows text.** Text (`<text>`) in SVGs was missing on every platform, English included. SVGs returned by preview plugins and SVG images in Markdown are fixed as well. If the requested font is not installed, a similar one is used, and Chinese uses the system's Traditional Chinese font.
- **Markdown preview: images below the first screen no longer disappear.** Images without a width or height are now shown at their own size and only shrink when too wide or tall; small images are no longer enlarged to fill the pane.

## [0.37.0] - 2026-12-26

### Added
- **Diagram files can be previewed directly**: open the preview on a Mermaid (`.mmd`) or DOT (`.dot`, `.gv`) file and it is drawn as a diagram, updated as you edit, with no Markdown around it. See [Mermaid and DOT preview](docs/mermaid-preview.en.md#diagram-files).
- A new example preview plugin, `examples/previews/jsonl-table.js`, shows JSON Lines (`.jsonl`, `.ndjson`) as a table. See [Preview plugins](docs/preview-plugins.en.md) for how to install it; the `feditor-extend` skill includes it too.

### Improved
- **Syntax coloring for the built-in languages now uses the same `.conf` format as custom languages**, with [one file per language](https://github.com/codemee/egui-kit/tree/main/crates/syntax/languages) that you can copy and turn into your own version. The coloring itself is unchanged.
- Custom language files gain `mode = css`, `char_literals` (Rust single quotes) and `embeds` (CSS and JavaScript inside HTML), and `extensions` can match the start of a file name (`.env.*`). See [Customization](docs/customization.en.md#custom-syntax).

## [0.36.0] - 2026-12-26

### Improved
- **On Linux the window now has rounded corners and a shadow**, like other GNOME programs; corners are square when maximized, and there is no shadow on X11. Minimize, maximize and close are round buttons with icons from the system theme, placed and ordered as set in GNOME.

## [0.35.0] - 2026-12-25

### Added
- **Project commands can be extended**: the project commands in the "Run in terminal" list now come from TOML rule files. Put your own in the `project-commands` folder of the settings folder to support other kinds of projects, or to replace or turn off the built-in ones. See [Project command rules](docs/project-command-rules.en.md) and the example `examples/project-commands/go.toml`.
- Three new kinds of project commands: the `scripts` in `package.json` (`npm run`; one has to be picked in the list before Run starts it), PEP 723 single-file scripts (`uv run`), and pytest for `test_*.py` and `*_test.py`.
- The `feditor-extend` skill now covers project command rules, with a reference and an example, so an AI coding agent can write them for you.

### Improved
- When there are more than 12 project commands, the rest are under "More…" instead of disappearing.

### Fixed
- With `uv run`, the extra arguments no longer get an additional `--` in front (uv passes it on to the program).

## [0.34.0] - 2026-12-25

### Improved
- In HTML, SVG and Vue files, the contents of `<style>` and `<script>` are highlighted as CSS, JavaScript or JSON.
- CSS highlighting now marks property names, selectors, at-rules and color codes.

## [0.33.0] - 2026-12-24

### Added
- **FEditor can be the system's default terminal (Windows, macOS)**: "System terminal" on the settings panel's Terminal page. On Windows, console programs started from File Explorer, Run and so on open in an FEditor tab (Windows Terminal must be installed); on macOS, double-clicking a `.command`, `.tool` or Unix executable in Finder runs it in FEditor, after asking (pick "Always run, don't ask again", or untick "Ask before running" in the settings, to skip the question).

### Fixed
- Windows: opening the LAN messaging settings no longer flashes a console window while running `tailscale`.
- Windows: closing an administrator terminal while it is printing a lot of output no longer leaves a stuck background thread behind.

## [0.32.0] - 2026-12-23

### Improved
- Added a license: GPL-3.0-or-later.
- The Linux `tar.gz` and macOS `.dmg` now include the license and third-party notices.
- Tables in the Markdown preview honor column alignment (left, center, right).
- Quotes and tables in the Markdown preview now span the pane width; copy and save buttons are no longer clipped on a diagram at the very top.
- The Markdown, math and diagram preview code moved to the shared [egui-kit](https://github.com/codemee/egui-kit); behavior and looks are unchanged.

## [0.31.0] - 2026-12-23

### Improved
- Upgraded to egui 0.38. egui now aligns Latin and Chinese baselines itself, so FEditor's own compensation was removed.
- The syntax highlighting and color scheme code moved to [egui-kit](https://github.com/codemee/egui-kit), shared with other tools; file formats and behavior are unchanged.

### Fixed
- Fonts with embedded monochrome bitmaps, such as MingLiU and MS Gothic, can now be chosen from the font list.
- macOS: symbols such as ⏵, ◐ and ◑ no longer sit lower than the surrounding text.
- macOS: the ✢ and ✽ in Claude Code's spinner no longer show as missing-glyph boxes in the terminal (Menlo now fills them in).

## [0.30.1] - 2026-12-20

### Fixed
- **macOS: Chinese typed in the terminal showed as garbage**: when FEditor is launched from Finder / the Dock there is no `LANG`, so zsh in the built-in terminal fell back to the C locale and showed Chinese as `<0080><0099>`. When the effective locale is not UTF-8, the shell is now started with a UTF-8 one (`en_US.UTF-8` on macOS, `C.UTF-8` on Linux); a locale that is already UTF-8 is left alone.

## [0.30.0] - 2026-12-20

### Added
- **Update all skills at once**: the "Skill" page of the settings panel now has an "Update all" button at the top that updates every installed skill that is out of date, so you no longer press them one by one.
- **Startup check for newer skills**: when an installed agent skill is older than the one bundled with this FEditor, a dialog at startup lists what is out of date and offers "Update all", "Open settings" (straight to the Skill page) or "Later". "Later" asks again on the next start. After updating, restart the agent (or start a new conversation) so it loads the new skill.

### Improved
- The single-instance `--wait` server now closes the connection explicitly before it ends, so the waiting command always sees it end; the related tests also have a time limit, so a hang fails within 15 seconds instead of running into the CI timeout.

## [0.29.1] - 2026-12-20

### Fixed
- **`feditor --wait` reported exit code 0 when the whole window was closed with "Don't save"**: no exit code was sent when the window went away, so the caller (for example `git commit`) read the dropped connection as 0 and committed anyway. The window now reports from its last known state on the way out, so the exit code is 1 and `git commit` aborts.

## [0.29.0] - 2026-12-20

### Added
- **`feditor --wait` reports an exit code**: `1` when a file is closed with unsaved changes (you chose "Don't save"), `0` otherwise. As the editor for `git commit`, abandoning the edit now aborts the commit. It is detected correctly whether you close the tab, the pane or the window, or press "Save" in the close dialog.

### Fixed
- **`feditor --wait` hung until the whole window was closed when no FEditor was running**: the process used to be the window itself, so closing the file's tab did not end it and `git commit` waited until you closed all of FEditor. It now starts a separate FEditor as the window and ends when that file's tab is closed, leaving the window open. The separately started window does not inherit git's standard handles, so `git commit | …` or running it inside an IDE is no longer held up by the window.
- See [Command line and single-instance communication](docs/cli-ipc.en.md#--wait-and-the-exit-code).

## [0.28.0] - 2026-12-19

### Added
- **Voice input now works directly in the editor and the terminal**: both now tell accessibility tools (UI Automation) that they are text inputs, so voice input tools such as Claude's Quick Write can type the recognized text at the caret, with no manual `Ctrl+V`. Text sent to the terminal has control characters such as newlines removed, so it never runs a command by itself.

## [0.27.1] - 2026-12-18

### Fixed
- **Blurry FEditor icon in the Linux application menu**: the icon is 256 pixels but was placed in the `512x512` icon folder, so the desktop took it for a 512-pixel icon, read it at half size and scaled it up. It now goes in `~/.local/share/icons/hicolor/256x256/apps/`, and the `512x512` copy left by older versions is removed on the next start.

## [0.27.0] - 2026-12-18

### Added
- **Context menus**: the editor, tabs, the terminal, the search result tables and the Markdown preview now have context menus, each with only the items that make sense there.
  - **Editor**: clipboard, Surround with (built-in plus custom; a custom prefix and suffix can be saved to the menu, edited and removed, stored as `wrap_custom` in the settings file), Remove surrounding (detected or with a given prefix and suffix), search only in the selection, Convert (case, sort, dedupe, reverse lines), line operations, Code, Macros, open the link under the caret.
  - **Tabs**: rename, close others / left / right / all (asking for each unsaved one), copy path or name, reveal in the file manager, open the folder in a terminal.
  - **Terminal**: copy, paste, select all, find, clear scrollback, open a selected file path, open the selected text in a new tab. While a program asks for mouse reporting the right button still belongs to it; hold Shift to get FEditor's menu.
  - **Search results**: copy paths and line text, reveal in the file manager, exclude this file from the results.
  - **Markdown preview**: copy the Markdown source of this block.
  - See [Context menus](docs/context-menus.en.md).
- **The preview understands ` ```math ` code blocks**: like GitHub, they are display formulas. The content is not run through Markdown, so the `\\` that separates matrix rows is kept (GitHub's `$$` turns `\\` into `\`).
- **Access keys on the buttons of confirmation dialogs**: the buttons of the unsaved changes, rename, reload, close terminal, delete, remove and install dialogs show an underlined access-key letter (written as "儲存(S)" in the Chinese interface). Without a text box the letter alone or Alt+letter presses the button; with a text box only Alt+letter does, and letters are typed into the box as usual. Letters never repeat within one dialog. The operating system's own message boxes are not covered.

## [0.26.0] - 2026-12-17

### Added
- **Open a terminal as administrator (Windows, for emergencies)**: hold Ctrl and click the toolbar's "New terminal", or hold Ctrl and pick a shell in the dropdown; Windows shows UAC, and after you press "Yes" a terminal running as administrator opens. Its tab has a shield in front, the whole label in orange and "(Admin)" after the name, with a thick orange frame around the terminal. An administrator terminal is for the moments you briefly need full privileges: **it is not saved in the session, does not appear after restarting, and does not come back as a normal-privilege terminal**. Known limits: `feditor file` inside an administrator terminal is opened by the normal-privilege FEditor, so files only an administrator can read or write fail to open (use `--instance admin` for a separate administrator FEditor); it may fail to connect when UAC asks for another administrator's name and password. For the design and what was and was not done about security see [The administrator terminal](docs/elevated-terminal.en.md).

## [0.25.5] - 2026-12-16

### Added
- **The preview also marks the current search hit**: while the search panel is open, the hit currently selected in the editor is highlighted at the matching place in the preview (body text, headings, bold, links, inline code, code blocks and table cells; a math formula gets a highlight behind the whole formula). A hit inside a link URL highlights the whole link. Text the preview does not show (URLs, reference-link definitions) is not counted; hits spanning two styles or inside HTML tags are not found.

### Changed
- **Search panel layout**: the "Search" title row is gone and the input row is at the very top; the handle for moving the panel is now the dotted grip at the left end of the input row. Counts and progress follow the "Hits" title (or "Files" when there is a file list) instead of taking a row. When the panel is wide enough (about 880 points or more) the hits sit to the right of the input field and options with the file list under them, in two fixed columns; table scrollbars hug the right border of the frame, and the preview scrollbar hugs the right edge of its pane.

### Fixed
- **Ctrl+click on links in a terminal**: on Windows, when the default browser is a Microsoft Store app (for example Dia), the old way of opening failed silently; it now uses the system open-link facility. For programs that turn on mouse reporting (Claude Code, Codex), Ctrl+click on a link is handled by FEditor instead of being swallowed by the program.
- **The preview did not follow when jumping to a search hit**: with slow frames (for example a debug build) the editor's smooth scroll finished too early and the preview stopped half way; it is now aligned once more after the scrolling stops.
- The file list and the hits table ran past their rounded frames without a scrollbar when the panel was very short.

## [0.25.4] - 2026-12-16

### Added
- **FEditor's built-in terminals find the `feditor` command out of the box**: when a terminal opens, the folder holding the `feditor` command is put at the very front of that terminal's `PATH`, so `feditor terminal ...` works there without ticking "Add the feditor command". If the same folder is already in `PATH` (for example because it is ticked), the existing entry is moved to the front and never duplicated; only that terminal is affected and your system or user `PATH` is untouched. On macOS and Linux the same background-start script is placed in FEditor's settings folder, leaving `~/.local/bin` alone.

### Changed
- **The PowerShell `codex` function now adds `--no-daemon`**: by default Codex lets all windows share one background daemon, and the commands inside inherit the environment the daemon had when it started, so `FEDITOR_TERMINAL` and `PATH` can belong to another terminal. With the embedded server the commands inherit this terminal's own environment. The previous `-c shell_environment_policy.set…` was found to switch Codex to the embedded server as well (any `-c` that affects configuration rules the daemon out), so the old way never kept the shared daemon; `--no-daemon` states the intent and does not rely on that internal detail. Nothing is added when you already pass `--no-daemon` or use `--remote`. The cost is that a Codex started from a FEditor terminal does not share the daemon, so windows cannot see each other's sessions. A Codex that is already running must be restarted. Investigation and verification: [Codex and environment variables](docs/codex-daemon-env.en.md).

## [0.25.3] - 2026-12-15

### Added
- **`--from` now works with `--host` across machines**: the sender's terminal id follows the source label (`[from MachineA@192.168.0.5 #3 to Review #5] `), so the receiver knows which terminal to reply to (`-t id:3`).

### Changed
- **LAN messages get a source prefix only when sent with `--from`**: text sent without `--from` goes in as is, like between local terminals, so sending commands straight to a shell no longer needs the source label switched off. Whether to prefix is decided by the sender's `--from` alone, so the "Prefix remote text with its source" option on the "LAN" page is removed (an old `lan_prefix` in the settings file is ignored). Use `--from` when messaging an AI assistant. Upgrade both machines together (an older receiver refuses `--from`).

### Fixed
- **macOS status bar ends clipped by the rounded window corners**: the status bar is inset a little on both sides (full screen has no rounded corners, so no inset there).
- **macOS full screen: the hover overlay at the top edge covered the toolbar buttons**: the empty NSToolbar that full screen adds is removed.

## [0.25.2] - 2026-12-15

### Fixed
- **Buttons on floating UI acted on the wrong pane**: the macro panel's Run, the settings panel, the status bar menus and dropdowns (encoding, line ending, language, runtime, reload), context menus and other things floating over the panes moved focus to the pane under the mouse, so the action ran there; clicks on these floating layers no longer change pane focus, so the action runs in the pane that had input focus before. A terminal scrollbar covered by a floating layer is no longer dragged by mistake.

## [0.25.1] - 2026-12-10

### Added
- **In-document links work in the preview**: `[text](#heading)` in the Markdown preview scrolls to the heading (GitHub-style anchors: lowercase, spaces to `-`, punctuation dropped; duplicates are `name`, `name-1`…; headings inside quotes and lists are found too).
- **Links inside table cells are clickable**: URLs, local files and in-document links behave like those in paragraphs.

### Changed
- **Markdown table headers have their own background** and no separator line below; zebra stripes start at the second data row so the header can't be mistaken for a regular row; rows get side padding so the shading doesn't touch the text.

### Fixed
- **Bullets and numbers sat too high in preview lists**: the marker now uses the same line height as the text.
- **Uneven link underlines in the preview**: links mixing Chinese and Latin text (paragraphs, tables of contents, table cells) had underlines at different heights because the fonts have different baselines; underlines are now drawn at one height per line.
- **Windows window-resize jitter**: default to DX12/DirectComposition, replacing the OpenGL preference and removing the one-pixel maximization exception. Uses stock wgpu without a backport; backend and presentation environment overrides remain available. Validated maximize/restore, math and diagrams, auto-hide taskbar, Snap, multiple monitors and different DPI; see the [comparison record](docs/dx12-resize-experiment.md) (Chinese).

## [0.25.0] - 2026-12-09

### Added
- **AI agent resume**: when FEditor closes, an AI agent (Claude Code, Codex…) still running in a terminal is remembered; the next time FEditor starts, its "resume the last conversation" command runs automatically in the restored terminal (same folder, same shell). Built in: `claude --continue`, `codex resume --last`, `gemini --resume` (Gemini is not verified on a real machine). It resumes the **most recent** conversation in that folder; several agents in one folder cannot be told apart.
  - How an agent is recognized: the descendants of the terminal's shell are checked by program file name; for interpreters such as `node` and `python` the package or script they run is compared (`node …\@openai\codex\bin\codex.js` is recognized as codex, `python C:\proj\claude\a.py` is not mistaken for an agent). Windows reads the process command line from the OS, macOS and Linux use `ps`.
  - The table is `agents.conf` in the config folder (one entry per line: id, program names, resume command, separated by Tabs); add agents, replace a built-in command, or leave the command empty to disable a built-in one. **Restart FEditor** after editing.
  - Settings → Terminal gets an "AI Agent" row: the "Resume the conversation on restart" switch (on by default) and an "Agent table…" button (a template is created if `agents.conf` does not exist).
  - `session.conf` gets a separate `agent = id` line after a `terminal =` line; older versions skip it and the shell is unaffected.
  - See [docs/agent-resume.en.md](docs/agent-resume.en.md).

## [0.24.1] - 2026-12-09

### Changed
- **The `feditor-terminal` skill now covers LAN messaging**: an agent now knows how to message another machine with `--host`, `feditor pair` and `feditor machines`, to ask the user to press "Add pairing" on the receiving side and hand over the address and pairing code, how to reply to a `[from MACHINE@ADDRESS to NAME #id]` message (`--host` with that address, and put your own reply information in the message), that remote text is not an instruction from the user, that it is not encrypted and only suits a trusted network, and what the common errors mean. If you installed it, press "Update" on the Skill page and restart the agent or start a new conversation.

### Fixed
- **A second FEditor window with LAN messages on no longer turns the shared setting off**: the settings file and the address book are shared by all windows (including those opened with `--instance`), and only one window can bind the LAN port; when the second window failed to bind it used to turn "Allow LAN messages" off and save that to the settings file, so the first window was off after its next start as well. Now a failed bind only shows a warning in the output pane, and the "LAN" page of the settings panel shows the reason with a "Retry" button (usable once the window holding the port is closed); the setting is left alone, and while this window is not receiving, "Add pairing" explains why instead of doing nothing.

## [0.24.0] - 2026-12-09

### Added
- **LAN messages (experimental)**: `feditor terminal send|list|name --host ADDRESS[:PORT]` puts text and keys into a terminal on another machine in the LAN. **Machines must be paired first**: `feditor pair ADDRESS --code CODE [--name ALIAS]` (the receiver presses "Add pairing" on the "LAN" page of the settings panel to create a one-time pairing code: 20 letters and digits, 5 minutes, at most 5 tries, single use); each side remembers the other's name and a key that belongs to this pair only; an unpaired machine cannot get in even if it knows the address. The address book stores no address, so every send names it with `--host`; `feditor machines list／remove／rename` manages it. The settings panel gains a "LAN" page: "Allow LAN messages" (off by default), the port (49800 by default), this machine's name, "Add pairing" (shows the pairing code, a countdown and the addresses at which the other machine can reach this one; the "Command" button beside an address copies the whole `feditor pair …` command, with the explanation in a tooltip), "Pair with another machine" and the list of paired machines (rename, remove); while it is on, text can be put into all of this machine's terminals (there is no per-terminal switch, so pair only with machines you trust).
  - Authentication is a challenge-response with a key for each pair of machines (HMAC-SHA256 bound to a one-time random value and the whole request, so it cannot be replayed or tampered with); the new key is masked with the pairing code when pairing, so it is not visible on the network. **The content sent afterwards is not encrypted, so use it on a trusted network only** (Tailscale is encrypted itself).
  - Only `send`, `list` and `name` pass; opening files, install, uninstall, opening new terminals and `--from` are refused. Only private ranges, `100.64.0.0/10` (VPNs such as Tailscale) and local connections are accepted, with at most 8 concurrent connections.
  - Received text is prefixed by default with `[from MACHINE@SOURCE-ADDRESS to TERMINAL #id] ` (the machine name is the one settled at pairing and the address is the connection's source, both filled in by the receiver; written `MACHINE@ADDRESS:PORT` when the sender's receiving port is not the default 49800); the receiver can untick "Prefix remote text with its source" on the "LAN" page to have the text delivered as is.
  - See [docs/lan-messaging.en.md](docs/lan-messaging.en.md) for the design and [docs/cli-ipc.en.md](docs/cli-ipc.en.md) for the protocol. This is a prototype; encryption comes in phase 2.
- New dependencies: `hmac`, `getrandom` (`sha2` was already present).

### Changed
- **Text inputs in the settings panel now have a background, a border and rounded corners** (the border turns to the selection color on focus): they used to be bare text, and when empty only the hint showed, so they did not look like places to type. Applied to the "LAN" page and to "Custom command" on the "Terminal" page.

## [0.23.0] - 2026-12-09

### Added
- **Linux without a title bar**: like Windows, the system title bar is dropped and the toolbar doubles as one (app icon on the left, minimize / maximize / close on the right, drag empty space to move, double-click to maximize); the edges and corners can be dragged to resize, and a 1-pixel border is drawn.
- **Linux desktop integration**: the "Interface" page of the settings panel gains "Desktop integration → Add to the application menu". Ticking it creates `feditor.desktop` in `~/.local/share/applications`, installs the icon and sets the executable's icon in the file manager with `gio`; unticking removes it. The `Exec` path follows the current executable and is updated on the next start if the program moves, so FEditor can live anywhere. The window sets its `app_id` to `feditor` so Wayland taskbars can match the icon.
- This `.desktop` is shared with "Default apps" and now has the same content for both (it handles every MIME type); it is only deleted once neither needs it.

### Fixed
- **"Follow system" always gave the dark theme on Linux**: winit cannot read the system color scheme on Linux, so egui fell back to dark. FEditor now asks the desktop itself (the XDG portal, then `gsettings`, then the GTK theme name) and follows changes every few seconds, so it switches along when the system goes light or dark.

## [0.22.0] - 2026-12-08

### Added
- **`feditor uninstall KIND NAME`: remove a file installed into the config folder**: works for `macro|preview|syntax|theme`. The window shows a confirmation dialog (default button "Cancel") and only that one file is deleted after you press "Remove"; NAME is the file name without extension, and for syntax files the file type name (for example `Pascal`) works too. Removal takes effect immediately, no restart of FEditor needed.
- **Remove buttons in the settings panel**: when a custom language is selected in the "File type" dropdown a trash icon appears on its right (the tooltip shows the file name); entries in the preview plugin and color scheme lists have remove buttons too, all asking for confirmation first. The "File type" page also has a "Syntax folder" button.
- The `feditor-extend` skill has a new section on removing with `feditor uninstall`.

### Changed
- **Syntax files, preview plugins and color schemes take effect immediately after installing**: files that are already open pick up a new syntax; plugins and schemes used to be reloaded only when the settings panel was opened.
- The protocol gained an `uninstall` request; see [Command line and single-instance communication](docs/cli-ipc.en.md).
## [0.21.0] - 2026-12-08

### Added
- **`feditor install`: install macros, preview plugins, syntax files and color schemes**: `feditor install macro|preview|syntax|theme FILE [--name NAME]` puts a file at a fixed place in the config folder. The FEditor window shows a **confirmation dialog** (kind, destination, header and content; it says "overwrite" when a file with the same name exists) and nothing is written until you press "Install"; the default button is "Cancel", and the command waits for your answer (up to 2 minutes, then the request is void). The name may only contain letters, digits, spaces, `-`, `_` and `.`, with no path; the content is checked with FEditor's own parsers and a broken file is not installed; the size limit is 256 KB. See the [README](README.en.md) and [Command line and single-instance communication](docs/cli-ipc.en.md).
- **A new agent skill, `feditor-extend`**: teaches AI coding agents to customize FEditor (write macros, preview plugins, syntax files and color schemes and install them with `feditor install`), with reference docs and examples. The "Skill" page of the settings panel now has one group per bundled skill (`feditor-terminal`, `feditor-extend`); the content is built into the program so it installs offline, and removing deletes only the files FEditor wrote.

### Changed
- **The `feditor skill` command**: `feditor skill list` is new; `feditor skill show` became `feditor skill show NAME [FILE]` (`terminal` and `extend` work as short names; a file such as `references/macros.md`), and **without a name it only lists the skills** instead of printing the terminal skill. Press "Update" on the Skill page to refresh an installed `feditor-terminal` skill.

### Fixed
- Protocol: a request with a line longer than 32 KB that got truncated is now dropped entirely instead of being treated as valid with its content cut short.

## [0.20.0] - 2026-12-08

### Added
- **Zoom the terminal font with the keyboard**: Cmd/Ctrl +/−/0 now work while a terminal has focus (the terminal used to swallow them before they reached the zoom handler).

### Changed
- **The default font size is now 16** for the editor, the preview and the terminal (the editor and preview were 14, the terminal 13); Ctrl+0 resets to 16. Sizes you already set are unaffected. Diagrams in the preview still scale as font size ÷ 14, so they start about 1.14× larger, in step with the text.

## [0.19.0] - 2026-12-08

### Added
- **Copy and Save buttons for diagrams and formulas**: move the mouse over a Mermaid / DOT diagram or a LaTeX formula in the preview and two buttons appear at its top-right corner: **Copy** (source, text, image, SVG) and **Save** (an SVG or PNG file, through a save dialog), so you no longer have to guess that right-click works (right-click still opens the same lists). The buttons sit in an opaque rounded frame just outside the top-right corner, or right above it when the diagram is as wide as the pane. See [Mermaid and DOT preview](docs/mermaid-preview.en.md) and [Math preview](docs/math-preview.en.md).
- **Formulas can be copied as an image or SVG**: before, only the LaTeX source could be copied. The export is black (white background for the image, transparent for the SVG) and does not follow the light or dark preview, which is the most portable when pasting into a document.
## [0.18.0] - 2026-12-07

### Added
- **SVG and Mermaid diagrams in the preview can be zoomed too**: after clicking the preview pane, Ctrl +/−, Ctrl+wheel and Ctrl+0 scale the SVG preview and the Mermaid diagrams in Markdown with the preview font size (factor = font size ÷ 14, about 0.57–3.4×). A zoomed-in SVG scrolls inside the pane; a Mermaid diagram grows up to the pane width (DOT graphs already behaved that way). See [Mermaid and DOT preview](docs/mermaid-preview.en.md).
## [0.17.0] - 2026-12-06

### Added
- **The Markdown preview draws LaTeX math**: `$…$` (inline, baseline aligned with the text beside it) and `$$…$$` (display, centered) become typeset formulas; they also work in headings, quotes and tables, the color and size follow the preview (readable in the dark and light themes), and a display formula that is too wide scrolls sideways. Right-click a formula to copy its LaTeX source; a mistake shows the source and the reason. Pure Rust (RaTeX), no network. See [Math preview](docs/math-preview.en.md).
- **The Markdown preview draws DOT (Graphviz) graphs**: ` ```dot ` blocks (also ` ```graphviz ` and ` ```gv `) are drawn without installing Graphviz; the graph scales with the preview font size, changes colors with the dark theme, and the right-click menu copies the DOT source, text, image or SVG. Layout is done by the pure-Rust layout-rs, which supports less syntax than Graphviz (for example `subgraph cluster` is not drawn). See [Mermaid and DOT preview](docs/mermaid-preview.en.md).
- **Markdown tables have short vertical lines between columns**: drawn per row and not connected between rows, with a little more room above and below the cell content.

### Changed
- **The editor's default font size is now 14** (was 13) and Ctrl+0 resets to 14; sizes you already set are unaffected. The terminal's default stays 13.

### Fixed
- **The whole window shook while dragging its edge to resize** (since 0.15.0): on Windows drawing now prefers OpenGL and falls back to DX12 only if OpenGL is unusable, with no vsync wait and at most one queued frame. To pick a backend, set the WGPU_BACKEND environment variable (dx12, ulkan, gl) before starting. How it was diagnosed: [Troubleshooting log: the window shakes while dragging its edge](docs/troubleshooting-resize-jitter.en.md).
- Random color blocks on formulas on some graphics cards: fully transparent texture tiles were read as garbage colors; fully transparent pixels now get an invisible 1/255 opacity on every other pixel to avoid it. How it was diagnosed: [Troubleshooting log: random color blocks on math formulas](docs/troubleshooting-math-color-blocks.en.md).
- Fence language aliases:  `powershell ,  `ps1  and similar now get syntax coloring in code blocks.
- The editor scrolled back and forth and shook while the preview was scrolled: when the synchronized scrolling asked for a position beyond the editor's bottom, the scroll area drew empty space past the content for one frame and snapped back the next; the position is now clamped to the real bottom first. This was also the cause of the earlier back-and-forth scrolling of the editor after pressing End.
- Resizing the window: the editor and the preview were each clamped by their new viewport and moved, and the synchronized scrolling took that for the user scrolling and pushed them against each other; frames where a viewport size changes no longer push.

## [0.16.0] - 2026-12-06

### Added
- **Markdown preview look and keyboard browsing**:
  - **Front matter**: the fields between `---` lines at the top are drawn as a tinted block with colored bold field names and body-size values (before, it was taken for a rule plus a heading).
  - **Syntax highlighting in code blocks**: a fence with a language (` ```rust `, ` ```py `, ` ```js `…, case-insensitive, extension aliases too) is colored with the editor's color scheme, following the dark / light theme; blocks without a language or with an unknown one stay monochrome.
  - **Spacing and backgrounds**: more room around headings; quotes are spaced, indented, tinted and have a left bar; room after tables; more line spacing in text and tables. Inline code has a rounded background only a little taller than the text; table stripes and quotes use a soft accent tint so they no longer look like the code gray.
  - **Keyboard browsing**: after clicking the preview pane, Home / End (also with Ctrl), PageUp / PageDown, Up / Down and Space (Shift for up) scroll the preview.
- **Mermaid diagrams follow the dark / light theme**: the background matches the preview pane and switching theme redraws automatically; dark pie charts use a brighter palette; the neo look is removed (its gradient borders vanish on the right in dark mode). See [Mermaid preview](docs/mermaid-preview.en.md).
- **Mermaid is drawn in the background**: conversion and sampling no longer stall the UI; "Drawing…" is shown until ready, and the old image stays while resizing or switching theme.

### Changed
- The margins between the pane cards and the window's left / right edges and the status bar below are smaller and equal (4 px).

### Fixed
- Pressing Home / End in the preview pane also moved the editor and made the screen flicker: navigation keys are now taken at the start of the frame, and End scrolls to the real bottom.
## [0.15.0] - 2026-12-06

### Added
- **The Markdown preview draws Mermaid diagrams**: ` ```mermaid ` blocks become flowcharts, sequence diagrams, pie charts, state diagrams, etc., in your editor font and without network; they are redrawn at the real pixel size when the pane is resized, so they stay sharp. Right-click a diagram to copy the Mermaid source, the text inside it, the image, or the SVG; if it cannot be drawn, the source and the reason are shown. See [Mermaid preview](docs/mermaid-preview.en.md).

### Fixed
- **The preview could not be scrolled up (it was pulled back)**: with synced scrolling, the editor stops slightly off the requested line, and for very tall blocks (such as diagrams) that error became large in pixels and dragged the preview back. While the pointer is over the preview, the preview now wins.
## [0.14.3] - 2026-12-06

### Fixed
- **Commands run inside Codex read another terminal's `FEDITOR_TERMINAL` (fixed for PowerShell terminals)**:
  - **Symptom**: with two or more terminals each running Codex, the `!` commands and shell tool of one read the id of another terminal in `FEDITOR_TERMINAL`, so `terminal send --from` named the wrong sender.
  - **Cause**: by default Codex lets all windows share one background process (the daemon); commands run inside it and inherit the environment from **the moment the daemon was started**. The daemon has no idle shutdown, so the value from the terminal that started it stays for good (Codex's own docs say "per-client environment isolation is not provided").
  - **What FEditor does**: when PowerShell (7 and 5.1) starts in a FEditor terminal, a `codex` function is defined. You type `codex` as usual and it adds `-c shell_environment_policy.set.FEDITOR_TERMINAL='ID'` (and the same for `FEDITOR_INSTANCE`). Every thread hands this setting to the daemon itself and only that thread is affected: no daemon restart, other windows untouched, the benefits of the shared daemon kept.
  - **Details**: the value is written as a TOML string (`=5` is read as an integer and Codex fails to load its configuration), with single quotes (Windows PowerShell 5.1 strips double quotes passed to external programs), and only letters, digits, `-` and `_` are accepted; outside a FEditor terminal it runs unchanged; a function or alias of your own called `codex` is left alone; environment variables and `PATH` are untouched.
  - **Verification**: two throw-away threads on the running daemon, the one with the setting read the value and the one without read nothing; an automated test starts real pwsh 7 and 5.1 and checks the arguments passed on; you can check yourself by typing `codex` in a terminal and then `!echo $env:FEDITOR_TERMINAL`.
  - **Limits**: a Codex that is already running must be restarted for it to take effect; cmd, bash, zsh and WSL have no such protection, so keep replying with `to #ID` and `--as` (always reliable).
  - The investigation, the Codex source references and a comparison of alternatives: [Codex and environment variables](docs/codex-daemon-env.en.md); the README "Terminal" section and the Skill were updated too.

### Added
- **The `--from` prefix now names the receiver: `[from SENDER #3 to RECEIVER #5] `**, so an agent that receives a message learns which terminal it really is in (Codex runs commands through a background daemon, so `FEDITOR_TERMINAL` can be stale). New `--as ID` names the sender explicitly (implies `--from`, ignores the environment variable); use the `to` id when replying. Skill and docs updated.
- **`feditor skill show` and a Skill version field**: `show` prints the skill bundled with this version, so an agent with none or an old one can read the current content itself; `SKILL.md` now has `metadata.version` in its header and states the version in the text, so an agent can compare it with `feditor --version` (a test fails if the version is not bumped at release).

## [0.14.2] - 2026-12-06

### Changed
- **editor terminal now talks over a local socket instead of a TCP port**: it used to listen on 127.0.0.1:49731, which could collide with other programs and be reached by other users on the same machine. Unix now uses a Unix domain socket and Windows uses AF_UNIX, with files named after the user and the instance (in XDG_RUNTIME_DIR or the temp folder) and a lock file to elect the primary window. New --instance NAME (environment variable FEDITOR_INSTANCE) runs two independent FEditors side by side; --port N stays as the legacy form, equal to --instance port-N, and a legacy FEDITOR_PORT=49731 maps to the default instance. **Old and new versions cannot talk to each other**: update both sides.

### Fixed
- **`terminal send --paste … -e` to Codex left the message in the composer (Enter was taken as a newline)**: Codex handles a paste as a stream of key events, and an Enter arriving too soon after it falls inside its paste-detection window; longer text takes longer to process. Without `--delay`, the wait between the paste and Enter now scales with the text length (200 ms + 1.5 ms per character, at most 8 s) and then waits for the terminal output to go quiet; `--delay` still fixes the wait. Verified against a real Codex with 1–60 lines.
- **`-e` position in the Skill examples**: `-e` must come after the text (before it, Enter is sent first); examples and notes corrected, and manual `--delay 1500` is no longer recommended.

## [0.14.1] - 2026-12-05

### Added
- **A new "Skill" page in the settings panel installs the terminal-control Agent skill into AI coding agents**. Claude Code (`~/.claude/skills`) and Codex (`~/.codex/skills`) get a row each, showing a status such as "Installed", "Not installed" or "Not detected", with Install, Update and Remove (the `CLAUDE_CONFIG_DIR` and `CODEX_HOME` environment variables are honoured); "Install to folder…" installs it into any folder, for example `.claude/skills` in a project. Once installed, tell the agent "run codex in terminal 1" and it knows how to use `feditor terminal`. Restart the agent (or start a new conversation) so it loads the skill. Only `feditor-terminal/SKILL.md` is touched; a file with the same name that is not FEditor's is neither overwritten nor deleted.
- **`terminal send` and `terminal new` gain `--delay MS`**: how long to wait between the `--paste` text and the following key (for example Enter); default 200, `0` means no wait. Programs such as Codex take an Enter that arrives right after a paste as a newline and do not submit, so raise it for long text (for example `--delay 1500`).
- **Documentation**: the [README](README.en.md) covers `--delay` and the Skill page; [Command line and single-instance communication](docs/cli-ipc.en.md) lists the `delay` line.
## [0.14.0] - 2026-12-05

### Added
- **Command line `feditor terminal`: work with the terminals of the running FEditor**. Four subcommands, each with its own `--help` (`feditor terminal send --help`):
  - **`terminal send`**: send text or keys to a terminal (the former `--send`, same options). New `--from` prefixes the content with `[from NAME #ID] ` (always the English word `from`, whatever the interface language), so the receiver can reply by id directly. `-t id:ID` chooses the destination by the terminal's id, which is unique and does not change on rename (`#ID` works too, but `#` starts a comment in PowerShell and bash, so it needs quotes; `id:` does not).
  - **`terminal new [NAME]`**: open a new terminal, on its own or sending content right away (`--text`, `-k`, `-e`, `--paste`, `-f`, `--stdin`, `--from` work as in `send`). `-s SHELL` chooses the shell and `-d DIR` the starting folder (the folder the command is run in by default). It does not raise the window and the input focus stays in the pane it was in. On success it prints the new terminal's name; it does not open and shows the reason when a terminal with that name already exists, the folder does not exist, or no pane has room.
  - **`terminal name ID`**: look up a terminal's current name from its id (up to date after a rename); fails if no terminal has that id.
  - **`terminal list`**: list all terminals, one per line: `#id`, name, current folder (tab-separated).
- **Environment variables in terminals**: every terminal opened by FEditor carries `FEDITOR_TERMINAL` (its own id, which `--from` uses to recognise the sender; for your own name: `feditor terminal name $FEDITOR_TERMINAL`) and `FEDITOR_PORT`. A terminal that was already open does not have them; restart it.
- **Command line `--port PORT`**: the port used to talk to other FEditors (1024–65535), valid in every mode and taking precedence over the `FEDITOR_PORT` environment variable; the default is still 49731. Use it to run two FEditors side by side without interference (for example a test build and the release).
- **Documentation**: new [Command line and single-instance communication](docs/cli-ipc.en.md) (the protocol, the rule for subcommands vs. file names, terminal ids, alternative transports); [What you need to know to build a terminal](docs/terminal-guide.en.md) lists the new commands.

### Changed
- **(Incompatible) `feditor --send` is now `feditor terminal send`**, and the old `--send` flag is removed (typing it points you to the new form); the options are unchanged, so an existing script only needs `--send` replaced with `terminal send`. As the first word, `terminal` is always the subcommand, whatever files the folder contains; to open a file that happens to be named `terminal`, write `feditor ./terminal` or `feditor -- terminal`. Files opened from the file manager or Finder arrive as full paths, and a file named `send` is not affected either.
- **macOS / Linux: the `feditor` command script keeps the `terminal` subcommands in the foreground** (also when a leading `--port` is given), so the output, errors and exit code are visible. An already installed script needs the command-line command turned off and on again in the settings (or reinstalling) to update.

## [0.13.35] - 2026-12-04

### Added
- **A background terminal tab now shows a breathing light at its right end (where the × is) while its program is still working**: a title that starts with a spinner (`⠂ ⠐` while Claude Code or Codex is busy, or `◐ ◓ ◑ ◒`) counts as busy, and the dot slowly pulses in size and brightness. It goes out when you switch to the tab or the program stops; the notification bell takes priority over the light.

## [0.13.34] - 2026-12-04

### Changed
- **macOS: the application icon now brings its own rounded-square plate**, matching the style of Finder, Maps and the App Store: the artwork sits on an Apple-template squircle with a light gray-blue gradient (824 px of the 1024 px canvas). The system no longer adds a gray backing plate to a transparent-background icon, and the Dock size matches other apps.
- The packaged `FEditor.app` keeps the same Dock icon size whether it is running or not (the icon set at run time has the same margins as the `.icns`).
- Added `ui/assets/make_macos_icon.py` to regenerate the macOS icon; the Windows and Linux icons are unchanged.

### Fixed
- **macOS: symbols such as `◐` in tab titles and the status bar made the whole line taller and sat too high**: they used to fall back to Hiragino Sans, which has a very large line gap. Apple Symbols is now the symbol fallback font, with its size and vertical position tweaked to line up with the surrounding text.

## [0.13.33] - 2026-11-30

### Fixed
- **macOS: the red/yellow/green buttons jumped or ended up too high when a terminal program (such as Codex CLI) updated a tab label**: it now uses the system's own approach, attaching an empty `NSToolbar` (`unifiedCompact` style) to the window, so the system centers the buttons vertically and nothing is moved by hand. The toolbar's top padding is now 1 point, matching the buttons' center line.
- **Documentation**: [macOS: the toolbar doubles as the title bar](docs/macos-titlebar.en.md) now describes the alignment approach and why moving the buttons by hand does not work.

## [0.13.32] - 2026-11-30

### Added
- **macOS: the toolbar doubles as the title bar** (like VSCode): the system red/yellow/green buttons stay, the title bar becomes transparent, and the toolbar sits on top of it with room left for the buttons; empty toolbar space drags the window. The red/yellow/green buttons are vertically centered with the toolbar buttons, and the room at the left is given back in native full screen.
- **Documentation**: new [macOS: the toolbar doubles as the title bar](docs/macos-titlebar.en.md), written as steps that can be applied to other eframe apps.

## [0.13.31] - 2026-11-30

### Changed
- **Windows: the app icon at the far left of the toolbar is now 24×24** (it was 32×32), using the hand-tuned 24-pixel frame; the toolbar stays 42 points high, with 9 points of margin above and below the icon.

## [0.13.30] - 2026-11-29

### Changed
- **Larger toolbar buttons**: the frame of a normal button (the gray hover background) goes from 30×30 to 34×34, and the small drop-down next to a button from 18×30 to 20×34; the same inside the `»` panel.
- **Less space between the bottom of the panes and the status bar**, just enough for a clear separation.

### Fixed
- **Pressing a drop-down arrow inside the `»` panel (terminal type, recent files, command-line arguments, word wrap) closed the whole panel**, so nothing could be chosen: egui can only have one popup open at a time. Inside the panel they are now sub-menus, and still open only when pressed.
- **The terminal type list inside the `»` panel was too wide**: its width now follows the longest item.

## [0.13.29] - 2026-11-29

### Changed
- **Windows: the app icon is now 32×32 with 5 points of margin above and below**, which makes the toolbar 42 points high; the other buttons are vertically centered in it.
- **Windows: the window buttons' hover effect now matches a Windows title bar**: the three buttons are as tall as the toolbar, flush with the top and right edges of the window, with no gaps between them, and the hover background fills the whole cell (no rounded corners); close is red with a white glyph, minimize and maximize (restore) are light gray.

## [0.13.28] - 2026-11-28

### Added
- **Windows: the toolbar doubles as the title bar**: the system title bar is gone; the app icon is on the far left, and minimize, maximize (restore) and close are on the far right. Empty toolbar space drags the window and a double-click maximizes or restores it. The taskbar and Alt+Tab still show "file name - FEditor". macOS and Linux still use the system title bar for now.
- **Windows: the window can be resized from all four edges and corners**, with the usual resize cursor.
- **Windows 11: hovering over the maximize button shows the Snap Layouts flyout**. The key was intercepting `WM_NCCALCSIZE` to keep the system's left, right and bottom frame and take back only the title bar to draw it ourselves; reporting `HTMAXBUTTON` alone is not enough. The approach and the things that were tried and did not work are described in [Custom title bar and Windows 11 Snap Layouts](docs/windows-titlebar.en.md).
- **When the window is narrow, toolbar buttons that do not fit move into a `»` drop-down**: a group moves as a whole, starting from the rightmost group; settings and the window buttons stay pinned to the right. The window can be no narrower than 480 points.
- **The settings panel has a new "About" page** that shows the version.

### Changed
- **The tab bar is always shown**: also with a single pane and a single tab, so a terminal can always be renamed by double-clicking its tab and the layout no longer jumps when the number of panes changes.
- **The window title no longer contains the version number** (it moved to the "About" page in the settings).
- **The macro panel is only as wide as its content**: every row used to stretch to the widest the panel could be, leaving a large gap between the name and the file type drop-down.
- **The app icon at the far left of the toolbar uses the hand-tuned small sizes** (24, 32 and 48 pixels) instead of shrinking the 256-pixel image, so thin lines don't blur.

### Documentation
- New [Custom title bar and Windows 11 Snap Layouts](docs/windows-titlebar.en.md): folding the title bar into the toolbar, resizing from the window edges, and the root cause and fix for the Snap Layouts flyout.
- The whole project is now formatted with rustfmt's default settings (no behavior change); the development guide says to run `cargo fmt --all` before committing.

## [0.13.27] - 2026-11-28

### Added
- **The terminal answers "what terminal are you?"**: when a program asks with XTVERSION (`CSI > q`), it replies `feditor version`. Claude Code asks this at startup and nothing used to answer.
- **The terminal draws bold**: bold used to only turn colors 0-7 into their bright versions, so it made no difference to the default text color; the text is now drawn heavier (the monospace font has no bold glyphs, so the character is drawn a second time one pixel to the right), and it combines with italics.
- **The terminal draws italics and the different underline styles**: italic text used to be ignored and is now drawn in italics; besides the single line, underlines can be double (`4:2`), curly (`4:3`), dotted (`4:4`) or dashed (`4:5`), in the color the program sets with SGR 58. Programs such as Neovim that mark errors with a curly underline now show them.

## [0.13.26] - 2026-11-28

### Fixed
- **A program asking for the terminal's size in pixels now gets an answer**: nothing used to reply to `CSI 14 t`, so programs that need the size of a cell (such as ones that show images) got nothing; it now replies with the current pixel size (cells times the pixels of one cell), and follows window and font size changes.

## [0.13.25] - 2026-11-28

### Fixed
- **Shift+Enter breaks the line in Claude Code inside the terminal**: the terminal now answers a program's kitty keyboard protocol query (`CSI ? u`), so Claude Code enables the protocol and Shift / Ctrl / Alt+Enter are sent as `CSI 13;modifier u`, which the program can tell is a newline. Before, nothing answered, Claude Code assumed it was unsupported, and only Ctrl+Enter or Alt+Enter worked. Shift+Enter at the PowerShell prompt is unaffected and is still PSReadLine's line break.
## [0.13.24] - 2026-11-24

### Fixed
- **macOS/Linux: `feditor --send` ran in the background, so errors and the exit code were lost**: the installed `~/.local/bin/feditor` script only ran `-w`, `-h` and `-v` in the foreground and sent everything else to the background with its output discarded, so a missing terminal printed nothing, the exit code was always 0, and `--stdin` could not read its input. `--send` now runs in the foreground. An already installed script is updated by turning the command line command off and on again in the settings (or reinstalling).
- **Dragging a file onto the window covered the whole window with the hint**: it now covers only the pane under the cursor, saying "Drop to paste the path" over a terminal pane and "Drop to open the file" over any other pane.
- **A dropped file opened in the pane that had focus**: it now opens in the pane where it was dropped.
- **macOS: the cursor position during a drag was wrong**: the system is now asked for the cursor position directly, so the hint and the drop land on the right pane.

## [0.13.23] - 2026-11-24

### Added
- **Command line `feditor --send`: send text or keys to a terminal**: hands them to the running FEditor, which feeds them to the chosen terminal (it neither raises the window nor changes the focus or the tab being shown). `-t NAME` picks the terminal (matched against the first part of its tab label, case-insensitive; a default name can be written as just its number), `-k KEY` sends a key (`Enter`, `Esc`, `Tab`, arrows, `F1`-`F12`, `Ctrl+C`, `Alt+B`, ...), `-e` sends Enter, and plain text is typed as is. Text and keys are sent in the order given. `--paste` sends the text as a bracketed paste so the newlines of multi-line text are not taken as Enter (suits interactive programs such as Claude Code); `--file FILE` and `--stdin` read the text from a file or standard input. When the terminal cannot be found, several match the name, or a key is misspelled, nothing is sent and the reason is shown (with the names of the existing terminals) with exit code 1. `--send` must be the first argument.
- **`--help`, `--version` and error messages are now visible on Windows**: the release build is a windowed program and used to print nothing in a terminal; it now attaches to the terminal that started it before printing, and still writes to the redirect when standard output is redirected.
- **Debug PTY recording**: start FEditor with the environment variable `FEDITOR_PTY_DUMP=file-prefix` and every terminal saves the raw output of its shell (`.bin`) and a timestamped text log (`.log`: how many bytes were read, the window size, what the program asked and what was answered, and the input sent to the shell), so a terminal display problem can be replayed and reproduced. Not enabled at all when the variable is not set.

### Changed
- **A terminal's tab label now always starts with its name**, followed by the program's title or the folder: "Terminal 2 · feditor", "Terminal 2 · ✳ Claude Code"; one you named reads "Server · feditor". Two terminals in the same folder can still be told apart.

### Fixed
- **Windows: after a terminal printed a lot at once, the view stopped half-way until a key was pressed**: for example `claude --continue` restoring a long conversation left the view in the middle of the conversation with no input line until any key was pressed or another window was clicked. On Windows the output is first collected into an internal pipe and the reader is woken when there is new data; but each read handles at most about 64 KB before yielding, leaving the rest in the pipe, and "wake me when there is more" is only registered again after a read finds the pipe empty, so when the program stopped after its burst nobody read the rest until the next input. Every read that returns data now posts a "readable" event, so reading goes on until the pipe is really empty.
## [0.13.22] - 2026-11-23

### Added
- **Drag and drop text**: press on selected text in the editor and drag to move it to where you release; a translucent copy of the dragged text follows the pointer and a line marks the drop position. Hold Ctrl (Cmd on macOS) when releasing to copy, Esc cancels. A move is a single undo step; dropping inside the selection itself does nothing.
- **Windows: drag text in from other programs**: text selected in a browser or another program can be dragged into the editor (inserted where you release, with a position line while dragging) or a terminal (pasted). winit's own drop target only accepts files, so it is replaced by one that also accepts text, handing files back to the original handling; the source program's translucent drag image is shown over the window too.
- **Dropping files on a terminal pastes their paths**: several paths are separated by spaces, and a path with spaces or special characters is quoted by that shell's rules (PowerShell, cmd, bash-like) instead of opening editor tabs. Dropping anywhere else opens files as before.

### Known limitations
- Dragging text in from other programs is Windows-only for now; macOS is not supported yet, and dropping files on a terminal has not been tried on macOS.
## [0.13.21] - 2026-11-23

### Fixed
- **"Spaces to tabs" and "Tabs to spaces" icons looked too alike**: "Spaces to tabs" now swaps the space and tab symbols top to bottom, and the arrow always points down, so the direction is clear at a glance.

### Changed
- **"Save as" icon is now two overlapping floppy disks**, replacing the floppy disk with a "+" badge.
## [0.13.20] - 2026-11-22

### Added
- **Terminal command on Windows**: "Terminal command" on the settings panel's Interface page adds the folder FEditor is in to your user `PATH`, so `feditor file` works in a terminal. Before adding, the user `PATH` and the current `PATH` (system entries included) are checked for the same folder (ignoring case, a trailing slash and `%VARIABLES%`); if it is there, nothing is added twice. Unticking removes only that folder and keeps the registry value's original type.

## [0.13.19] - 2026-11-20

### Fixed
- **Closing a terminal tab that only runs the shell no longer warns that a program is running**: `pwsh` installed by Scoop is a shim that launches the real PowerShell as a child, which was mistaken for a running program; a child with the same name is now treated as the shim and its own children are checked instead.
- **Keyboard focus returns to the terminal after cancelling the "Close terminal" confirmation**: you no longer have to click the terminal before typing again.
- **Alt+letter/digit works in the terminal while an input method is on**: the input method swallows the text and leaves only the key event, so Alt+V (paste image in Claude Code) did nothing; when no text event accompanies it, `ESC` plus the character is now sent.
## [0.13.18] - 2026-11-20

### Fixed
- **The name on the Windows taskbar and in file properties is now `FEditor`**: the taskbar (tooltip, pinned item, jump list) and the file's Properties → Details show the product name embedded in the exe, which was written in lowercase `feditor` and did not match the window title or the macOS name.

## [0.13.17] - 2026-11-19

### Changed
- **The "Output pane" setting moved to the settings panel's Interface tab**: the output pane is not part of the editing area, so its "Show" checkbox moved from the Editor tab to the Interface tab. The settings file is unchanged.

## [0.13.16] - 2026-11-18

### Added
- **A terminal tab can be closed with `Ctrl+W`**: while a terminal has the focus, `Ctrl+W` closes its tab. When something is still running under the shell (the shell itself does not count) it asks first, because closing ends that program too; closing with the tab's ✕ asks the same way. The settings panel's Terminal group can untick "Ctrl+W" so it goes to the shell as before (delete the previous word); the settings file gains `terminal_ctrl_w_closes`, on by default.

## [0.13.15] - 2026-11-18

### Added
- **`Alt+Arrow` moves the input focus between panes**: it picks the nearest pane in that direction (the preview pane and terminals count too); when several panes lie that way, the one directly facing the current pane wins, then the upper and the left ones. When there is no pane in that direction the keys go to the editor as usual (`Alt+Up/Down` still move the line). The "Shortcuts" page of the settings panel can change the modifier to `Ctrl+Alt`, `Ctrl+Shift` or `Alt+Shift`, or turn it off; the settings file gains `pane_nav`.
- **The terminal font can be set separately from the editor's**: the settings panel's Terminal group has a new "Terminal font", which follows the editor by default. The settings file gains `terminal_font_family`.

### Fixed
- **Nothing could be typed right after startup**: after the layout was restored, a terminal in an unfocused pane grabbed the keyboard focus while the focused pane (blue border) was never given it, so neither side accepted input. At startup the keyboard focus now goes to the focused pane, and unfocused panes no longer grab it.

## [0.13.14] - 2026-11-18

### Changed
- **The app icon is now a text document with a terminal**: the pencil in the lower right is replaced by a terminal window (dark body, green `>_`) and made larger, to show that FEditor combines a text editor and a terminal. Applies to Windows, macOS and Linux.

### Fixed
- **Carets kept blinking when the window was in the background**: after switching to another window, the editor and terminal carets still looked focused, which made it easy to type into the wrong window. When the window loses focus the editor caret is now hidden and the terminal caret becomes a hollow box, neither blinking.
## [0.13.13] - 2026-11-17

### Added
- **Terminal tabs can show the busy spinner**: while Claude Code or Codex is busy, the start of its title carries a rotating braille spinner (`⠂ ⠐`). The settings panel's Terminal group has a new "Tab title: Show the spinner" option, on by default, so the tab looks like Windows Terminal's; turn it off if you dislike the label jumping. The settings file gains `terminal_title_spinner`.

### Fixed
- **Windows: wrong colors when running Codex in the terminal**: the ConPTY built into Windows swallows the question programs ask for the terminal's background color (OSC 10 / 11), so Codex assumed a dark terminal and drew white-on-gray text and dark diffs even with a light FEditor scheme. The executable now embeds the newer ConPTY from Microsoft's Windows Terminal (MIT license, see [Third-party notices](THIRD-PARTY-NOTICES.md)) and unpacks it to `%LOCALAPPDATA%\feditor\conpty\` the first time a terminal is opened; nothing to install, it is still a single executable, and the terminal's environment variables are not changed. If unpacking fails it falls back to the built-in ConPTY.

## [0.13.12] - 2026-11-16

### Fixed
- **The Dock icon on macOS looked larger than other apps**: the artwork filled the whole canvas instead of leaving a margin like other macOS icons. macOS now uses an icon scaled to about 80% with a transparent border (both when run directly and in the packaged `FEditor.app`); the Windows and Linux icons are unchanged.

## [0.13.11] - 2026-11-16

### Fixed
- **Ctrl+V did nothing in the terminal on macOS, so Claude Code could not paste images**: on macOS only Cmd+V pastes, but Ctrl+V was also treated as a clipboard shortcut and swallowed. On macOS, Ctrl+C / X / V are now sent to the terminal as ordinary control characters (Claude Code reads the clipboard image on Ctrl+V, and Ctrl+C interrupts a program); Cmd+C / V still copy and paste. Windows and Linux are unaffected.

## [0.13.10] - 2026-11-15

### Fixed
- **Opening a terminal no longer changes the shell's environment**: opening a file inside a project with a virtual environment used to make new terminals put that environment first on `PATH` and set `VIRTUAL_ENV`. Terminals now always use the system's original environment; the detected environment is used only when you press Run, by calling the interpreter directly, and affects nothing else.
- **Commands from `[project.scripts]` in `pyproject.toml` are listed more completely**: in a uv or poetry project, `uv run name` / `poetry run name` is now listed even when the script is already installed in the virtual environment (only the direct entry used to remain); besides `.venv`, the environments `venv` and `env` are recognised too.

## [0.13.9] - 2026-11-14

### Added
- **Syntax highlighting for `.env` files**: `.env`, `.env.local`, `.env.production`, `.env.example` (any name starting with `.env.`), `*.env` and `.flaskenv` use the "config file" highlighting (`#` comments, `KEY=value`, strings, numbers), and Ctrl+/ toggles a `#` comment. Files with the same syntax (`.editorconfig`, `.gitconfig`, `.gitattributes`, `.gitmodules`, `.dockerignore`, `.npmrc`) join the same group; direnv's `.envrc` is a shell script and uses the Shell highlighting.
- **More extensions in the "config files" category of Open by default**: `.env`, `.flaskenv`, `.editorconfig`, `.gitconfig`, `.gitattributes`, `.gitmodules`, `.dockerignore`, `.npmrc`. The extension of `.env.local` and `.env.example` is `local` / `example` on Windows, which cannot be registered, so a double-click still opens them with the previous program (highlighting is not affected).

### Fixed
- **While running Claude Code in the terminal, the IME composition text jumped to the bottom-left and flickered**: on every redraw (a turning spinner, for example) Claude Code hides the cursor, jumps to the bottom of the screen to draw, and jumps back to the input box before showing it again; the composition text and the candidate window followed the cursor's position at that moment, so they jumped to the bottom in the middle of a redraw. While the cursor is hidden, the IME now stays at the position where the cursor was last shown; only when the cursor stays hidden for more than 1 second (the program draws its own cursor) does it use the cursor's current position.

## [0.13.8] - 2026-11-13

### Added
- **Drag tabs to reorder them**: drag a tab along its own tab bar and drop it to insert it there; a line marks the insertion point while dragging (Esc cancels), and the active tab stays the same. Dragging anywhere outside the tab bar still moves the tab to another pane or splits off a new pane as before.
- **The tab list can sort by name**: the bottom of the "Choose a tab" dropdown now has "Sort by name (ascending A→Z)" and "(descending Z→A)", case-insensitive with numbers compared by value (`a2` before `a10`).
- **Search only inside a selection**: a new "in selection" button on the second row of the find panel (current-document scope only): select text first, then press it, and find, replace, replace all and the hit list work only inside that text; searching wraps around inside the range, and the editor tints it. The range follows typing and replacing around it, and is cancelled when you switch tabs, reload, or switch to folder scope.

### Changed
- **The hit list now shows every match**: previously only the first match of a line was listed, so the count did not agree with the editor; now a line with three matches lists three, and empty matches count too. The 5000-result limit of the folder scope counts matches as well.

### Fixed
- **A pattern containing `\n` showed "not found" in the hit list**: the hit list matched line by line, and a line contains no newline character; it now matches against the whole text, so every match the editor finds is listed (a multi-line match only marks its first line).
## [0.13.7] - 2026-11-12

### Fixed
- **Ctrl+Tab and Ctrl+Shift+Tab did not switch tabs while the caret was in a terminal**: the terminal took the key and sent it to the shell as a plain Tab. These two combinations are now left for switching tabs; a plain Tab (the shell's completion) and all other keys are unchanged.

## [0.13.6] - 2026-11-12

### Fixed
- **"Next tab" and "Previous tab" on the "Shortcuts" page of the settings panel were missing Ctrl**: the real shortcuts are Ctrl+Tab and Ctrl+Shift+Tab, and they are now shown correctly.

## [0.13.5] - 2026-11-12

### Added
- **The preview and the editor scroll together**: scroll one side and the other follows to the matching passage (both ways; when either side reaches the bottom the other does too; it lines up with word wrap on as well). For now this covers the preview of Markdown files. "Synced scrolling" on the "Preview" page of the settings turns it off; settings key `preview_sync_scroll`, default `true`.
- **The macro panel has a "Macro docs" button** (to the right of "Show shortcuts"): it opens the macro documentation in the browser, the English version when the interface is in English.
- **Dragging a selection past the top or bottom edge of a terminal scrolls it automatically**: the farther from the edge the faster, it keeps going while the mouse is still, stops on release, and the selection follows.

### Changed
- **The macro documentation is rewritten as a user manual**: chapters in the order you use them (record your first macro, run, the panel, shortcuts, limiting to file types, managing files, writing your own, API reference, limits, troubleshooting), with tables and steps, and the buttons and icons it mentions are shown as the real icons.
- **A terminal tab no longer carries the default "Terminal N"**: a title set by the program is shown alone ("✳ Claude Code"), a folder reported by the shell is shown alone; "Terminal N" appears only when neither is known.
- **The "Shortcuts" page of the settings panel gets a scroll bar when the list is long**, and the groups are separated by lines.

### Fixed
- **The preview did not follow a file changed by another program**: after the editor reloaded it the buffer's revision number started over and the preview thought nothing had changed. Every load now has its own number and the preview redraws at once.
- **The settings panel stayed as tall as the tallest page seen**, leaving a large blank area under shorter pages; it now sizes itself to each page.
- **Git Bash in the terminal had no logo**: Git's `bash.exe` has no icon of its own, so the icon of `git-bash.exe` in the Git folder is used.

## [0.13.4] - 2026-11-12

### Fixed
- **A selection in the terminal jumped to the wrong place when the window or pane was made narrower**: after a resize the text reflows (and programs such as Claude Code redraw), so the selected cells no longer held that text. A resize now clears the selection; copy before resizing.

## [0.13.3] - 2026-11-12

### Changed
- **The Open and Save As dialogs now start in the current tab's folder**: the folder of the file for ordinary tabs, the working folder for terminal tabs; for an unsaved document or a folder that no longer exists the system decides. They used to start in the program's own folder or the last place used.

## [0.13.2] - 2026-11-12

### Changed
- **The unsaved mark on tabs is now a small red dot at the far right of the tab** (where the × is, which replaces it on hover) instead of a ● after the file name, and the tooltip says "Unsaved". The terminal's new-notification bell sits in the same spot. The window title and the tab list still use ●.

### Added
- **The output pane can be turned off in the settings** (Editor page, "Output pane: Show"): when off, even the collapsed title bar is hidden, errors and macro output no longer pop the panel open, and output is still recorded. Settings key `output_pane`, default `true`.
- **The terminal supports OSC 8 hyperlinks**: hold Ctrl over a link a program marked and the whole link is underlined, the tooltip shows the real address, and a click opens it. Only `http`, `https` and `mailto` open; anything the system would execute, such as `file:`, does not.
- **The terminal answers programs asking for its colors** (`?` in OSC 4 / 10 / 11 / 12): vim, bat, Claude Code and others use it to tell a dark theme from a light one; they now get the current colors.
- **The terminal receives notifications and folder reports**: notifications sent with OSC 9, OSC 777;notify or OSC 99 show a bell icon on the tab when it has no focus, like the bell does (not a ●, which would be confused with the unsaved mark of a file); on Windows, OSC 7 and OSC 9;9 from shells such as Git Bash and Nushell update the current folder (only folders that exist on this computer are accepted).

### Fixed
- **Text selected with the mouse in Claude Code inside the terminal could not be copied**: Claude Code handles mouse selection itself and asks the terminal to write the clipboard with an OSC 52 sequence, which FEditor ignored. It now writes the system clipboard (write only; requests to read the clipboard are not answered).

## [0.13.1] - 2026-11-11

### Changed
- **Word wrap now follows the file type**: the word wrap button in the settings panel's Display row now changes only the file type of the current document (Markdown can wrap while Python does not, each remembered separately); the File type page has a new Word wrap row to choose default, on or off for each type. Plain text files have their own setting too. The settings file gains `word_wrap.<language>`; types without their own line use the global default (the new "Word wrap: on by default" checkbox on the Editor page, which is the old `word_wrap`), so existing settings files keep working.

### Added
- **The terminal cursor blinks**: about every half second while the terminal has focus; it stays lit at the moment you type or send a key.

### Fixed
- **A flood of terminal output left the view away from the bottom** (a problem since the scroll bar of 0.12.1): while output kept growing, the scroll bar position lagged one screen behind and pulled the view up every frame. The scroll bar's position is now followed only while you actually drag it.
- **Selecting text in the terminal with the mouse often missed the first character under the pointer**: egui only starts a drag after the pointer has moved a little, but the selection started from that later position; it now starts where the button was pressed.
- **After typing in an opened longer file and pressing Ctrl+Z, the unsaved mark stayed**: the fingerprint compared against the loaded content depended on how the text happened to be split in memory, so identical content was judged different. It no longer depends on that. (New untitled documents were unaffected because their content is empty.)

## [0.13.0] - 2026-11-10

### Added
- **Command-line options**: the `feditor` command has a few more options.
  - `file:line[:col]`: open the file and jump to that position, e.g. `feditor src/main.rs:120:5`; files that do not exist yet work too (they open as new files to be created). Nothing is split when the whole text is itself an existing file.
  - `-w` / `--wait`: when a FEditor is already running, wait until the tabs of those files are closed before exiting (closing the window also ends the wait). This lets it serve as the editor for programs such as `git commit`: `GIT_EDITOR="feditor --wait"`.
  - `-n` / `--new-window`: do not hand the files to an open window; open a new window instead.
  - `-h` / `--help`, `-v` / `--version`, and `--` (everything after it is a file name).
  - The terminal command (`~/.local/bin/feditor`) stays in the foreground for `--wait`, `--help` and `--version`, and still runs in the background otherwise.
- **The title bar shows the version**: `name - FEditor 0.13.0`.

### Fixed
- **Shell rc files without an extension, such as `.zshrc`, `.bashrc` and `.profile`, were not highlighted as shell**: `zshrc`, `zshenv`, `zprofile`, `bashrc`, `bash_profile`, `bash_aliases`, `profile`, `kshrc` and so on (with or without the leading dot) are now recognized as shell.

### Changed
- The internal protocol a newly started program uses to hand files to a running FEditor has a new version; two versions running at once cannot hand files to each other (the newly started one opens its own window).

## [0.12.1] - 2026-11-10

### Added
- **The terminal has a scroll bar**: when output has scrolled off the screen, a scroll bar appears at the right edge (same style as the editor's: hidden until the pointer comes near), so you can drag back through the output and see how much there is. It is not shown for blank-only history or while a full-screen program such as vim runs.

### Fixed
- **Fast English typing suddenly produced capital letters when Caps Lock is used to switch the IME between Chinese and English**: in the IME's English mode Caps Lock is on, and while typing fast some letters bypassed the IME and were turned into capitals by the system (Windows Terminal and VSCode are unaffected because all their keys go through the IME). Now, when the IME has just sent English letters, a capital typed without Shift is turned back into lowercase; people who really use Caps Lock for capitals are not affected.
- **Shells installed with Scoop showed a generic blue-window icon on the terminal tab**: the icon of the program the shim points to is used instead.
## [0.12.0] - 2026-11-10

### Added
- **Recently opened files**: the last 10 files you opened are remembered; a new dropdown arrow next to "Open" on the toolbar lists them (the file name plus the folder in pale text), one click opens one, and the list can be cleared at the bottom. A file that cannot be opened (deleted, moved) is removed from the list with an explanation. Only files you open yourself count (the Open dialog, dropping on the window, hand-over from Explorer / Finder, the command line, Save as); restoring the previous tabs and jumping from a search result do not.
- **The Windows taskbar jump list**: right-clicking FEditor's icon shows a "Recent" category; one click opens the file in FEditor (handed to the running window when there is one). Files that no longer exist are not listed, and an item the user removed from the jump list is not added back.
- **The macOS Dock menu**: newly opened files are reported to the system's recent documents, so the Dock icon's menu lists them; clearing the list clears the system's too. (Not yet verified on a real Mac.)

## [0.11.0] - 2026-11-08

### Added
- **Macros can apply to certain file types only**: a `// @lang Rust, Python` header (names as in the status bar language list) limits a macro to those file types; a macro without `@lang` applies to all files, so old macros need no change. The macro panel lists only the macros that apply to the current file, those limited to other types are collapsed under "Macros for other file types"; shortcuts and F5 do not fire on a file the macro does not apply to. **Macros whose scopes do not overlap can share a shortcut.** The naming dialog at the end of a recording has one more choice (all files, or only files of the current language), and the dropdown on each row of the panel changes it later. See `docs/macros.en.md`.
- **Every row of the macro list has a "file types it applies to" dropdown**: it shows the current choice ("All files" when not limited); open it and tick the supported file types (several allowed), and the change takes effect at once. A shortcut that would clash with a macro whose scope overlaps is refused with an explanation.
- **A new "Shortcuts" page in the settings panel** lists the built-in shortcuts (file, tabs and terminals, editing, search, view, macros) and the shortcuts given to macros (pale when they do not apply to the current file); "Show shortcuts" at the bottom of the macro panel opens that page directly.

- **Wrap the selection in text**: a new `[ - ]` button next to "Reformat" on the toolbar opens the common choices (double quotes, single quotes, backticks, parentheses, square brackets, curly braces, angle brackets, bold, a Markdown code block), and you can type your own text for before and after (`\n` is a newline). The selection stays on the original text so it can be wrapped again; with no selection a pair is inserted and the caret stays between them; multiple carets each wrap their own; one undo step; the focus returns to the editor afterwards. Macros get `editor.wrap(before, after)`, which is recorded too.

### Fixed
- **After starting or stopping a macro recording, or running a macro, the keyboard focus stayed on the button**, so you had to click the editor to type, and clicking cleared the existing selection. The focus now returns to the editor. The same problem is fixed after: Save, Save as, F5 to rerun a macro, running a macro from the macro panel, reloading with an encoding, toggling the preview, changing the language / encoding / runtime in the status bar, and closing the macro naming, renaming, scope and delete dialogs.

## [0.10.0] - 2026-11-08

### Added
- **Project commands (Rust and Python projects)**: when a `.rs` or `.py` file is open, FEditor looks upwards from its folder for `Cargo.toml` and `pyproject.toml` and puts the commands they can run (`cargo run` / `--example` / `--bin`, `cargo test`, `cargo build`, uv's `uv run file` and the `[project.scripts]` scripts, poetry's `poetry run`, scripts already installed in the `.venv`) in the "Project commands" section of the status bar runtime list, and the Run button uses it (the default is still the interpreter; Rust has none, so the first project command is used). **When the tool a command needs (`cargo`, `uv`, `poetry`) is not on the system or cannot run, no item that could not run is offered**; only one line of text with an install hint remains. Discovery only reads configuration files and checks that the tool works; it never runs a command from the project. See `docs/project-commands.en.md`.

### Fixed
- The code comment describing `runtime_env` still said "only Python for now"; corrected.

## [0.9.1] - 2026-11-07

### Fixed
- **Boxes (missing glyphs) in the interface on Linux**: the fullwidth "＋", "－" and "／" in some help texts exist in Windows' Microsoft JhengHei but the fallback CJK fonts on Linux often lack them (for example the font-size hint under "Editor" in the settings panel). Interface texts now use the ASCII `+`, `-` and `/`, which every font has, and a test keeps fullwidth ＋ － ／ ＝ out of them.
- **A new blank document could not be added while a blank untitled tab was active**: pressing "New" did nothing when the active tab was a blank, unmodified untitled one. It now adds another one ("Untitled 2", ...); opening a file still reuses the active blank tab so no empty tab is left behind.
- **The font-size hint in the settings panel was too small to read**: it used a reduced size together with a pale gray; it is now as large as the other settings (still pale gray).
- **The "Terminal command" row in the settings panel overlapped the "Open by default" checkboxes** (macOS, Linux): the "Open by default" row holds a column of checkboxes taller than a normal row, the grid did not count that height, so the next row was drawn over it. The cell now uses a vertical layout, and a test measures the layout.

### Documentation
- Known issues now explains the Chinese boxes in the WSL (WSLg) title bar and the fix: it happens with a `C.UTF-8` system locale and goes away with a Chinese locale.

## [0.9.0] - 2026-11-07

### Added
- **Terminal tabs show the current folder**: the tab label becomes "Terminal 2 · feditor" and follows `cd`; a terminal you named yourself keeps its name. How the folder is obtained depends on the system and the shell:
  - **PowerShell (7 and Windows PowerShell, on every system)**: it reports the folder through a title sequence (OSC 2) every time it shows its prompt. At startup the program wraps the original `prompt` with `-NoExit -EncodedCommand` (after the profile has loaded, so the user's own prompt and `$?` are unaffected); if the configured shell arguments already contain `-Command` / `-File` nothing is added.
  - **cmd (Windows)**: a title sequence is put in front of the `PROMPT` environment variable; the original prompt is unchanged.
  - **Shells on macOS and Linux (zsh, bash, fish, ...)**: no cooperation from the shell is needed; the operating system is asked for the shell process's working directory (`proc_pidinfo` on macOS, `/proc/<pid>/cwd` on Linux), and the user's config files are left alone.
  - Git Bash, WSL and Nushell on Windows do not report yet, and their labels stay "Terminal N".
- **A new terminal reuses the current folder**: when the input focus is in a terminal (the focused pane is showing one), a new terminal starts in that terminal's current folder; (when the shell does not report its folder, the folder it was opened in); with the focus in the editor it works as before and uses the folder of the current file.
- **Terminals return to their folders when the program is reopened**: the `terminal =` line of the session file now also records the folder and the shell the terminal uses (records from older versions are still read). After a restart every terminal is still a fresh shell, but it starts in the folder it was in when the program was closed and runs the shell chosen originally; if the folder no longer exists the default is used. For shells that do not report a folder (Git Bash, WSL on Windows) the folder they were opened in is recorded.

- **Terminal tabs show the title a CLI tool reports**: programs such as Claude Code report their state with a title sequence (OSC 0 / 2), and it is now shown on the tab label ("Terminal 2 · ✳ Claude Code"), taking priority over the folder name; when the program exits and the shell is back at its prompt the folder is shown again. The shell's own default title (the executable's path) is not shown; a leading braille spinner animation (`⠂`) is removed so the label does not keep jumping; titles longer than 32 characters are shortened. A terminal you named yourself keeps its name.

- **Notifications from terminal programs (Codex CLI and others)**:
  - **Focus reporting**: the terminal sends `ESC[I` / `ESC[O` whenever it gains or loses the keyboard focus (including the window going to the background, the tab being in the background, or the focus being in another pane). Codex CLI only notifies while the terminal is unfocused and assumes it is focused at the start; FEditor never reported anything, so it never notified. On macOS / Linux and for Git Bash, WSL and the like on Windows it is sent when the program asks with `ESC[?1004h`; for PowerShell and cmd on Windows it is sent unconditionally, because ConPTY turns these two sequences into console focus events without the program asking first (that is what Codex reads on Windows, where it even turns `?1004` off itself), and the program's input does not get any extra character from them.
  - **The bell is the notification**: in FEditor (where `WT_SESSION`, `TERM_PROGRAM` and the other variables that identify a known terminal are not set) Codex CLI's "auto" mode notifies with the bell (BEL). When an unfocused terminal receives a bell, a ● appears after its tab label and goes away when you return to that terminal; when the window is not in the foreground the taskbar button also flashes.
  - OSC 9 notifications are not handled yet (`alacritty_terminal` does not hand out that sequence); if Codex is set to `notification_method = "osc9"` nothing arrives, so use `"auto"` (the default) or `"bel"`.

- **Untitled documents are numbered**: tabs without a file read "Untitled 1", "Untitled 2", ... so they can be told apart; each one takes the smallest free number among the open untitled documents, moving it to another pane does not renumber it, and the number is given up when it is saved to a file or closed. The path field of the status bar shows the same name.

- **Shift / Ctrl / Alt+Enter is a newline, not submit, in the terminal**: PowerShell (PSReadLine), Claude Code and similar programs can break the line in their input; Ctrl+Enter sends LF so Node programs can tell it is a newline.

### Changed
- **Closing a pane now closes all the tabs in it**: it used to move the tabs to the neighbouring pane; now the close button at the right end of a pane closes the whole pane, including its terminals (the shells end) and the documents being edited. If the pane holds unsaved documents they are asked about one by one (Save / Don't save / Cancel, plus "Don't save all" when more than one is unsaved): "Save" and "Don't save" close that tab right away once it is dealt with, so if you press Cancel halfway the tabs already closed do not come back and the remaining tabs (and the pane) stay; "Don't save all" closes the whole pane at once.

### Fixed
- **IME composition in the terminal**: the caret inside the composition is drawn in the right place, the arrow keys move it within the composition, and the composed text wraps at the pane edge.
- **Clicking on a pane under a confirmation dialog stole the focus**: when the position pressed on a dialog button had another pane underneath, that pane took the focus and "Save" / "Don't save" acted on the wrong tab. One symptom: when closing a pane, "Don't save" made the dialog appear again and the pane could not be closed, only "Don't save all" worked. The pane focus no longer changes while a dialog is open.
- **Seams in the terminal's block characters**: block elements (U+2580–259F: halves, eighths, quadrants, shades) are now drawn as pixel-aligned rectangles and cell edges are aligned to physical pixels, so the Claude Code mascot no longer has a dark vertical line in the middle.
- **Missing glyphs in the terminal (⏵ ⏸ and similar symbols)**: Segoe UI Symbol was added to the font fallback, so Claude Code's "⏵⏵ auto mode" is no longer two boxes.

## [0.8.0] - 2026-11-05

### Added
- **Find, replace and find in a folder are now one panel**: Ctrl+F opens it and searches the current document, Ctrl+Shift+F opens it with the scope set to a folder, and Ctrl+H also expands the replace field; the search text, options and replacement exist only once, the old find bar at the top is gone, and the two search buttons on the toolbar are merged into one. The panel is docked to one edge of the window and takes that whole edge (on the right by default); the remaining space is what the other panes get. Drag the panel's title to move it to the top, bottom, left or right edge, and drag the divider between it and the other panes to resize it.
- **The scope can be switched**: the "folder" and "include subfolders" state buttons on the second row. With the folder off, the current document (including unsaved content) is searched as you type; with it on, a folder is searched, by default the folder of the active tab's file (it follows tab switches until you edit or pick a folder yourself), and "include subfolders" is off by default.
- **Results are shown in two tables**: files (file name, hit count) and the hits of the selected file (line number and the text around the match, the match colored), each with a caption and a frame; a wide, short panel puts them side by side and a narrow, tall one stacks them, the divider between them can be dragged to change the ratio (double-click to reset), and when stacked the file table is only as tall as its files need. Folder results appear while the search is still running; click a file or a hit to open it with the caret on the match, scrolled into view; when the search finishes the table first scrolls to the hit on screen, or the first hit is opened if the current file has none. When a table has focus the arrow keys, PageUp / PageDown and Home / End move through the hits, and F3 / Shift+F3 move to the next / previous result.
- **Enter in folder scope**: after the conditions change, Enter searches; once searched, Enter steps to the next hit (Shift+Enter the previous one) and the input focus stays in the field; Esc closes the panel from anywhere inside it.
- **Folder scope can replace too**: "replace this match" opens the file, replaces in its tab and moves on to the next result; "replace all" asks first, files open in tabs are changed in their tabs (undoable) and the others are written to disk directly (keeping encoding and line endings).
- **The search panel layout is remembered**: the docked edge, the width (left/right edge) or height (top/bottom edge), and the split between the two tables are saved in the settings file (`search_dock`, `search_dock_width`, `search_dock_height`, `search_split`) and restored on the next start; whether the panel is open is not remembered.
- **Search hits in the editor are marked with a rounded box**, the mark goes away when you click elsewhere in the editor, and the current highlight is cleared before searching again or switching the scope.

### Fixed
- The search button of the folder search panel did not match the other search options in size and position; it is now the same size and sits right after the options.
- When the panel gets narrow the search box shrinks first (only when the option buttons have no room left) and the other fields (folder, file filter, file name column) shrink too, so buttons and the hit counts are no longer pushed out of the panel.
## [0.7.0] - 2026-11-05

### Added
- **Open by default (double-click opens in FEditor)**: the settings panel's Interface page gains an "Open by default" switch with category ticks (source code, config files, markup, plain text; only the first two are ticked by default; files that are run when double-clicked, such as `.bat`/`.cmd`/`.exe`, are not included). On Windows it is registered in the current user's registry: FEditor appears under "Open with" and "Default apps", extensions with no default program yet are set to FEditor, and the ones the user already chose a program for (which the system does not let programs change) are listed with the system's "Default apps" page opened for the user to confirm; on macOS it sets the Launch Services default handler (the original is backed up and restored when unticked); on Linux it writes `feditor.desktop` and `mimeapps.list`. The settings file gains `file_assoc` and `file_assoc_groups`.
- **Shell rc files without an extension are recognized**: `.zshrc`, `.bashrc`, `.zprofile`, `.bash_profile`, `.profile`, `.zshenv` and so on (with or without the leading dot) are detected as the Shell language, so they get syntax coloring and can be configured on the "File types" page. They are not treated as runnable scripts (no shebang and no clear extension).
- **Shell scripts can be run too, and the status bar shows their interpreter**: the interpreter comes from the shebang (`#!/bin/bash`, `#!/usr/bin/env zsh`...), then from the extension when there is no shebang (`.sh`/`.bash` bash, `.zsh` zsh, `.ps1`/`.psm1` PowerShell, `.bat`/`.cmd` cmd); it is looked up on `PATH`, checked in the background with its version shown, and can be changed by hand. On Windows, bash skips WSL's `bash.exe` in `system32` and `WindowsApps` and uses the real `bash.exe` inside the Git folder that `git-bash` (a scoop shim also works) belongs to. A file with an unclear extension and no shebang is not treated as a runnable script. Files without an extension but with a shebang (Python, shell) can be run too.
- **A non-existent file given on the command line**: `feditor new.py` with a file that does not exist yet opens a blank document whose tab is named after it and is marked unsaved; the file is created when you save (like vim). A running FEditor that receives the forwarded path does the same. Until the file is created it is never reported as deleted, and emptying the text again still counts as unsaved; an invalid file name (e.g. a Windows reserved name) is not opened, and a missing folder gets a warning that saving will fail.

### Fixed
- **cmd's version could not be read**: without a console window `cmd /c ver` prints a localized "[版本 10.0…]" (Big5), and the code only knew the English `[Version ` and read the output as UTF-8, so `.bat` files found no cmd. The output is now read as bytes and, without the English prefix, the first dotted number is used.
- **After opening a file the keyboard focus moves to the editor right away**: when the current document was a blank new one, the opened file reused it without a new tab, and in that case the focus stayed on the "Open" button so you had to click the editor before typing.

## [0.6.0] - 2026-11-04

### Added
- **Run the current file in the terminal**: a new "Run" toolbar button (a terminal prompt with a small play triangle; the dropdown beside it sets command-line arguments, remembered per file, settings key `run_args.<file path>`) runs the current file in a terminal tab with the detected (or manually chosen) runtime environment (Python for now). Unsaved changes are saved first; the same terminal is reused, and before running again the previous run is interrupted and the shell changes to the file's folder; the command is quoted for the shell (bash/zsh, PowerShell, cmd).
- **Automatic runtime environment (Python)**: opening a `.py` file shows the Python it found and its version in the status bar (virtual environments from the file's folder upwards, then `VIRTUAL_ENV`/`CONDA_PREFIX`, then the global interpreters on `PATH`; checked in the background and cached). Click it to see every candidate, pick one by hand (remembered per project) or search again. A new terminal automatically gets the project's virtual environment first on `PATH` and `VIRTUAL_ENV` set. The search rules are data so other languages can be added later. The settings file gains `runtime.<project folder>`.
- **Terminal command (macOS, Linux)**: a new "Terminal command" switch in the settings panel's Interface page adds or removes a `feditor` command in `~/.local/bin` (a short script that starts the app in the background). A dialog reminds you to put `~/.local/bin` in your `PATH` when it is added; only a script FEditor created is touched, a different file with the same name is never overwritten or deleted, and the path is refreshed on the next start if the app moved. The settings file gains `cli_command`.
- **"Don't save any" when closing the window**: when several documents are unsaved, the save prompt gains a "Don't save any" button that closes right away instead of asking one by one; it is not shown for the last remaining document.
- **A "File types" page in the settings panel**: pick a file type from a dropdown (types that already have their own settings are marked with ●) and set that one type's Tab width and the "Wrap style" for how Reformat breaks inside brackets (align with the first argument / break and indent); the type's indent rule is shown too. The per-file-type width list that used to be on the editing page moved here, and the editing page keeps only the default Tab width.
- **Auto indent**: Enter indents by file type: a line ending in `{ ( [` (or `:` in Python) indents the next line one more level, Enter between a pair of brackets opens three lines, and typing `} ) ]` on a blank indented line removes one level; brackets in strings and comments are ignored. The indent characters follow "Spaces instead of Tab" and the Tab width. A new "Auto indent" switch in the settings panel's editing page (on by default); the settings file gains `auto_indent`. Custom language files gain `indent = none|brace|python`.
- **Reformat**: a new "Reformat" toolbar button (`Alt+Shift+F` in the editor, `editor.run("reformat")` in macros). With a selection only the selected lines are processed, otherwise the whole document. It recomputes indentation from the bracket depth and trims trailing whitespace (lines inside multi-line strings and block comments are left alone); JSON is pretty-printed completely (key order kept); Python and other types with no depth rule only get trailing whitespace trimmed and indentation converted to the current setting.
- **Wrapping inside brackets in Reformat**: when the safe margin is enabled, Reformat joins needless line breaks inside round and square brackets back into one line and breaks what goes past the safe margin inside the brackets; how the next line lines up follows the language's wrap style (`align` lines up with the first argument, `hang` breaks and indents one level). Language files gain `wrap` and `trailing_comma`, and the settings file gains `wrap_style.<language name>` to override. Indentation also now adds only one level for a line that opens several brackets (the body of `foo(a, |x| {` is indented once).

## [0.5.1] - 2026-11-04

### Fixed
- **macOS "Open With" missed `.toml`, `.json`, `.rs` and similar files**: only `public.data` and a few other types were declared, but the system ignores `public.data` and does not know types for extensions like `.toml`. The app now declares the system text types (text, source code, JSON, XML, YAML, script) and adds an explicit extension list for files without a defined type. Images, archives and the like no longer list FEditor.

## [0.5.0] - 2026-11-04

### Added
- **macOS: Finder "Open With" list**: `FEditor.app` declares that it can open text-like files, so Finder's "Open With" menu lists it; it also handles the open-document events from "Open With" and from dropping files on the Dock icon (both when launching and when already running).

### Changed
- **Starting with paths reuses a running FEditor**: when started with paths from the File Explorer / Finder context menu (or the command line) while a FEditor is already running, the paths are handed to it and its window is brought to the front instead of opening a new window; otherwise it starts itself. Selecting several files in File Explorer also yields a single window. Starting without paths still opens a new window.

## [0.4.1] - 2026-11-04

### Fixed
- **Windows taskbar icon**: the taskbar button showed the generic blank-window icon. Once the window appears, the icon embedded in the exe is now explicitly set as both the large and the small window icon (sized for the screen scaling).

## [0.4.0] - 2026-11-04

### Added
- **File Explorer / Finder context menu integration**: a new "Add to the context menu" switch on the "Interface" page of the settings panel. Files gain "Open with FEditor" and folders (including the empty space inside) gain "Pick files to open with FEditor..." (the open dialog starting in that folder). On Windows it is written to the current user's registry without administrator rights; on macOS two Finder Quick Actions are generated. The entries are refreshed at startup when the program moves or the language changes. The command line now accepts several paths (files or folders) at once.

## [0.3.0] - 2026-11-04

### Added
- **Settings panel with tabs on the left**: Interface, Editor, Preview, Terminal and Status bar each get a page instead of one long scrolling list; the "Per file type" list no longer overlaps the items below it.
- **Indentation conversion tools**: two new toolbar buttons, "Tabs to spaces" and "Indentation spaces to Tabs", convert by the Tab width; with a selection only the selected lines are converted, otherwise the whole document, and spaces to Tabs only touches leading indentation. Macros gain the editor commands `tabsToSpaces` and `spacesToTabs`.
- **Tab width and spaces instead of Tabs**: the "Editor" group of the settings panel gains "Tab width" (4 by default), "Per file type" (give one file type its own width; types without one use the default) and "Use spaces" under "Typing Tab" (shared by every file type). With spaces on, the Tab key pads up to the next tab stop and multi-line indent adds a Tab width of spaces; Tabs already in a file are left alone. Each editor pane lays out by its own document's file type, and word wrap and the horizontal scroll range are recomputed when the width changes. The settings file gains `tab_width`, `tab_width.<language>` and `tab_spaces`.
- **Margin guide**: a new "Margin guide" in the "Editor" group of the settings panel: tick it to enable (on by default) and set a column (80 by default); from the right edge of that column on, the whole area to its right is tinted faintly, so on a line that runs past the guide the extra characters land in the tinted area. A full-width character counts as two columns, as on screen; the column is remembered while the guide is unticked.
- **A list of shells and a default terminal**: the shells available on this machine are found automatically (Windows: PowerShell 7, Windows PowerShell, cmd, Git Bash, WSL, Nushell; macOS / Linux: `$SHELL` and `/etc/shells`). A dropdown next to the toolbar's terminal button adds a terminal with the shell you pick (affecting only that terminal), each entry showing that shell's icon (on Windows taken from the executable itself; terminal tabs show it too); the arrow is as tall as the other toolbar buttons; the button itself uses the "Default terminal" in the "Terminal" group of the settings panel (choose from the list or write your own command).
- **Terminal: clickable URLs**: hold Ctrl and hover a URL to underline it, and click to open it in the default browser (including URLs that wrap over several rows).
- **Links to local files in the preview**: relative paths (relative to the document's folder), absolute paths and file:// URLs open in a new editor tab, and every other link (URLs, e-mail addresses, ...) goes to the default browser.
- **Search inside the terminal**: press Ctrl+F (as in the editor; a full-screen program still gets it while it runs) while a terminal has the focus to open a search bar; it searches live, ignoring case and including the history scrolled out of view, highlights the matches, moves between them with Enter / Shift+Enter, and closes with Esc.

### Changed
- **Number fields in the settings panel no longer carry their unit inside the input field**: the unit (pt, cols, :1) is written next to the field and the field holds only the number, so nobody wonders whether to type the unit too.

### Fixed
- **The toolbar's terminal button no longer looks like a toggle**: it is an action button that adds a terminal, so it does not switch to the active style after being pressed and keeps the ordinary tool style.
- **Terminal: pressing Ctrl (or Shift, Alt) alone sent Ctrl+C**: a modifier key by itself is also a key event, and the first letter of its name was mistaken for a Ctrl+letter (ControlLeft → Ctrl+C). Now only real letter keys are turned into control characters.

## [0.2.1] - 2026-11-03

### Changed
- **The Windows release is now a single `feditor-windows-x64.exe`**: no zip any more, just download and run it. The C runtime is linked statically, so the Visual C++ redistributable does not need to be installed.
- The ends of the status bar and the output panel line up with the outer edges of the pane cards instead of sticking out past the rounded frames.

### Added
- **Margin guide**: a new "Margin guide" in the "Editor" group of the settings panel: tick it to enable (on by default) and set a column (80 by default); from the right edge of that column on, the whole area to its right is tinted faintly, so on a line that runs past the guide the extra characters land in the tinted area. A full-width character counts as two columns, as on screen; the column is remembered while the guide is unticked.
- **Mouse reporting in the terminal**: when a program (vim, htop and the like) asks for mouse reporting with sequences such as `ESC[?1000h`, presses, releases, drags and the wheel are sent to it; holding Shift still lets you select text.
- **Terminal settings** (a new "Terminal" group in the settings panel): the font size (Ctrl +/- adjusts it when a terminal is clicked), the minimum contrast between text and background (previously fixed at 3:1, now adjustable or off), and the shell new terminals run (arguments allowed).

## [0.2.0] - 2026-11-03

### Changed
- **Documentation reorganized**: the README now holds only what users need to know (download, operations, how each feature is used); what developers and advanced users need moved to `docs/`: [Macros](docs/macros.en.md), [Preview plugins](docs/preview-plugins.en.md), [Customization and settings file](docs/customization.en.md), [How the editor works](docs/internals.en.md), [Development guide](docs/development.en.md) (each with a Chinese version).
- **External change detection now uses a file-system watcher** (`notify`): instead of polling only the active file of the focused pane once a second, the folders of all open files are watched, covering every tab in every pane; a change is handled as soon as it settles (short debounce), with a re-check every 5 seconds and when the window regains focus as a fallback. A background tab without unsaved changes is reloaded automatically; otherwise its tab is marked "(changed on disk)" and you are asked when you switch to it.

### Added
- **Margin guide**: a new "Margin guide" in the "Editor" group of the settings panel: tick it to enable (on by default) and set a column (80 by default); from the right edge of that column on, the whole area to its right is tinted faintly, so on a line that runs past the guide the extra characters land in the tinted area. A full-width character counts as two columns, as on screen; the column is remembered while the guide is unticked.
- **Terminal** (experimental): the `>_` toolbar button or `` Ctrl+Shift+` `` adds a terminal running the system's default shell. A terminal is a kind of tab, labeled only with a name ("Terminal 1", "Terminal 2", ... by default; double-click the tab to name it yourself): you can open many, drag a tab into any pane's tab bar or to a pane's side to split it into a new pane, and the shell keeps running while it is not shown; `` Ctrl+` `` cycles focus through the terminals. Colors, full-screen programs, IME, copy/paste and wheel scrolling are supported. Terminal tabs are saved in the session: after a restart they come back in the same order with the same names (each is a fresh shell).
- **Minimum-contrast guard in the terminal**: text whose contrast with its background is below 3:1 (black on black, pale yellow on a light background, ...) is adjusted toward something readable while keeping its hue; text with enough contrast is untouched, and graphic glyphs (blocks, box drawing, Powerline symbols) are never adjusted.
- **Terminal colors belong to the color scheme**: schemes gain 16 terminal colors (black, red, green, yellow, blue, magenta, cyan, white and their bright variants; the config keys are `term_*`). Each built-in dark and light scheme has its own set (Dracula, Nord, Catppuccin, Gruvbox, etc. use the palettes commonly used with them), custom schemes can adjust them, and unspecified ones are inherited from the base. The default text and background of the terminal also follow the scheme.
- **Deleted or moved files**: the tab is marked "(deleted)" and a message is shown once in the output panel; the tab keeps its content, saving recreates the file, and it returns to normal if the file reappears.

## [0.1.5] - 2026-11-03

### Added
- **Margin guide**: a new "Margin guide" in the "Editor" group of the settings panel: tick it to enable (on by default) and set a column (80 by default); from the right edge of that column on, the whole area to its right is tinted faintly, so on a line that runs past the guide the extra characters land in the tinted area. A full-width character counts as two columns, as on screen; the column is remembered while the guide is unticked.
- **Preview**: the "eye" button on the toolbar (Ctrl+Shift+P) opens a preview pane (there is only one in the whole program, shared by all documents), following the focused document, its tab, and its text. Built in: Markdown, CSV/TSV (tables), JSON/TOML/YAML (collapsible trees, with the line and column of errors), and SVG.
- **Preview plugins**: `previews/*.js` in the config folder (the settings panel has a "Preview folder" button). Plugins run in the macro sandbox, declare `@extensions` and `@output` (`markdown`, `table`, `tree`, `svg`, `text`), and define `preview(text, info)`. Examples included: a log-file table, an INI tree, and a to-do list.
- **The pane layout is remembered**: after closing and reopening, every pane (its tabs, active tab, caret, divider ratios, focus, and preview panes) comes back; files that no longer exist are skipped, and a pane with no file left to open does not reappear.
- **Markdown preview understands the HTML `<kbd>`, `<picture>`, `<img>`, and `<br>`**: `<kbd>` is drawn as a key; `<picture>` picks the image for the dark or light theme (like GitHub). Other HTML is still not rendered.
- **The preview pane can take the input focus**: click it and the zoom shortcuts (Ctrl + / −, Ctrl + wheel, Ctrl + 0) adjust the preview font size, independent of the editor font size (the "Preview" group of the settings panel gains a "Preview font size"); click an editor pane or switch tabs and the focus returns to the editor.
- **The preview pane can be dragged anywhere in the layout like any other pane**: drag its title to the left, right, or bottom of another pane; you can also drag a tab onto the left, right, or bottom of the preview pane to split the preview pane. The preview pane is no longer tied to one pane, so it stays when other panes are closed.
- **A "Choose a tab" dropdown in the tab bar** lists all the tabs of the pane; pick one to switch to it.

### Fixed
- Tables in the Markdown preview had very narrow columns, with text squeezed to one character per line or cut off: column widths now follow the content, and only when the table does not fit are the wider columns shrunk proportionally, with the text wrapping inside the cells.
- A big blank gap appeared above tables in the Markdown preview: a `<picture>` / `<img>` inside a table cell was treated as a standalone block and moved above the table, and `width` / `height` were ignored. Images can now appear inside table cells, paragraphs, and headings (inline) and honor `width` / `height` (for example 24-pixel toolbar icons).
- In Markdown preview tables, columns did not line up between rows when the images in one column had different widths: each row was laid out on its own while the column width came from an estimate, so an image wider than the estimate pushed the rest of that row out of place. Column widths are now estimated from the real width in the image file header (counted up to 240 pixels), images in cells are always scaled down to fit the column, and every cell sits at a fixed position computed from the column widths, so content that overflows can never push other columns around.
- Code blocks, inline code, and `<kbd>` in the Markdown preview were much bigger than the body text: the preview drew monospaced text at the editor font size, which went out of balance as soon as the editor font size was raised. The preview's monospaced text is now derived from the body font size and no longer depends on the editor font size.

### Changed
- **Documentation reorganized**: the README now holds only what users need to know (download, operations, how each feature is used); what developers and advanced users need moved to `docs/`: [Macros](docs/macros.en.md), [Preview plugins](docs/preview-plugins.en.md), [Customization and settings file](docs/customization.en.md), [How the editor works](docs/internals.en.md), [Development guide](docs/development.en.md) (each with a Chinese version).
- In the find bar, Tab now only switches between the search and replace fields (and expands the replace row if it is collapsed); the other buttons (options, previous / next, replace, close, ...) are mouse-only and are never reached by Tab.
- The separator line under the toolbar is gone (the border at the top of the panes already separates them), and the panes now sit right under the toolbar instead of leaving a big gap.
- When tabs do not fit, the thick scrollbar is gone; thin-line `<` and `>` arrows on both sides scroll the tabs instead (the mouse wheel works too), and switching tabs scrolls the bar to the active one.
- Dropping a **folder** into the window now shows the Open File dialog starting in that folder so you can pick which files to open (it used to be skipped with a warning).

## [0.1.4] - 2026-11-02

### Changed
- **Documentation reorganized**: the README now holds only what users need to know (download, operations, how each feature is used); what developers and advanced users need moved to `docs/`: [Macros](docs/macros.en.md), [Preview plugins](docs/preview-plugins.en.md), [Customization and settings file](docs/customization.en.md), [How the editor works](docs/internals.en.md), [Development guide](docs/development.en.md) (each with a Chinese version).
- **Tabs now look like workbook tabs**: the active tab has the same color as the editor below it, rounded top corners, joins the editor at its lower edge, and has a thin accent line at its bottom edge (like a workbook sheet tab); the other tabs have no fill, only dimmer text, separated by thin lines, with a faint background appearing on hover. The leftmost tab lines up with the editor's text area (right of the line-number gutter).

### Fixed
- After switching, adding, opening, or closing a tab, the keyboard focus returns to the editor so you can type right away (clicking a tab used to leave the focus on the tab).

## [0.1.3] - 2026-11-02

### Added
- **Margin guide**: a new "Margin guide" in the "Editor" group of the settings panel: tick it to enable (on by default) and set a column (80 by default); from the right edge of that column on, the whole area to its right is tinted faintly, so on a line that runs past the guide the extra characters land in the tinted area. A full-width character counts as two columns, as on screen; the column is remembered while the guide is unticked.
- **Split panes**: drag a tab to the left, right, or bottom edge of the editor area to split off a new pane in that direction (the area is previewed while dragging). Panes nest, and each has its own independent tab bar and a close-pane button (the pane's tabs move to the neighbouring pane). Panes are rounded cards with a gap between them (the focused one has an accent border). Dividers can be dragged, and a pane never gets smaller than 240×140 points.
- **Interface language**: a three-state button in the settings panel cycles "Follow system" (globe icon), "中文" (Chinese, a "中" icon), and "English" (an "En" icon), and the change applies immediately. With "Follow system", a Chinese system gets Chinese and everything else gets English.
- The status bar shows the caret position as "行 X，欄 Y" (line X, column Y, starting at 1). In the column number, full-width characters (CJK ideographs, kana, Hangul, full-width punctuation) count as 1 or 2 columns, chosen under "欄號" (column number) in the settings panel (default 1).

### Changed
- **Documentation reorganized**: the README now holds only what users need to know (download, operations, how each feature is used); what developers and advanced users need moved to `docs/`: [Macros](docs/macros.en.md), [Preview plugins](docs/preview-plugins.en.md), [Customization and settings file](docs/customization.en.md), [How the editor works](docs/internals.en.md), [Development guide](docs/development.en.md) (each with a Chinese version).
- The settings panel is split into four groups, "Interface", "Color schemes", "Editor", and "Status bar", with separators between them; every row has the same height and spacing.

### Fixed
- Chinese text in the interface (dropdowns, labels, buttons) sat lower than the Latin text next to it: the baseline gap between the interface font and the Chinese font is now measured and the Chinese text is lifted to match.
- In the settings panel, the text labels of the "Appearance" and "Show" rows were not vertically aligned with the icon buttons next to them.

## [0.1.2] - 2026-11-02

### Added
- **Margin guide**: a new "Margin guide" in the "Editor" group of the settings panel: tick it to enable (on by default) and set a column (80 by default); from the right edge of that column on, the whole area to its right is tinted faintly, so on a line that runs past the guide the extra characters land in the tinted area. A full-width character counts as two columns, as on screen; the column is remembered while the guide is unticked.
- **Color schemes**: light and dark each get their own scheme. Built in: 11 dark (EVA, Dracula, Monokai, Solarized Dark, One Dark, Nord, Gruvbox Dark, Tokyo Night, Catppuccin Mocha / Macchiato / Frappé) and 7 light (Default Light, Solarized Light, GitHub Light, One Light, Gruvbox Light, VS Code Light+, Catppuccin Latte).
- **Custom color schemes**: "Edit current scheme…" in the settings panel adjusts 25 colors with a live preview and saves to `themes\*.conf`; you can also write a scheme file yourself, which is re-read whenever the settings panel opens.
- **Syntax coloring**:
  - Pick the language in the status bar; documents without a file name are detected from their content (shebang, `<?php`, HTML/XML, JSON).
  - Define custom languages with `syntax\*.conf`.
  - Embedded expressions in strings (JavaScript template strings, Python f-strings, Shell) are colored as code.
- **Drag and drop to open**: drag files from the file manager into the window; several files open one tab each.
- **Double-click a tab to rename the file** (for a tab that was never saved, it opens "Save As").
- **Recording a macro now asks for a name** first; the macro panel can rename a macro (it rewrites the header's `@name`).
- **Collapsible output panel**, collapsed by default and showing only the latest message; it pops open temporarily for errors or macro output.
- BOM is now part of the encoding list as separate entries (UTF-8 BOM, UTF-16LE BOM, …); the separate BOM button is gone.
- Dialogs (save, reload, delete, rename) are now flat in-app dialogs instead of system ones.

### Fixed
- The Windows build no longer opens a black console window behind the editor.
- Running a macro with its shortcut (for example Alt+M) no longer types that letter.
- The "find in files" icon now draws the bottom edge of the folder.
- The tab's × is part of the tab and only appears on hover; tabs, the status bar, and dropdowns no longer draw an outline on hover, and the list scrollbar no longer overlaps the item backgrounds.

## [0.1.1] - 2026-11-01

Only the macOS packaging changed; the program itself is identical to 0.1.0.

- macOS now ships as a `.dmg`: open `feditor-macos.dmg` and drag `FEditor.app` onto the Applications shortcut (0.1.0 was a bare executable).
- `FEditor.app` has its own icon and `Info.plist` and is ad-hoc signed (not notarized by Apple; Apple Silicon only).
- CI checks on macOS that the `.app` and `.dmg` are packaged correctly.
- The README has a new "Download" section.

## [0.1.0] - 2026-11-01

The first public release.

- Editing: custom-drawn editor area (tested with 346 MB / 4 million lines), undo/redo, word wrap, line numbers, current-line highlight, whitespace display, line operations, multiple carets, rectangular selection.
- Tabs with session restore; detects and asks when another program changes a file.
- File formats: encoding auto-detection; save as UTF-8 (with or without BOM), Big5, GBK, Shift_JIS, EUC-KR, or UTF-16; LF/CRLF/CR line endings.
- Search: find/replace (regular expressions run in linear time), background "find in files".
- Syntax coloring: 14 language families, embedded expressions in strings, language picker in the status bar, content-based detection when there is no file name, custom languages via `syntax/*.conf`.
- JavaScript macros: QuickJS engine (with time and memory limits), recording, macro panel, editor API.
- Interface: icon toolbar, light/dark themes (EVA palette), monospace-only font list, input method support (verified on Windows).

[0.13.19]: https://github.com/codemee/feditor/releases/tag/v0.13.19
[0.13.18]: https://github.com/codemee/feditor/releases/tag/v0.13.18
[0.13.17]: https://github.com/codemee/feditor/releases/tag/v0.13.17
[0.13.16]: https://github.com/codemee/feditor/releases/tag/v0.13.16
[0.13.15]: https://github.com/codemee/feditor/releases/tag/v0.13.15
[0.13.14]: https://github.com/codemee/feditor/releases/tag/v0.13.14
[0.13.13]: https://github.com/codemee/feditor/releases/tag/v0.13.13
[0.13.12]: https://github.com/codemee/feditor/releases/tag/v0.13.12
[0.13.11]: https://github.com/codemee/feditor/releases/tag/v0.13.11
[0.13.10]: https://github.com/codemee/feditor/releases/tag/v0.13.10
[0.13.9]: https://github.com/codemee/feditor/releases/tag/v0.13.9
[0.13.8]: https://github.com/codemee/feditor/releases/tag/v0.13.8
[0.13.7]: https://github.com/codemee/feditor/releases/tag/v0.13.7
[0.13.6]: https://github.com/codemee/feditor/releases/tag/v0.13.6
[0.13.5]: https://github.com/codemee/feditor/releases/tag/v0.13.5
[0.13.4]: https://github.com/codemee/feditor/releases/tag/v0.13.4
[0.13.3]: https://github.com/codemee/feditor/releases/tag/v0.13.3
[0.13.2]: https://github.com/codemee/feditor/releases/tag/v0.13.2
[0.13.1]: https://github.com/codemee/feditor/releases/tag/v0.13.1
[0.13.0]: https://github.com/codemee/feditor/releases/tag/v0.13.0
[0.12.1]: https://github.com/codemee/feditor/releases/tag/v0.12.1
[0.12.0]: https://github.com/codemee/feditor/releases/tag/v0.12.0
[0.11.0]: https://github.com/codemee/feditor/releases/tag/v0.11.0
[0.10.0]: https://github.com/codemee/feditor/releases/tag/v0.10.0
[0.9.1]: https://github.com/codemee/feditor/releases/tag/v0.9.1
[0.9.0]: https://github.com/codemee/feditor/releases/tag/v0.9.0
[0.8.0]: https://github.com/codemee/feditor/releases/tag/v0.8.0
[0.7.0]: https://github.com/codemee/feditor/releases/tag/v0.7.0
[0.6.0]: https://github.com/codemee/feditor/releases/tag/v0.6.0
[0.5.1]: https://github.com/codemee/feditor/releases/tag/v0.5.1
[0.5.0]: https://github.com/codemee/feditor/releases/tag/v0.5.0
[0.4.1]: https://github.com/codemee/feditor/releases/tag/v0.4.1
[0.4.0]: https://github.com/codemee/feditor/releases/tag/v0.4.0
[0.3.0]: https://github.com/codemee/feditor/releases/tag/v0.3.0
[0.2.1]: https://github.com/codemee/feditor/releases/tag/v0.2.1
[0.2.0]: https://github.com/codemee/feditor/releases/tag/v0.2.0
[0.1.5]: https://github.com/codemee/feditor/releases/tag/v0.1.5
[0.1.4]: https://github.com/codemee/feditor/releases/tag/v0.1.4
[0.1.3]: https://github.com/codemee/feditor/releases/tag/v0.1.3
[0.1.2]: https://github.com/codemee/feditor/releases/tag/v0.1.2
[0.1.1]: https://github.com/codemee/feditor/releases/tag/v0.1.1
[0.1.0]: https://github.com/codemee/feditor/releases/tag/v0.1.0
