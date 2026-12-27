# Command line and single-instance communication

[繁體中文](cli-ipc.md)

This page explains how the `feditor` command line talks to a **FEditor that is already running**: handing over files and `feditor terminal send|new|name|list` all use the same channel. For how to use them see the [README](../README.en.md); this page covers why it is designed this way, what the protocol looks like, and what the alternatives are.

## Contents

1. [Overview](#1-overview)
2. [Command-line modes](#2-command-line-modes)
3. [The protocol](#3-the-protocol)
4. [The life of one request](#4-the-life-of-one-request)
5. [Identifying a terminal: id, name, environment variable](#5-identifying-a-terminal)
6. [Instance names and testing](#6-instance-names-and-testing)
7. [The transport](#7-the-transport)
8. [Known limits](#8-known-limits)

---

## 1. Overview

```mermaid
sequenceDiagram
    participant C as feditor terminal send …<br/>(command-line process, exits right away)
    participant T as the running FEditor<br/>background threads (one per connection)
    participant U as UI thread
    C->>T: local socket, one text line
    T->>U: read → queue → wait
    U->>U: handle_send(): find or open the terminal, send
    U-->>T: result
    T-->>C: OK or ERR
```

- **Whoever takes the lock file first is the primary**: the system releases the lock when the process ends (even on a crash); the primary listens on a local socket, details in [section 7](#7-the-transport).
- **Later processes** cannot take the lock, so they connect and hand the request to the primary. Handing over files ends right away; the `terminal` subcommands wait until the primary has handled it, so that it can report errors and set the exit code.
- **The UI is never touched from a background thread**: connection threads only read and write; anything that acts on a terminal goes back to the UI thread (`handle_send` in `terminal_pane.rs`).

## 2. Command-line modes

The mode is decided by the **first argument** (`--instance` and `--port` are the exceptions: they may come before it):

| First argument | What it does | Waits for a reply | Content |
|---|---|---|---|
| a file path, `-n`, `-w` … | Open files; hand over to a running FEditor | only for `-w` | `open` lines |
| `-e PROGRAM…`, `--open-terminal` (may follow `-n`, `--cwd`) | Open a terminal tab; hand it to a running FEditor, or start one | only until it is received | `cwd` + `arg` |
| `terminal send` | Send text and keys to a terminal | yes | `send` plus content |
| `terminal new` | Open a new terminal, optionally sending content | yes, returns the name | `send` + `new` |
| `terminal name ID` | Look up a name from an id | yes, returns the name | `send` + `lookup` + `to` |
| `terminal list` | List all terminals | yes, returns the list | `send` + `list` |
| `install KIND FILE` | Put a macro, preview plugin, syntax file, color scheme or project command rules into the config folder | yes, **waits for the user to confirm in the window** (up to 2 minutes) | `install` + `body` |

Parsing lives in `ui/src/cli.rs`; it touches neither the screen nor the network, so it is unit-testable.

### Subcommands and file names

As the first word (or right after a leading `--instance` / `--port`), `terminal` is **always the subcommand**, whatever files the current folder contains. If the existence of a file changed the meaning of the same command line, a script could silently break just because some folder happens to hold a file with that name, so it is not decided that way.

| You type | Result |
|---|---|
| `feditor terminal list` | the subcommand |
| `feditor ./terminal`, `feditor -- terminal` | opens the file named `terminal` |
| `feditor send`, `feditor a.txt terminal` | both are file names (only a `terminal` in the first position is the subcommand; `send` is not reserved) |
| Opening a file from the file manager, Finder or a Linux file manager | A full path arrives (`"feditor.exe" "%1"`, an Apple Event, `%F` in the `.desktop` file), never a bare `terminal` |

Finder sends paths as an Apple Event, and the program calls `parse_target` directly, so it **never goes through command-line parsing**.

The old `--send`, `--new-terminal` and `--name-of` have been removed; typing one gives a hint such as "now feditor terminal send".

## 3. The protocol

One text line per item, ended by an empty line. The first line must be `FEDITOR2 <user name>` (open files), `FEDITOR3 <user name>` (the `send` family) or `FEDITOR4 <user name>` (`-e`, `--open-terminal`); anything else is dropped, so a web page or another user's FEditor cannot be mistaken for a request.

| Line sent by the client | Meaning |
|---|---|
| `wait` | For opening files: reply `DONE` only when the files are closed |
| `open⇥line⇥col⇥path` | A file to open (absolute path; 0 for line/column means unspecified) |
| `send⇥name` | Start a send request; the name may be empty |
| `text⇥text`, `key⇥key` | Content sent in order (`\\ \n \r \t` are escaped; text is split into lines of 4000 characters) |
| `paste` | Send the text as a bracketed paste |
| `delay⇥ms` | How long to wait between the paste and the following key (`--delay`); without this line the wait scales with the pasted text (200 ms + 1.5 ms per character, at most 8 s) |
| `to⇥id` | Choose the destination by terminal id (`-t id:ID`, takes precedence over the name); with `lookup` it is the id to look up |
| `from⇥id` | The id of the sender's terminal, to prefix the content |
| `new⇥name⇥shell⇥dir` | Open a new terminal first (all three fields may be empty) |
| `lookup` | Only look up the name of the terminal in `to`; send nothing |
| `list` | Only ask which terminals exist; send nothing |
| `install⇥kind⇥name` | Start an install request: kind is `macro`, `preview`, `syntax`, `theme` or `project`; name is the file stem (the extension comes from the kind) |
| `body⇥content` | The file content of an install, concatenated in order (`\\ \n \r \t` escaped; split every 4000 characters) |

`FEDITOR4` has only two kinds of lines: `cwd⇥FOLDER` and `arg⇥PROGRAM OR ARGUMENT` (one per line, escaped as above). It can run any program, so only the local socket understands it and the LAN connection cannot parse it. It has its own first line so that old versions drop it entirely instead of just opening a shell.

| Line sent by the server | Meaning |
|---|---|
| `OK` | Success |
| `OK⇥info` | Success with extra information: the name, when a terminal was opened or for `lookup`; for `list`, the list (one `#id⇥name⇥folder` per line) |
| `ERR⇥reason` | Failure; the reason is shown to the user as is |
| `DONE⇥exit code` | `wait` only: the files are closed, with the exit code (see "`--wait` and the exit code" below). Old versions reply a bare `DONE`, which the client reads as 0 |

**Compatibility**: the `send` family starts with `FEDITOR3`, so an old version that does not know it drops the request as stray data and the client knows the other side is too old. The newer lines (`to`, `from`, `new`, `lookup`) are ignored by old versions, but an old version **still sends the content as usual**, so the receiver must be a new version when you rely on the new features.

### `--wait` and the exit code

For programs that start an editor, wait for it to end and look at the exit code, such as `git commit`: `git config --global core.editor "feditor --wait"`.

```text
No FEditor running:
  feditor --wait FILE                        the FEditor started separately (the window)
  ├─ wins the lock file → lets it go (is not the window)
  ├─ starts feditor --instance NAME ───────▶ takes the lock, starts listening
  └─ retries the hand-over (every 100 ms, up to 15 s) ─▶ open + wait
                                              │ all tabs of the files closed
  exits (exit code) ◀──────── DONE⇥code ──────┘
```

- **Why not be the window itself**: this process has to exit when the file is closed, while the window must stay (other tabs are open); one process cannot do both. When a FEditor is already running, only the second half of the picture applies and nothing is started.
- **Detaching**: the separately started window does not inherit the standard handles, and on Windows this process first marks its own standard handles as non-inheritable. Otherwise git's pipe (or a redirected file) would be held open by the window, and the caller would never see the pipe close.
- **Start-up fails or it never connects**: this process becomes the window itself (it cannot wait for the file to close, but you can at least edit).

| Exit code | When |
|---|---|
| `0` | The files are closed: unchanged, or changed and saved (including "Save" in the close dialog) |
| `1` | Closed with unsaved changes (you chose "Don't save"); the caller (git) aborts because of it |

**How it is decided** (`ui/src/wait_files.rs`): it does not intercept every way of closing a tab (close tab, close pane, close window, the various dialogs). Each time it sees a file with unsaved changes it notes the file's state on disk (modification time and size); when the tab disappears, the same state means the changes were thrown away, and a different one means the file was saved before closing. So "Save" in the dialog (save and close in the same frame) is not mistaken for a discard.

### LAN connections (`FEDITOR4`, `PAIR`, experimental)

A second entrance (`ui/src/lan.rs`) that exists only when "Allow LAN messages" is ticked in the settings panel; it is **off by default**. How it differs from the local socket:

```mermaid
sequenceDiagram
    participant C as client
    participant S as server
    S->>C: CHALLENGE random value (32 hex characters), server id (sent right on connect)
    C->>S: FEDITOR4 client id, HMAC (hex)
    Note right of C: HMAC-SHA256(this pair's key, random value ‖ whole request)
    C->>S: the send, text, key, list, to and port lines (fields separated by Tab)
    Note right of C: same as the local send family, up to the blank line
    S-->>C: OK, OK plus info, or ERR plus reason (Tab separated)
```

| Item | How |
|---|---|
| Pairing | Unpaired machines cannot send. Each pair of machines has a key that belongs to them only, kept in the address book `lan_machines.conf` (id, name, key; **no address**); after connecting, the client looks up the key by the id the server announced in `CHALLENGE` and stops before anything is sent when there is none; the server looks up the key by the client's id and answers `ERR⇥沒有配對` when there is none |
| Authentication | The MAC is bound to the random value and the whole request, so it cannot be replayed (every connection gets a new value) and a modified body fails; compared in constant time, and a failure waits one second before replying |
| What passes | An **allow list**: only `send` (text, keys, `paste`, `delay`, `-t NAME` or a `to` id), `list`, `lookup` and `port` (the port on which the sender receives). `open`, `wait`, `install`, `uninstall`, `new` and `from` get `ERR` |
| Source | The receiver fills `SendRequest.remote` with the name settled at pairing plus the connection's source address, for example `MachineA@192.168.0.5` (with `:PORT` added when the sender's receiving port is not the default 49800); the sender cannot set it. **The prefix is added only when the sender used `--from`**: `[from MachineA@192.168.0.5 #3 to NAME #id] ` (`#3` is the sender's terminal id, so the receiver can reply); without `--from` the text goes in as is, like between local terminals. Whether to prefix is decided by the sender's `--from` alone; the receiver has no switch (the old `lan_prefix` setting is gone and is ignored if left in the settings file) |
| Terminals | While the master switch is on, all of this machine's terminals are visible and reachable (`App::handle_remote_send`); there is no per-terminal switch |
| Connection limits | Only private ranges (10/8, 172.16/12, 192.168/16), `100.64.0.0/10` (VPNs such as Tailscale), link-local and local addresses; at most 8 concurrent connections; at most 1 MB per request, 32 KB per line, 2000 lines |
| Encryption | **None.** The content is plain text on the network, so it only suits a trusted network (Tailscale is encrypted itself) |

**Pairing** (`PAIR`, no content is sent):

```mermaid
sequenceDiagram
    participant C as client
    participant S as server
    S->>C: CHALLENGE random value, server id
    C->>S: PAIR client id, client name (hex), HMAC(pairing code, random value, "pair", id, name)
    S-->>C: OK (Tab) server id, server name (hex), new key XOR keystream, HMAC(pairing code, random value, "r", …)
```

- The **pairing code** is a one-time password created only when the receiver presses "Add pairing": 20 letters and digits (about 100 bits), 5 minutes, at most 5 tries, void after one use, kept in memory only.
- **The new key never appears on the network**: it is masked (XOR) with a keystream derived by `HMAC(pairing code, random value, "k", client id)`; the reply also carries a MAC that only someone who knows the code can compute, and the client verifies it before unmasking the key, so a forged reply is useless. The code has to be long (6 digits are not enough) or captured packets could be tried offline.
- After a successful pairing each side writes the other (id, name, new key) into its own address book; a name taken by another machine gets `-2`, `-3` automatically. Pairing again with the same id overwrites (re-pairing).
- The address book is re-read for every connection, so `feditor machines remove` takes effect at once.

The clients are `feditor terminal send|list|name --host ADDRESS[:PORT]` (default port 49800, `lan::send_remote`) and `feditor pair ADDRESS --code CODE` (`lan::pair`). The `FEDITOR2` / `FEDITOR3` handshake exists only on the local socket; the LAN version ignores user names. For the design and what is not done yet see the [design proposal](lan-messaging.en.md).

## 4. The life of one request

Take `feditor terminal send --from -t Review "hello" -e`:

```
1. cli.rs        parse → SendArgs { terminal: Review, items: [hello, Enter], from: true }
2. main.rs       resolve_from: read the FEDITOR_TERMINAL variable → from_uid = 3
                 resolve_inputs: turn --stdin / --file into text
3. single_instance::send   build the protocol text, connect to the socket, wait for the reply
4. connection thread       read it as a SendRequest, queue it, wake the UI, wait (up to 8 s)
5. handle_send   a. find the name for from_uid → insert "[from Dev #3 to Review #5] " in front (built once the receiver is found)
                 b. find the destination by -t (a name, or #ID) (or open a new terminal first)
                 c. send_input: if the shell has not started yet, keep it in pending_input
6. reply         OK (or OK⇥name, ERR⇥reason) → the client prints the name or the error, sets the exit code
```

**Details of opening a terminal** (`open_terminal` / `handle_send`):

- The duplicate-name check happens before opening: `-t NAME` would be ambiguous afterwards.
- With no folder given, the **client process's current folder** is used (relative paths too), not FEditor's.
- The new terminal opens in a new pane and takes the focus, so `focus_pane(previous pane)` is called right after: the sender's input focus is not stolen. The window's Focus / Minimized commands are not sent either, the same as `terminal send`.
- When the target is an administrator terminal, the reply is `ERR` and nothing is sent (see [The administrator terminal](elevated-terminal.en.md#4-security-model)).
- When no pane has room, the reply is `ERR`, rather than only a warning on screen as when acting on the UI.

## 5. Identifying a terminal

| Way | Stable? | Unique? | Used for |
|---|---|---|---|
| Name (`-t`) | The user can rename it | Not guaranteed; duplicates possible | Typed by people |
| Default number (`-t 2`) | Reuses the lowest free number after closing | Unique at any one time | Typed by people |
| **Id (uid, `-t id:ID`)** | Assigned when opened; never reused after closing | Yes | For programs; the `--from` prefix |

**Why `id:7` and not `#7`**: in PowerShell and bash (interactive) a `#` at the start of a word begins a comment and the rest of the line is dropped, so `#7` must be quoted (`-t "#7"`; double quotes work in PowerShell, bash and cmd, single quotes do not in cmd). `id:7` has no special character in any shell and needs no quotes, so the docs and help use it; `#7` is still accepted (and the `--from` prefix still shows `#7`, which is easier for people to read). `id:` is case-insensitive; anything after `id:` that is not a number is taken as a name. `terminal name` also accepts a plain number (`terminal name 7`).

### install: a request the user must confirm

Unlike the `terminal` subcommands, `feditor install` **changes the user's config folder**, so:

- **The client reads the file; the server never reads a path**: the command-line process reads the source file (UTF-8, at most 256 KB) and sends its content; FEditor does not read any file named by the peer.
- **The UI thread checks first, then asks**: the file name must be a plain name (no path, no `..`, no reserved names) and the destination is fixed by the kind (`macros/`, `previews/`, `syntax/`, `themes/`, `project-commands/`); the content is checked with FEditor's own parsers, and a broken file is answered with `ERR` without bothering the user. Project command rules decide which programs run, so the dialog also lists all their commands and what runs automatically to detect a tool.
- **The dialog's default button is Cancel**: the window is raised, and the user may be pressing Enter at that moment, which must not install anything. Content identical to what is installed is not asked about; the answer is `OK` right away.
- **A long wait**: the reply waits up to 120 seconds (`INSTALL_WAIT_SECS`) and the client waits 10 seconds longer; one request is asked at a time, the next after the previous dialog is closed. If the window closes while waiting, the client immediately gets "closed, nothing installed".
- **A malformed request is dropped entirely**: an unknown kind, `body` before `install`, content over the limit, or a line longer than 32 KB that got truncated (no trailing newline) gets no reply and never reaches the UI.

**uninstall** takes the same road: `uninstall⇥kind⇥name` (no `body`; sending one drops the whole request). The UI thread only looks for that file inside the config folder (same name rules, regular files with the kind's extension only) and answers `ERR` if it is missing; otherwise it shows a confirmation dialog (default "Cancel", with the path and the whole content), deletes that one file only if the user agrees, and immediately reloads that kind (syntax reload, color schemes rescanned and applied, plugins reloaded, macros rescanned, project command rules reread). The remove buttons in the settings panel use the same dialog, just with no command waiting for a reply.

**Why the environment variable holds the id, not the name**: the name can be changed by double-clicking the tab, but a shell's environment variable cannot. With the id, the name is always looked up in FEditor at the time (the `--from` prefix, `terminal name`, `terminal list`), so it is right after a rename too.

FEditor sets two environment variables for every terminal it opens (`spawn_with_env` in `terminal.rs`):

| Variable | Content | Purpose |
|---|---|---|
| `FEDITOR_TERMINAL` | This terminal's uid | `--from` recognises the sender |
| `FEDITOR_INSTANCE` | The instance name of this FEditor | `feditor` commands run inside find the same FEditor |

**The prefix format is always `[from SENDER #ID to RECEIVER #ID] `**, whatever the interface language: the receiver is often a program (Claude Code), so a stable format is easier to parse, and it can reply by id. **`to` is included** because agents such as Codex run commands through a background daemon, so `FEDITOR_TERMINAL` may be stale (naming another terminal); the receiver id is decided by FEditor when it delivers the message, so it is always the terminal the receiver really is in. When replying, name the sender explicitly with `--as id:5` (the `to` id) instead of relying on the environment variable. Why it can be stale, and how PowerShell terminals correct it automatically, is covered in [Codex and environment variables](codex-daemon-env.en.md).

## 6. Instance names and testing

The channel is a **local socket** (see [section 7](#7-the-transport)). Each FEditor has one "instance name", chosen in this order:

```
 --instance NAME   >   FEDITOR_INSTANCE environment variable   >   legacy --port / FEDITOR_PORT   >   default "default"
```

- A name may use letters, digits, `-` and `_`, 1 to 32 characters (it becomes part of a file name); parsed by `parse_instance` in `cli.rs`.
- `--instance` is applied at the very start of `main` with `single_instance::set_instance` as a process-wide value; all later communication and newly opened terminals use it.
- **The old `--port PORT` and `FEDITOR_PORT` still work**: they map to `port-PORT`; the old default port 49731 maps to `default`, because terminals opened by older versions carry `FEDITOR_PORT=49731` and would otherwise not find the current window (tested).

**Running two independent FEditors side by side (for example a branch build and the release)**:

```
feditor.exe --instance dev            ← the test build, in a "world" of its own
```

A `feditor` command run inside the test build's terminal goes to the test build automatically (`FEDITOR_INSTANCE` is inherited); outside it, add `--instance dev` yourself.

## 7. The transport

**Currently: a local socket, no network port.** One code path for all three platforms (`ui/src/single_instance.rs`):

| Platform | Implementation |
|---|---|
| Linux, macOS | Unix domain socket (`UnixListener` / `UnixStream` from the standard library) |
| Windows | AF_UNIX socket (the `uds_windows` crate, same API as the standard library) |

**Where the files live**: `feditor-<user>-<instance name>.sock` (the socket) and `.lock` (the lock file), in `$XDG_RUNTIME_DIR` on Linux (readable by you only), otherwise (and on Windows and macOS) in the system temporary folder (one per user).

**Who is the primary**: decided by the lock file first.

```
1. Open the lock file, try_lock       cannot lock → a primary exists; connect to its socket and hand over
2. Locked: delete the old socket file only the lock holder touches it, so a leftover is from a crash
3. bind, listen; socket mode 0600     (Unix)
```

The system releases the lock when the process ends (even on a crash), so there are no stale locks, and there is no need to test whether a socket is a zombie by trying to connect.

**Isolation**: the socket file is in the user's own folder with mode 0600, so other users on the machine cannot connect; the `FEDITOR2 / FEDITOR3 <user name>` first line only filters out stray data from other programs and is **not authentication**.

**History**: versions before 0.14.2 used `TCP 127.0.0.1:49731`; the drawbacks were that another program could take the port and that every local user and program could connect. With a local socket there are no port clashes, and `--port` was replaced by `--instance` (the old spelling still maps onto it, see section 6).

### Why not a named pipe

Windows could use a named pipe (`\\.\pipe\feditor-<user>`), but the standard library has none, so it needs `windows-sys` by hand or the `interprocess` crate. AF_UNIX lets all three platforms share one way of writing it, so it was chosen; the cost is that it needs Windows 10 1803 or later.

### Extending this to the LAN: what to watch

The full evaluation and phases are in [Design proposal: messaging a FEditor on another machine in the LAN](lan-messaging.en.md); what follows is a summary.

The current design is **local only**: there is no network listener and no real authentication (the socket file's permissions are the isolation). To message a FEditor on another machine in the LAN, do not expose this socket; add a separate **authenticated network listener** and keep the local socket as it is:

- **Off by default, enabled explicitly by the user**: `send` can put text and Enter into a terminal, which is running commands on that machine.
- **Allow only the safe subcommands**: `send`, `list` and `name` are fine; `open` (the path is a local path), `install` and `uninstall` (they change the config folder) must be refused outright.
- **Real authentication and encryption** (a pairing code or shared key, TLS or Noise); the user-name handshake can be forged on a LAN.
- **Addressing needs the machine**: `-t MACHINE/NAME`, and the `[from SENDER #id to …]` prefix must carry the machine name too.

### A working example: repdf

[repdf](https://github.com/codemee/repdf), a PDF tool by the same author (Python + PySide6), also uses a local socket for its single instance. The code is in its `src/repdf/desktop_open.py` and `early_open.py`.

| Item | How repdf does it |
|---|---|
| **Channel** | Qt's `QLocalServer` / `QLocalSocket`: a named pipe underneath on Windows, a Unix domain socket on macOS and Linux |
| **Isolation** | `UserAccessOption`: only the same user can connect, no user-name handshake needed |
| **Name** | `io.github.codemee.repdf-<first 20 hex digits of the sha256 of the home folder path>`: different per user, so no port to pick |
| **Who is primary** | A lock file in the temporary folder (`QLockFile`). Only the lock holder may listen; the others connect, hand over and exit (retrying for up to 5 seconds) |
| **Zombie sockets** | Only after taking the lock does it call `QLocalServer.removeServer(name)` to clear the old file, then listens |
| **Protocol** | One line of UTF-8 JSON (an array of absolute paths), at most 1 MB; it checks that all are absolute before acting |
| **Fast path** | On Windows, before loading Qt, it calls the native API through ctypes (`CreateFileW` on `\\.\pipe\<name>`, `WriteFile`, `CancelIoEx` on timeout); on success it exits right away, otherwise it goes through the full startup |

**Compared with FEditor**

| | FEditor | repdf |
|---|---|---|
| Transport | Unix domain socket / AF_UNIX | Named pipe / Unix socket (wrapped by Qt) |
| Running several | `--instance NAME` | The name comes from a hash of the home folder |
| Other users on the machine | Socket file in the user's own folder, mode 0600 | System permissions |
| Who is primary | Lock file, then listen (same as repdf) | Lock file, then listen |
| Reply | Yes (`OK` / `ERR`; `terminal` waits for the result and the exit code) | None, one-way file names |

Both use a lock file and clear the old socket only after taking the lock. repdf is one-way: it sends and leaves. `terminal send` in FEditor needs two-way traffic (reporting an unknown terminal, the exit code), so after connecting it also reads a reply.

## 8. Known limits

| Limit | Reason | Workaround |
|---|---|---|
| A terminal that was already open has no `FEDITOR_TERMINAL` | The variable is only set when the shell is started | Restart that terminal |
| Terminals restored with the session | They are brand-new shells with new uids | Nothing to do: the variable uses the new uid |
| ssh and WSL may not carry the variable | Depends on how the remote side accepts environment variables | `export` it by hand on the remote side, or use `-t NAME` |
| With several FEditor windows (`-n`) only one receives commands | Only the one holding the lock file listens | Separate them with `--instance NAME` |
| The `--from` terminal is in another FEditor window | A uid is unique only inside its own process | Reported as "sender not found"; nothing is sent |
| `--wait` has no effect together with `-n` | The window opened by `-n` is this very process; no other process can end by itself when the file closes | Leave `-n` out when you want to wait for the file to close |
| The `terminal` subcommands wait for the reply for at most 8 seconds | The UI thread does not handle requests while FEditor shows a dialog | Close the dialog and retry |

---

**Related**: [What you need to know to build a terminal](terminal-guide.en.md)｜[Internals](internals.en.md)｜[README](../README.en.md)｜[繁體中文](cli-ipc.md)
