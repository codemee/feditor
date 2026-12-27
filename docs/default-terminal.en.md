# The System's Default Terminal: Design and Implementation

[繁體中文](default-terminal.md)

"System terminal → Make FEditor the system's default terminal" on the settings panel's Terminal page makes terminal programs that were started outside FEditor run in an FEditor tab. How to use it is in the [README](../README.en.md); this page covers how it works and its limits. Windows (x64), macOS and Linux are supported.

| File | Contents |
|---|---|
| `ui/src/default_terminal.rs` | Registering with the system, restoring, querying (the registry on Windows, Launch Services on macOS) |
| `ui/src/default_terminal_linux.rs` | The same for Linux: the `.desktop` file, `xdg-terminals.list` and `kdeglobals` |
| `ui/src/handoff.rs` | Windows: receives the programs the system hands over (a COM server) |
| `RemotePty::from_handoff` in `ui/src/remote_pty.rs` | Windows: wraps the received pipes as a pseudo-terminal |
| `ui/src/macos_open.rs`, `ui/src/ssh_url.rs` | macOS: receives files and `ssh://` links; checks the links |
| `adopt_program`, `run_file_in_terminal`, `connect_ssh`, `run_from_command_line` in `ui/src/terminal_pane.rs` | Opens the tab |

**The system's registration decides whether it is on**; nothing is stored in `settings.conf`. If you later pick another terminal in the system settings, FEditor does not take it back at the next start.

## 1. Windows

### 1.1 The flow

When a program needs a console, the system's `conhost.exe` looks at `HKCU\Console\%%Startup` and the work is passed along:

```mermaid
sequenceDiagram
    participant C as conhost.exe (system)
    participant O as OpenConsole.exe (from Windows Terminal)
    participant F as FEditor
    C->>O: IConsoleHandoff (class registered as DelegationConsole)
    O->>F: ITerminalHandoff3 (class registered as DelegationTerminal)
    F-->>O: the other ends of two pipes (input, output)
    F->>O: signal pipe: visible, window size
    O->>F: the program's output (VT sequences)
```

The program is already running at that point; FEditor only takes over its screen. Closing the tab closes the `signal` pipe, and OpenConsole ends the program just as if its console window had been closed.

If any step fails (FEditor was deleted, Windows Terminal was removed, the versions do not match), `conhost.exe` falls back to its own classic console window, so programs still start. Once FEditor has accepted a program there is no falling back: closing the tab or FEditor ends the program too.

If writing the registry fails partway when you turn the switch on, or it succeeds but FEditor cannot start receiving programs, the previous setting is put back and the reason is shown.

### 1.2 Registry values written (all for the current user)

| Location (`HKCU`) | Contents |
|---|---|
| `Software\Classes\CLSID\{D1935937-…}\LocalServer32` | How COM starts FEditor when it is not running (`--default-terminal-host`). Updated to the current location at every start |
| `DelegationTerminal` in `Console\%%Startup` | FEditor's class |
| `DelegationConsole` in `Console\%%Startup` | Windows Terminal's OpenConsole class |
| `Software\FEditorDefaultTerminal` | The two previous values; put back and deleted when you turn it off |

### 1.3 Why Windows Terminal is needed

- FEditor already embeds `OpenConsole.exe` (see "The bundled ConPTY" in [Internals](internals.en.md)), but that build uses the same class ID as the release version of Windows Terminal, so registering it again would interfere with the user's Windows Terminal.
- Passing handles between processes also needs the interface proxy `OpenConsoleProxy.dll`, which the ConPTY NuGet package does not include.

Windows Terminal registers both, and Windows 11 ships with it, so FEditor uses those. Turning the switch on checks that they are present and new enough for `ITerminalHandoff3`.

### 1.4 Limits

| Limit | Reason |
|---|---|
| Programs run as administrator keep their own console window | Elevated processes do not use COM classes registered by the user |
| The default terminal list in Windows Settings does not show FEditor | That list only takes packaged (MSIX) programs |
| No `FEDITOR_TERMINAL` and similar variables, and the folder is unknown | FEditor did not start the program. A shell that reports its folder still shows it |
| Not saved in the session | Restarting FEditor must not run the program again by itself |
| Closing the tab of a program that is not a shell (such as `python.exe`) asks first | The program itself is the "running program" |

## 2. macOS

### 2.1 Running files

macOS has no "default terminal" setting. What can be set is which app is responsible for *running* a file: FEditor uses Launch Services to take the **Shell role** of the two types below. That role is separate from "editing", so other files are not affected.

| Type | Files |
|---|---|
| `com.apple.terminal.shell-script` | `.command`, `.tool` |
| `public.unix-executable` | Files with no extension and execute permission |

The previous handlers are kept in `default-terminal-backup.txt` in the settings folder and restored when you turn it off (without a record, the system's Terminal is used). If setting one of these two types or `ssh://` (below) fails, the others are put back as well.

**Why it asks before running**: a double-click and "Open With → FEditor" in Finder send exactly the same event, and FEditor is an editor first; someone who wants to read a file must not end up running it. `feditor file` on the command line always means edit.

"Always run, don't ask again" in that dialog, or unticking "Ask before running" in the settings panel (`default_terminal_ask = false` in `settings.conf`), makes it run right away; to edit such a file then, use Open File or `feditor file`.

Programs that ask for the Terminal app by name (`open -a Terminal`) are not affected.

### 2.2 `ssh://` links

`Info.plist` declares support for `ssh` with the rank (`LSHandlerRank`) `None`; otherwise macOS would hand `ssh://` to FEditor once it had been started, even with the switch off. Turning the switch on makes FEditor its handler through Launch Services; backup and restore work together with the file types. A default terminal set by an older version did not cover `ssh://`, so the first start after upgrading adds it. This happens only once, and only if the handler was the system's Terminal (or not set); another app you chose is left alone.

Clicking a link first shows the host, user and port. Only after you press "Connect" does FEditor open a terminal tab and run `ssh -p PORT -- USER@HOST` in the shell. Running it in a shell keeps the reason visible when the connection fails. `ssh://` links in the Markdown preview go through the same steps and checks, on all three platforms and without this switch.

Web pages can send such links too, and a previewed document may be someone else's, so their content is treated as untrusted input:

| What it does | What it prevents |
|---|---|
| Asks every time, regardless of "Ask before running" | Connecting to an unknown host just by clicking a link |
| The host may contain only letters, digits, `.`, `_` and `-` (or be an IPv6 address), the user also `+` and `@`; anything else rejects the whole link | Shell command injection, including through settings such as `ProxyCommand %h` in `~/.ssh/config` (CVE-2023-51385) |
| Neither may start with `-` | Being taken as an ssh option, such as `-oProxyCommand=…` |
| Only the user, host and port are used; the password and path are ignored | Content smuggled in the other parts |

### 2.3 "Open in FEditor terminal" in Finder

This is not part of the switch; it is controlled by "Add to the context menu" on the settings panel's Interface page (`ui/src/shell_integration.rs`). It is `~/Library/Services/FEditor-Terminal.workflow`, which runs `feditor --open-terminal --cwd=FOLDER` for each selected folder.

## 3. Linux

### 3.1 The flow

The desktop does not hand over a running program. It runs the default terminal's command with the program after `-e`, so FEditor needs a command line for that:

```text
feditor --open-terminal [--cwd=FOLDER] [-e PROGRAM ARGS…]
```

If FEditor is already running, it opens the tab; otherwise this process opens the window. Arguments are passed on one by one, untouched and without a shell. Only when the whole command is a single string (`-e "vim a.txt"`) and there is no program by that name does it go to `/bin/sh`, as in xterm. The tab closes when the program ends. The wire format is in [Command line and single-instance communication](cli-ipc.en.md).

### 3.2 Files written (all belong to the current user)

| Location | Contents |
|---|---|
| `~/.local/share/applications/feditor-terminal.desktop` | Declares a terminal (`TerminalEmulator`, `X-TerminalArgExec=-e`). Updated to the current location at every start; thanks to `TryExec`, `xdg-terminal-exec` moves on to the next terminal if FEditor is deleted |
| `~/.local/share/xdg-terminals/feditor-terminal.desktop` | The same content. Old versions of `xdg-terminal-exec` (the Ubuntu 24.04 repository has one from 2023) look only here |
| `~/.config/xdg-terminals.list` | Puts the file above on the first line; existing entries stay behind it |
| `~/.config/<desktop>-xdg-terminals.list` | The same, only if the file already exists (it overrides the general one) |
| `[General]` in `~/.config/kdeglobals` | Only on KDE: `TerminalApplication` and `TerminalService` |
| `default-terminal-backup.txt` in the settings folder | KDE's previous two values, restored and deleted when you turn it off |

`feditor-terminal.desktop` is separate from the editor's `feditor.desktop` and exists only while the setting is on: when no terminal has been chosen, `xdg-terminal-exec` picks one by itself, and it should not pick FEditor just because it is installed.

Turning it off removes only what FEditor wrote. If you later pick another terminal, FEditor is no longer first; it does not take the setting back at the next start, and turning it off leaves your choice alone.

### 3.3 Differences between desktops

| Desktop | What happens |
|---|---|
| Desktops with `xdg-terminal-exec` (included since Ubuntu 25.04) | Ctrl+Alt+T (Ubuntu) and `Terminal=true` programs use FEditor. This is a [proposed specification](https://github.com/Vladimir-csp/xdg-terminal-exec) |
| Desktops without `xdg-terminal-exec` | There is no common setting to write; ticking the box asks you to install it first |
| Ctrl+Alt+T on Ubuntu 24.10 and earlier | Follows the system's `x-terminal-emulator`, which only an administrator can change, so FEditor does not change it by itself. The commands are below |
| KDE | Uses its own "Default Applications" setting. Ctrl+Alt+T is a shortcut registered by Konsole itself; change it under "Shortcuts" in System Settings |

Started under the name `x-terminal-emulator`, FEditor opens a terminal, so it can be registered directly:

```bash
sudo update-alternatives --install /usr/bin/x-terminal-emulator x-terminal-emulator /path/to/feditor 60
sudo update-alternatives --set x-terminal-emulator /path/to/feditor
# To undo
sudo update-alternatives --remove x-terminal-emulator /path/to/feditor
```

### 3.4 Limits

- Programs that ask for a particular terminal by name (such as a file manager's own "Open in Terminal") are not affected.
- When an open FEditor takes the program, it runs with that FEditor's environment variables, not the caller's; the folder is the caller's.
- Programs run with `-e` are not saved in the session; `--open-terminal` opens an ordinary terminal, which is.
