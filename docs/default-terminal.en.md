# The System's Default Terminal: Design and Implementation

[繁體中文](default-terminal.md)

"System terminal → Make FEditor the system's default terminal" on the settings panel's Terminal page makes terminal programs that were started outside FEditor run in an FEditor tab. How to use it is in the [README](../README.en.md); this page covers how it works and its limits. Windows (x64) and macOS are supported.

| File | Contents |
|---|---|
| `ui/src/default_terminal.rs` | Registering with the system, restoring, querying (the registry on Windows, Launch Services on macOS) |
| `ui/src/handoff.rs` | Windows: receives the programs the system hands over (a COM server) |
| `RemotePty::from_handoff` in `ui/src/remote_pty.rs` | Windows: wraps the received pipes as a pseudo-terminal |
| `adopt_program`, `run_file_in_terminal` in `ui/src/terminal_pane.rs` | Opens the tab |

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

macOS has no "default terminal" setting. What can be set is which app is responsible for *running* a file: FEditor uses Launch Services to take the **Shell role** of the two types below. That role is separate from "editing", so other files are not affected.

| Type | Files |
|---|---|
| `com.apple.terminal.shell-script` | `.command`, `.tool` |
| `public.unix-executable` | Files with no extension and execute permission |

The previous handlers are kept in `default-terminal-backup.txt` in the settings folder and restored when you turn it off (without a record, the system's Terminal is used). If setting one of the two types fails, the other is put back as well.

**Why it asks before running**: a double-click and "Open With → FEditor" in Finder send exactly the same event, and FEditor is an editor first; someone who wants to read a file must not end up running it. `feditor file` on the command line always means edit.

"Always run, don't ask again" in that dialog, or unticking "Ask before running" in the settings panel (`default_terminal_ask = false` in `settings.conf`), makes it run right away; to edit such a file then, use Open File or `feditor file`.

Programs that ask for the Terminal app by name (`open -a Terminal`) are not affected, and `ssh://` links are not handled for now.
