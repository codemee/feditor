# What You Need to Know to Build a Terminal: Field Notes from FEditor

[繁體中文](terminal-guide.md)

This guide turns every terminal problem we met, from the day terminal tabs arrived in 0.2.0 until now, into a tutorial. Each section gives the **concept**, then the **pitfalls** we hit and the **fixes**. For where things live in the code, read [Internals](internals.en.md#how-the-terminal-is-built); this page is about *why*.

## Contents

1. [The big picture: the layers of a terminal](#1-the-big-picture)
2. [Pseudo-terminals (PTY / ConPTY)](#2-pseudo-terminals)
3. [Escape sequences: the language between programs and terminal](#3-escape-sequences)
4. [Write your own, or use an emulator core](#4-the-emulator-core)
5. [Input: turning keys into bytes](#5-input)
6. [Output: drawing the grid](#6-output)
7. [Programs ask the terminal questions](#7-queries-from-programs)
8. [Shell integration: folder, title, notifications](#8-shell-integration)
9. [Input methods (IME)](#9-input-methods-ime)
10. [The window layer: selection, scrolling, search, drag and drop](#10-the-window-layer)
11. [Windows-only pitfalls](#11-windows-only-pitfalls)
12. [Debugging toolbox](#12-debugging-toolbox)
13. [Checklist and learning path](#13-checklist)

---

## 1. The big picture

A terminal is not one component but **four layers** stacked together. When something breaks, first decide which layer.

```mermaid
flowchart TD
    L4["[4] UI<br/>egui window: grid, selection, scroll bar, IME, tabs<br/>terminal_pane.rs"]
    L3["[3] Emulator<br/>parse sequences, keep grid, cursor, modes<br/>alacritty_terminal"]
    L2["[2] PTY<br/>PTY / ConPTY: a two-way byte pipe<br/>conpty.rs, pty_tap.rs"]
    L1["[1] Program<br/>shell, vim, Claude Code, Codex ..."]
    L4 <-- "grid, events" --> L3
    L3 <-- "bytes" --> L2
    L2 <-- "stdin / stdout" --> L1
```

- Input: key → bytes → [2] → [1]
- Output: [1] → [2] → parse → grid → screen

| Layer | Responsible for | Typical symptom |
|---|---|---|
| ① Program | Decides which sequences to send and what to ask | Program assumes a feature is "unsupported" |
| ② PTY | Makes the program believe it is on a real terminal | Output stalls, color queries never arrive |
| ③ Emulator | Turns the byte stream into screen state | Wrong colors, cursor, broken full-screen programs |
| ④ UI | Draws the state, handles the human | Seams, flicker, IME position, selection shifts |

### Terms: the grid, and drawing the grid

These two terms appear throughout the guide, so here they are up front.

**The grid**: a terminal screen is not freely laid-out text but a **table with fixed rows and columns**, each cell holding exactly one character. An 80-column by 24-row terminal has 1920 cells. Each cell records:

| Field | Example |
|---|---|
| Character | `A`, `中` |
| Foreground / background color | red / black |
| Flags | bold, italic, underline, inverse, wide character (CJK takes two cells), wrapped or not |

When a program prints `ESC[31mA` (a red A), the emulator parses these bytes and rewrites the cell under the cursor: character = `A`, foreground = red. **It draws nothing**; it only maintains this table, plus the cursor position and the current modes.

**Drawing the grid**: every frame the UI layer turns the grid into pixels on the screen:

```
1. Work out each cell's position: column x cell width, row x cell height
2. Fill the background rectangle first
3. Draw the character with the font, in the foreground color
4. Add bold, italic, underline, the cursor, the selection highlight
```

| | The grid (data) | Drawing the grid (presentation) |
|---|---|---|
| Layer | ③ Emulator | ④ UI |
| Content | "row 5, column 10 is a red A" | draw a red A at screen position (x, y) |
| Benefit | Testable alone, independent of font and window | Changing font, zoom or scheme only touches this step |

Once the two are separated, problems are easy to locate: **wrong content** (colors misjudged, cursor in the wrong place) is usually a grid problem, so check whether the sequences were parsed correctly; **wrong look** (seams in block characters) is a drawing problem.
## 2. Pseudo-terminals

**Why a PTY?** Programs such as `dir`, `vim` and `claude` first ask "is my stdout a terminal?". If yes they emit colors and interactive screens; if not they fall back to plain text. A PTY is the pipe that answers "yes", and it also carries the **window size** (`SIGWINCH` / resize events).

| | Unix (macOS, Linux) | Windows |
|---|---|---|
| Mechanism | `openpty` + the child's controlling terminal | **ConPTY** (Windows 10 1809+) |
| Bytes | Whatever the program writes | ConPTY **re-interprets** console output and converts it back to sequences |
| Character | Simple, transparent | An extra translation layer that can swallow or rewrite sequences |

Key point: **Windows ConPTY is not a transparent pipe.** This is the root of several later problems (see [section 11](#11-windows-only-pitfalls)).

We leave the PTY and its background reader/writer threads to `alacritty_terminal`, and handle only: choosing the shell, resizing, translating keys, drawing the grid.

## 3. Escape sequences

Programs control the terminal with **byte strings that contain ESC (0x1B)**, the common language of the terminal world. By prefix:

| Class | Starts with | Used for | Example |
|---|---|---|---|
| **CSI** (Control Sequence Introducer) | `ESC [` | Cursor, erase, color, modes, queries | `ESC[31m` red text; `ESC[?1000h` mouse reporting on |
| **OSC** (Operating System Command) | `ESC ]` … `BEL`/`ST` | Title, clipboard, links, colors, notifications | `ESC]0;titleBEL` |
| **SGR** (Select Graphic Rendition) | `CSI … m` | Text style (a CSI, the most common) | bold `1`, underline `4`, foreground `38;2;r;g;b` |
| **Modes** | `CSI ? n h/l` | Toggle terminal features | `?1049` alternate screen, `?2004` bracketed paste |

- **ESC** (Escape) is 0x1B, the first byte of every sequence. **ST** (String Terminator) is `ESC \`, which ends an OSC; `BEL` (0x07) can end it too.
- **SGR is a kind of CSI** (its final letter is `m`); **OSC does not control the screen but talks to the terminal window and the operating system**, hence "Operating System" in the name.
What we actually handle:

| Sequence | Function | Handled by |
|---|---|---|
| SGR 0–107, 38/48 (256 colors, true color) | Colors | alacritty_terminal |
| SGR 1 / 3 / `4:2`–`4:5` / 58 | Bold, italic, double/curly/dotted/dashed underline, underline color | Drawn by our UI layer |
| `?1000/1002/1003/1006` | Mouse reporting | `encode_mouse` |
| `?1004` | Focus reporting (`ESC[I` / `ESC[O`) | terminal.rs |
| `?2004` | Bracketed paste | alacritty_terminal |
| OSC 0 / 2 | Title | alacritty_terminal event |
| OSC 4 / 10 / 11 / 12 `?` | Color **queries** | event → answered by terminal.rs |
| OSC 8 | Hyperlinks | Stored on the cells |
| OSC 52 | Write the system clipboard | Event (write only) |
| OSC 7, OSC 9;9 | Report the current folder | `pty_tap.rs` |
| OSC 9 / 777 / 99 | Desktop notifications | `pty_tap.rs` |
| `CSI > q` (XTVERSION) | "What terminal are you?" | Replies `feditor <version>` |
| `CSI ? u` | kitty keyboard protocol query | Core replies once enabled in config |
| `CSI 14 t` | Ask the window size in pixels | Answered |

> **Lesson: sequences get cut at chunk boundaries.** Reads split bytes arbitrarily; an OSC can start in one read and finish in the next. The parser must keep state across chunks. That is why the scanner in `pty_tap.rs` exists: bytes pass through it first, then go **unchanged** to the emulator.

## 4. The emulator core

Should you write your own parser? Our choice was **no**: use `alacritty_terminal` (Alacritty's core library).

| Write your own | Use an existing core |
|---|---|
| Full control | Thousands of edge cases already proven (wrapping, wide characters, alternate screen, reflow) |
| CSI/SGR alone is a lot of tables | Missing features can be patched around it |

Division of labor:

- **Core**: parse sequences, keep the grid and modes, run the PTY.
- **Us**: OSC the core **does not handle** (7, 9;9, 9/777/99) is scanned on the side by `pty_tap`; things the core only reports as *events* (OSC 52, color queries) are picked up in `terminal.rs`; styles the core does not draw (bold, italic, underlines) are drawn in the UI layer.
- **Mind the defaults**: some core options are off by default. With `kitty_keyboard` off the core never answers the query, so programs think the terminal doesn't support it (see [section 5](#5-input)).

## 5. Input

The terminal receives *key events*; programs want *bytes*. This translation (`encode_key`) looks easy but is **the layer with the most pitfalls**.

### 5.1 The basic rules

| Key | Bytes |
|---|---|
| Printable character | UTF-8 text |
| Ctrl+letter | 0x01–0x1A (Ctrl+C = 0x03) |
| Alt+letter | `ESC` + character |
| Arrow keys | `ESC[A`…; `ESC O A` if the program enabled application cursor mode |
| Enter | `\r` |

### 5.2 Pitfalls we hit

| Problem | Cause | Fix |
|---|---|---|
| Pressing Ctrl alone sent Ctrl+C | A modifier is also a key event; the first letter of `ControlLeft` (C) was taken as a letter key | Only real letter keys become control characters |
| Ctrl+Tab reached the shell as Tab | The terminal swallowed every key | Leave Ctrl+Tab for tab switching; plain Tab still goes through |
| Shift+Enter and Enter indistinguishable | Both are `\r` in the traditional encoding; Node programs on Windows cannot even see Shift | See next section: kitty keyboard protocol |
| Ctrl+V did nothing on macOS | Swallowed as a paste shortcut, so Claude Code could not paste images | On macOS Ctrl+C/X/V go through as plain control characters; only Cmd+C/V copy and paste |
| Alt+V did nothing with an IME on | The IME swallows the text and leaves only the key event | When no text event accompanies it, send `ESC` + the character |
| Ctrl+W: close the tab or delete a word? | Conflict | Close the tab by default (asks if a program runs); a setting returns it to the shell |

### 5.3 Making Shift+Enter break the line in Claude Code

```
1. Claude Code starts and sends CSI ? u to ask the terminal
2. Default (kitty_keyboard off): no answer -> the program decides "unsupported"
3. kitty_keyboard on: answers "supported" -> the program enables the protocol
4. From then on Shift+Enter is CSI 13;2 u, which the program knows is a newline
```

- Programs that did not enable the protocol (such as the PowerShell prompt) take the old path: on Windows we send a **Win32 input mode** sequence so PSReadLine treats Shift+Enter as a line break.
- Conclusion: **what a program can do depends on whether the terminal honestly answers its queries.**

### 5.4 Mouse, focus, paste

- **Mouse reporting**: once a program asks, events are converted to **cell coordinates**. The legacy format cannot address cells beyond column 223, hence SGR (`?1006`). Holding Shift disables reporting and keeps selection. In reporting mode the wheel is sent as buttons 64/65; a full-screen program that did not ask for the mouse gets arrow keys from the wheel.
- **Focus reporting**: send `ESC[I` / `ESC[O` when the terminal gains/loses focus. Codex only notifies while *unfocused*; we never reported anything, so it never notified. This includes the window going to the background, the tab being in the background, or focus being in another pane.
- **Bracketed paste** (`ESC[200~ … ESC[201~`): newlines in pasted multi-line text are not taken as Enter by interactive programs. `feditor terminal send --paste` uses it too.

## 6. Output

The emulator gives you a **grid** (each cell: character, foreground, background, flags). The UI layer draws it every frame.

### 6.1 Colors

```
 16 colors  ← the color scheme's term_* roles (each scheme has its own set)
 256 colors ← the standard palette
 true color ← as is
 finally the "minimum contrast guard": contrast < 3:1 → keep the hue, adjust toward readable
```

- Graphic glyphs (blocks, box drawing, braille, Powerline) are **not** adjusted, or they would break.
- The default text and background must follow the scheme too.

### 6.2 Fonts

| Problem | Fix |
|---|---|
| The monospace font has no bold glyphs | Draw the character **a second time, one pixel to the right**; combines with italics |
| `⏵ ⏸` and similar symbols shown as boxes | Add Segoe UI Symbol to the font fallback |
| Terminal wants a different font from the editor | Separate `terminal_font_family`, following the editor by default |

### 6.3 Seams: pixel alignment

The Claude Code mascot is built from block elements (U+2580–259F); with cell edges on fractional pixels a dark line appeared. The fix:

- Draw block elements as **rectangles aligned to physical pixels**, not font glyphs.
- Align cell boundaries to physical pixels.
- Rule of thumb: **a terminal is a grid world; keep fractional coordinates out.**

### 6.4 The cursor

- Focused: solid, blinking about every 0.5 s, and lit at the moment you type or send a key.
- Unfocused (window in the background): a **hollow box, not blinking**. Otherwise it is easy to type into the wrong window.

## 7. Queries from programs

The part newcomers miss most: **many programs *ask* the terminal at startup, and take the conservative path when nobody answers.**

| Query | Asks | If unanswered | Our handling |
|---|---|---|---|
| `CSI ? u` | Do you support the kitty keyboard protocol? | Shift+Enter cannot break the line | Enabled and answered |
| `CSI > q` | What terminal are you? | Claude Code asks at startup and got nothing | Reply `feditor <version>` |
| OSC 10/11/12/4 `?` | Foreground, background, palette colors? | vim, bat, Codex cannot tell a dark theme from a light one | Reply with the current scheme |
| `CSI 14 t` | How many pixels is the window? | Programs showing images cannot compute a cell's size | Reply cells × pixels per cell, following window and font changes |
| `?1004h` | Wants focus reporting | Codex never notifies | See [5.4](#54-mouse-focus-paste) |

> Method: **attach real programs (Claude Code, Codex, vim, Neovim), use a [PTY recording](#12-debugging-toolbox) to see what they asked and whether it was answered.**

## 8. Shell integration

To show the "current folder" or a program title on the tab, the terminal does not know where the shell is: the shell has to tell it, or the OS has to be asked.

| Shell | How the folder is obtained |
|---|---|
| PowerShell | At startup wrap the original `prompt` with `-NoExit -EncodedCommand` (**after** the profile loads, so the user's prompt and `$?` are unaffected); every prompt sends OSC 2; the same snippet also defines a `codex` function (see "Other integration" below) |
| cmd | Put a title sequence in front of the `PROMPT` environment variable; the original prompt is unchanged |
| zsh / bash / fish (macOS, Linux) | Ask the OS: `proc_pidinfo` on macOS, `/proc/<pid>/cwd` on Linux; the user's config files are untouched |
| Git Bash, Nushell | Send OSC 7 or OSC 9;9; only folders that **exist on this computer** are accepted |
| WSL | Not supported yet; the label stays "Terminal N" |

**Tab label rules** (priority):

```
 name you gave  ·  title reported by a program (✳ Claude Code)  >  folder reported by the shell  >  default "Terminal N"
```

- The leading braille spinner (`⠂ ⠐`) was first stripped so the label would not keep jumping; later an option "Tab title: Show the spinner" (`terminal_title_spinner`, on by default, like Windows Terminal) was added, which you can turn off.
- The shell's own default title (the executable path) is not shown; titles over 32 characters are shortened.
- After a restart every terminal is a **fresh shell**, but starts in the recorded folder with the recorded shell.

**Other integration:**

- **Shell list**: Windows checks `pwsh`, `powershell`, `cmd`, `wsl`, `nu` on PATH plus common Git Bash locations; other systems use `$SHELL` and `/etc/shells`. Each terminal remembers its shell when it is created.
- **The Scoop shim trap**: Scoop's `pwsh` is a shim that launches the real PowerShell as a child. When deciding "is a program running?", it was mistaken for a user program and has to be recognized.
- **Environment**: a terminal always uses the **system's original environment**; a detected virtual environment does not change `PATH` (it confused people). Only the Run button calls the detected interpreter directly.
- **The PowerShell `codex` function** (`POWERSHELL_CWD_SCRIPT` in `terminal.rs`): by default Codex lets all windows share one background daemon, and commands inherit the environment the daemon had when it started, so `FEDITOR_TERMINAL` can belong to another terminal. Before calling the real `codex` the function adds `--no-daemon`, so Codex uses its embedded server and the commands inherit this terminal's own environment (`FEDITOR_TERMINAL` and `PATH` need no separate injection). This does **not contradict the previous point**: it only adds one command-line argument; environment variables and `PATH` are untouched. Two details matter: nothing is added when the user already passes `--no-daemon` or uses `--remote` (the two exclude each other), and nothing is defined if the user already has a `codex` function or alias. The cost is that a Codex started this way does not share the background daemon. Why, how it was verified and the alternatives: [Codex and environment variables](codex-daemon-env.en.md).
- **Notifications**: OSC 9/777/99 and BEL are all notifications. An unfocused terminal tab shows a bell; the taskbar button flashes when the window is in the background. A bell rather than ●, to avoid confusion with a file's unsaved mark.

## 9. Input methods (IME)

The IME is the part of a terminal most often overlooked, and the hardest to get right.

| Problem | Cause | Fix |
|---|---|---|
| Composition text not at the cursor | A terminal is a grid with no native text box | Draw the composition at the cursor cell and report the candidate window position |
| Long composition runs past the pane | | Wrap at the pane edge |
| Arrow keys during composition | | They move the IME caret inside the composition |
| **Composition text jumped to the bottom-left and flickered while Claude Code redrew** | On redraw the program "hides the cursor → jumps to the bottom to draw → jumps back to the input box → shows it"; the IME followed the cursor's position at that moment | While the cursor is hidden, the IME stays where the cursor was last shown; only after more than 1 s hidden (the program draws its own cursor) does it use the current position |
| Fast English typing produced capitals when Caps Lock switches the IME | In English mode Caps Lock is on; some letters bypassed the IME and the system capitalized them | When the IME has just sent English letters, a capital typed without Shift is turned back to lowercase |
| Ctrl+Enter, Shift+Enter | | Ctrl+Enter sends LF so Node programs see a newline |

> Rule of thumb: **the cursor position is not only a drawing matter; the IME, accessibility tools and candidate windows all depend on it.** A program that moves the cursor "just for redrawing" is seen by all of them.

## 10. The window layer

| Feature | Key points |
|---|---|
| **Keyboard focus** | While the terminal has focus, at the start of the frame keys, text, copy/paste and IME events are **taken out of the input** and sent to the shell, so the editor and global shortcuts never see them (Ctrl+ keys that toggle terminals are the exception). After startup, focus must be given explicitly to the pane with the blue border, otherwise "neither side accepts input" happened |
| **Selection** | A drag starts at **where the button was pressed**, not where egui decided a drag began (or the first character is often missed). When the window narrows the text reflows and programs redraw, so the cells no longer hold that text; **a resize clears the selection** |
| **Auto-scroll when dragging past the edge** | The farther from the edge the faster; continues while the mouse is still; stops on release; the selection follows |
| **Scroll bar** | Shown only when history has scrolled off; hidden for full-screen programs (alternate screen). Once, during a flood of output, following the scroll bar position every frame pulled the view up; it now follows only while you **actually drag** |
| **URLs / search** | Wrapped screen rows (`WRAPLINE` at the end) form one **logical line**, so URLs and search strings can span wraps. Only with Ctrl held is the line under the mouse scanned; search scans the whole terminal including history, and since output keeps changing it rescans every 0.4 s |
| **OSC 8 links** | Only `http`, `https`, `mailto` open; anything the system might execute, such as `file:`, never does. The tooltip shows the real address |
| **OSC 52** | Clipboard **write only**; requests to **read** the clipboard are not answered (so programs cannot peek) |
| **Dropping files** | On a terminal, dropping files pastes their paths, quoted by that shell's rules (PowerShell, cmd, bash-like differ), separated by spaces |
| **Closing** | Asks only when a program is running (the shell itself does not count); closing a pane ends its shells |

## 11. Windows-only pitfalls

### 11.1 The built-in ConPTY swallows color queries

- **Symptom**: Codex drew white-on-gray text and dark diffs even with a light scheme.
- **Cause**: Windows' built-in ConPTY does not forward OSC 10/11 queries (measured: after the query is sent nothing comes back), so programs assume dark.
- **Fix**: use the `conpty.dll` + `OpenConsole.exe` shipped with Windows Terminal.
  1. Embed both files in the exe with `include_bytes!` (still a single executable).
  2. Unpack to `%LOCALAPPDATA%\feditor\conpty\<version>\` **the first time a terminal is opened** (a file that exists and is identical is not rewritten).
  3. `SetDllDirectoryW` makes this process load from there, **without touching `PATH`**, so the shell's environment is unchanged.
  4. If any step fails, fall back to the built-in ConPTY.

### 11.2 Output stranded in the pipe

- **Symptom**: `claude --continue` printed a long conversation at once and the view stopped half-way until a key was pressed or another window clicked.
- **Cause**: output goes into an internal pipe and the reader is **woken by an event**; each read handles at most about 64 KB and leaves the rest in the pipe, while "wake me when there is more" is only registered again after a read finds the pipe **empty**. When the program stopped after its burst, nobody woke the reader.
- **Fix**: every read that returns data posts a "readable" event again, until the pipe is really empty.
- **Rule of thumb**: with event-driven reads, if you did not finish, you must **schedule yourself again**.

### 11.3 ConPTY turns sequences into console events

- Focus reporting: with PowerShell and cmd, ConPTY converts `ESC[I` / `ESC[O` into console focus events even when the program did not ask (Codex even turns `?1004` off itself). So for those two shells we send **unconditionally**; for other shells we wait for the program's request.
- Win32 input mode: PowerShell's Shift+Enter depends on this special sequence.

### 11.4 Others

- The Windows release build is a windowed program, so `--help` in a terminal printed nothing: attach to the console that started it first, and still write to the redirect when standard output is redirected.
- Git's `bash.exe` has no icon of its own; use the one from `git-bash.exe` in the same folder.
- For a Scoop shim, take the icon of the program it points to.

### 11.5 A terminal that runs as administrator

- A normal-privilege program cannot open an administrator shell directly through ConPTY; raising privileges must go through UAC, and UAC can only start a new process. The approach is to start another copy of yourself as administrator (the helper), which opens the ConPTY and the shell and relays the data back over a local socket.
- The event loop only understands `EventedPty`, and on Windows the reading and writing threads of `alacritty_terminal` are in a private module, so you implement your own (a queue plus IOCP wake-ups).
- Field note: calling `shutdown` on a duplicated socket handle does not wake another thread blocked reading the same socket, so each of the two threads has to report "I am done" itself instead of waking the other with `shutdown`.
- This is an emergency feature and is not saved in the session. For the full design and the security trade-offs see [The administrator terminal](elevated-terminal.en.md).

## 12. Debugging toolbox

A terminal problem is one where you **see the result but not the process**. Record the process first.

| Tool | Purpose |
|---|---|
| `FEDITOR_PTY_DUMP=file-prefix` | Every terminal saves its shell's **raw output** (`.bin`) and a timestamped text log (`.log`: bytes read, window size, what the program asked, what we answered, the input sent to the shell). Can be replayed and reproduced. Not enabled at all when the variable is unset |
| `examples\terminal-colors.ps1` | Color test: SGR colors, 256 colors, true color and the contrast guard (section 10) |
| `feditor terminal send -t NAME -k Enter "text"` | Send text or keys to a terminal from the command line; no manual operation, good for automated reproduction |
| `feditor terminal send --paste` | Send multi-line text as a bracketed paste; if Enter does not submit, use `--delay MS` to fix the gap between the paste and Enter (without it the gap scales with the text length) |
| `feditor terminal new NAME` | Open a new terminal from the command line (optionally sending content); no manual opening in automated tests |
| `feditor terminal send --from` / `-t id:ID`, `terminal name ID`, `terminal list` | Terminals messaging each other, replying by id, looking up a name, listing all terminals; see [Command line and single-instance communication](cli-ipc.en.md) |
| Real programs | Claude Code, Codex, vim, htop, Neovim; each triggers different sequences |

Debugging flow:

```
Reproduce -> turn on PTY recording -> see what the program asked and received
  - asked, not answered: add a reply (section 7)
  - answered, program rejects it: check the format (sequence, terminator)
  - sequence never reached the emulator: suspect ConPTY translation (section 11)
```

## 13. Checklist

### A usable terminal needs at least

- [ ] PTY creation, resize, ending the child process
- [ ] Sequence parsing across chunk boundaries (leave it to a mature core)
- [ ] 16 / 256 / true color, plus a contrast guard
- [ ] Key → bytes (Ctrl, Alt, arrows, function keys, modified Enter)
- [ ] Bracketed paste, mouse reporting, focus reporting
- [ ] Honest answers to program queries (XTVERSION, colors, kitty protocol, pixel size)
- [ ] Alternate screen (full-screen programs) and scrollback
- [ ] Wide characters (CJK), font fallback, pixel-aligned graphic glyphs
- [ ] IME composition position
- [ ] Selection, copy, paste, search, URLs
- [ ] Title, folder, notifications
- [ ] A switch that records the raw output for debugging

### Suggested learning order

| Stage | Read |
|---|---|
| 1 | Send SGR by hand with `printf '\e[31mred\e[0m'`; use `cat -v` to see which bytes a key really sends |
| 2 | XTerm Control Sequences (the authoritative reference) |
| 3 | Alacritty / `alacritty_terminal` source: how the grid and events are designed |
| 4 | The official Windows ConPTY blog posts and the Windows Terminal source |
| 5 | The kitty keyboard protocol specification (modern key encoding) |
| 6 | Attach real programs and compare with a PTY recording what they asked |

---

**Related**: [Internals](internals.en.md#how-the-terminal-is-built) | [Changelog](../CHANGELOG.en.md) | [繁體中文版](terminal-guide.md)
