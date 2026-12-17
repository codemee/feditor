# The Administrator Terminal: Design and Implementation

[繁體中文](elevated-terminal.md)

Hold Ctrl and click "New terminal" to open a terminal whose shell runs **as administrator** (Windows only). It is meant for **emergencies**: open one when you briefly need full privileges (changing system settings, installing a service, reading or writing a protected folder), and close it when you are done. That is why it is deliberately not a routine feature: it is not saved in the session, it does not come back after a restart, and there is no "open as administrator by default".

![Left: an administrator terminal; right: a normal terminal. The same `net session` shows an empty list as administrator and is denied as a normal user](images/elevated-terminal.png)

How to use it is in [the Terminal section of the README](../README.en.md#terminal); this page covers why it is built this way, how, and what was and was not done about security.

## 1. Why it cannot just be started directly

| Fact | Consequence |
|---|---|
| The shell is a child of the ConPTY that FEditor creates and inherits FEditor's privileges | FEditor runs as a normal user, so the shell would too |
| Windows does not let a normal-privilege process create an administrator child through ConPTY | Raising privileges must go through UAC |
| UAC can only **start a new process**; it cannot upgrade a shell that already exists | The new process and FEditor have to pass data to each other themselves |

So FEditor starts another copy of itself as administrator (the helper). The helper opens the ConPTY and the shell on its side and relays input and output to FEditor's terminal pane.

## 2. The big picture

```
 FEditor (normal)                                  helper (administrator)
 +----------------------------+                    +----------------------------+
 | terminal pane (Terminal)   |  1. runas + UAC    | feditor.exe                |
 |   RemotePty                | -----------------> |   --elevated-host          |
 |     reader / writer threads|                    |   ConPTY + shell (in a Job)|
 |                            |  2. connect, Hello |                            |
 |                            | <----------------- |                            |
 |                            |  3. Spawn          |                            |
 |                            | -----------------> |                            |
 |                            |  4. Started(pid)   |                            |
 |                            | <----------------- |                            |
 |                            |  Input / Resize    |                            |
 |                            | -----------------> |                            |
 |                            |  Output / Exited   |                            |
 |                            | <----------------- |                            |
 +----------------------------+  (local socket)    +----------------------------+
```

| Step | Who | What |
|---|---|---|
| 1 | FEditor | Opens a local socket in the temp folder (the file name carries a random one-time code) and starts `feditor.exe --elevated-host <socket> <code>` with the `runas` verb of `ShellExecuteExW`; Windows shows UAC |
| 2 | helper | Connects back to the socket and sends `Hello(code)` |
| 3 | FEditor | Checks the code and sends `Spawn` (the shell to run, folder, environment, size) |
| 4 | helper | Opens the ConPTY and the shell, reports `Started(pid)`, then relays input and output unchanged |
| End | either side | When the shell exits the helper sends `Exited(code)` and quits; when FEditor closes the terminal or the connection drops, the helper quits and the shell is killed with it |

Waiting for UAC happens on a background thread while the pane shows an explanation, so nothing freezes. If the user presses "No", the helper exits before connecting, or more than 2 minutes pass, the reason is shown.

## 3. Components

| File | Role |
|---|---|
| `ui/src/elevated_proto.rs` | The wire format (frames, messages, the one-time code). No platform-specific code, so it is unit-testable |
| `ui/src/elevated_host.rs` | The helper: connects back to the socket, opens the ConPTY and shell, relays data; the shell lives in a Job object |
| `ui/src/remote_pty.rs` | The FEditor side: `RemotePty` implements `alacritty_terminal`'s `EventedPty`, so the event loop treats the helper as an ordinary pseudo-terminal |
| `ui/src/elevate.rs` | Asking the user for permission: opens the socket, `runas`, waits for the connection, handles timeout and cancel |
| `ui/src/terminal.rs` | `prepare_shell` (shared by normal and administrator terminals), `Terminal::spawn_elevated` |
| `ui/src/terminal_pane.rs` | `step_elevated` (advances one step per frame), `admin_accent` (the accent color), the frame |
| `ui/src/pane_ops.rs`, `ui/src/icons.rs` | The tab's accent color and the shield icon (`Icon::Shield`) |
| `ui/src/tabs.rs` | Skips administrator terminals when recording the session |

### The wire format

Each message is one frame: `type (1 byte) | length (4 bytes, little-endian) | payload`, with a payload limit of 1 MiB; anything over the limit, an unknown type or a mismatched length is an error.

| Message | Direction | Contents |
|---|---|---|
| `Hello` | helper → FEditor | The 16-byte one-time code |
| `Spawn` | FEditor → helper | Program, arguments, start folder, environment, size |
| `Started` | helper → FEditor | The shell's process id (FEditor uses it to see whether something is running under it) |
| `Failed` | helper → FEditor | Why the shell could not start |
| `Input` / `Resize` | FEditor → helper | What the user typed, the window size |
| `Output` | helper → FEditor | Shell output (escape sequences included, relayed unchanged) |
| `Exited` | helper → FEditor | The exit code |

### Why `EventedPty` is written by hand

The event loop only understands `EventedPty`. `alacritty_terminal` keeps the part that reads and writes on another thread and wakes the event loop when data arrives in a private `blocking` module that cannot be borrowed, so the same approach is implemented here:

- **Output**: a reader thread puts what arrives on the socket into a queue and wakes the event loop through `polling`'s IOCP extension (`CompletionPacket`). "No data right now" is reported as 0 bytes, not as an error.
- **Back-pressure**: past 1 MiB in the queue it stops reading the socket, so a program flooding output cannot use unlimited memory.
- **Input**: a writer thread sends input and resizes in order and always accepts immediately, so the event loop is never blocked.
- **Exit**: if the shell ended before the event loop registered, the notification is sent at registration.

## 4. Security model

| Threat | What is done |
|---|---|
| The helper becoming an "administrator backdoor anyone can send commands to" | The helper **connects out exactly once** and listens for nothing; what it runs is decided entirely by the FEditor that created it |
| Another program pretending to be the helper | The first message must carry the one-time code; FEditor compares it in constant time (it does not get faster or slower depending on which byte differs) and refuses a mismatch |
| An unattended administrator process | The shell lives in a Job object set to "kill everything when the Job closes"; when the helper exits or the connection drops, the shell and the programs it started end with it |
| Silent privilege escalation | Every administrator terminal shows UAC once, and opens only after the user presses "Yes" |
| Garbage data | Frame length is capped; unknown types and malformed data drop the connection without guessing |
| An elevated terminal forgotten in the background | The tab carries a shield, an accent-colored label and an accent-colored frame around the whole pane, and its name gets "(Admin)" |

### What is not defended against (known gaps)

- **Other programs of the same user**: the one-time code is in the socket's file name, which other programs of the same account can see. They could connect before the real helper and **impersonate** it, making the administrator terminal show content they forged; this does not give them administrator rights (the real helper accepts no commands). Possible hardening: put the socket in a folder only the user can enter, and confirm with `SIO_AF_UNIX_GETPEERPID` that the connecting process is the one just started.
- **Programs that can inject into FEditor**: a program that can drive FEditor can send input to the administrator terminal. This is the price of operating an administrator shell from a normal-privilege window.
- **UAC asking for another administrator's name and password**: the helper then runs as a different user and cannot reach the original user's temp folder, so a timeout or connection error is shown. Not tested.

## 5. Limits

| Item | Details |
|---|---|
| Windows only | Elsewhere, Ctrl+click is just a normal new terminal |
| Not recorded, not restored | Emergency use: an administrator terminal is not part of the session, does not appear after restarting FEditor, and does not come back as a normal-privilege terminal |
| The `feditor` command cannot open files that need administrator rights | `feditor file` inside an administrator terminal hands the path to the normal-privilege FEditor, which does the reading and writing, so files only an administrator can read or write fail (access denied). To edit such files, open a separate FEditor as administrator with `--instance admin` |
| UAC timeout | After 2 minutes without an answer it gives up and ends the helper |

## 6. Tests

| Scope | How |
|---|---|
| Wire format | `cargo test -p feditor elevated_proto` |
| The helper (without elevated rights; checks how data flows) | `cargo test -p feditor elevated_host` |
| The FEditor side running a shell over the helper connection, exit and cleanup | `cargo test -p feditor elevated_terminal_tests` |
| The session skipping administrator terminals | `cargo test -p feditor administrator_terminals` |
| Really running as administrator | By hand: open the new build with `--instance test`, Ctrl+click "New terminal", and type `net session` inside (an administrator sees "There are no entries in the list.", a normal user "Access is denied.") |

In the automated tests the helper is another thread of the same process and is not elevated; UAC and administrator rights can only be verified by hand.

## 7. Possible next steps

- Verify the connecting process with `SIO_AF_UNIX_GETPEERPID`, closing the "same user impersonates the helper" gap.
- Let the `feditor` command inside an administrator terminal hand over to an administrator FEditor instance automatically.
- Have the helper read and write files on the editor's behalf, so a normal-privilege editor can save files only an administrator can write (a lot of work, not planned).
