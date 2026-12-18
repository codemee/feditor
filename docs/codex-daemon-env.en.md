# Codex and environment variables: why `FEDITOR_TERMINAL` can be stale

[繁體中文](codex-daemon-env.md)

When you run Codex in a FEditor terminal, the commands Codex runs (including `!` commands) can read the `FEDITOR_TERMINAL` of **another terminal** (`PATH` has the same risk). This page explains why, what FEditor does about it, and how to verify it. For usage see the [README](../README.en.md); for the wire protocol see [Command line and single-instance communication](cli-ipc.en.md).

> Based on the OpenAI Codex source (`openai/codex`, tag `rust-v0.173.0`) and hands-on checks with `codex-cli 0.173.0`. This part of Codex is still changing (the daemon's own README marks it experimental), so behaviour may change.

## Contents

1. [Summary](#1-summary)
2. [Two ways Codex runs](#2-two-ways-codex-runs)
3. [When the daemon's environment is created](#3-when-the-daemons-environment-is-created)
4. [Where a command's environment comes from](#4-where-a-commands-environment-comes-from)
5. [What FEditor does: `--no-daemon`](#5-what-feditor-does---no-daemon)
6. [The old way: `-c` injection, and why it was redundant](#6-the-old-way--c-injection-and-why-it-was-redundant)
7. [How to verify](#7-how-to-verify)
8. [Other options](#8-other-options)
9. [Limits](#9-limits)
10. [Source references](#10-source-references)

---

## 1. Summary

| | |
|---|---|
| Symptom | A command run by Codex reads the `FEDITOR_TERMINAL` of **another terminal** |
| Cause | Several Codex windows **share one background daemon**; commands run inside it and inherit the environment the daemon had **when it started** |
| Fix | Make Codex use its **embedded server**: commands then inherit this terminal's own environment |
| FEditor | PowerShell terminals predefine a `codex` function that adds `--no-daemon` for you |
| Cost | A Codex started from a FEditor terminal does not share the daemon (windows cannot see each other's sessions) |
| Fallback | Read `to #ID` in a message and reply with `--as id:ID` (no environment variable at all; always works) |

## 2. Two ways Codex runs

The Codex screen (TUI) is only a front end; the app-server runs the session and the commands. The TUI can connect in two ways:

**Embedded**: every window brings its own app-server.

```mermaid
flowchart TD
    T3["terminal #3"] --> P3["codex TUI + app-server (one process)"]
    P3 --> E3["commands inherit #3's own environment<br/>FEDITOR_TERMINAL is right"]
    T5["terminal #5"] --> P5["codex TUI + app-server (one process)"]
    P5 --> E5["commands inherit #5's own environment<br/>FEDITOR_TERMINAL is right"]
```

**Shared daemon (LocalDaemon, the default)**: all windows connect to one background process.

```mermaid
flowchart TD
    T3["terminal #3<br/>codex TUI"] -- "Unix socket" --> D["background daemon (separate process)<br/>every window's commands run here<br/>and inherit the environment from daemon start<br/>→ may belong to another terminal"]
    T5["terminal #5<br/>codex TUI"] -- "Unix socket" --> D
```

- **Shared daemon is the default**: the feature `daemon_auto_start` is on by default; the TUI connects at start-up (and starts one if there is none).
- **Falls back to embedded** when:
  - `--no-daemon` is on the command line, or `daemon_auto_start` is turned off;
  - the command line has a **`-c` that affects configuration** (only `features.<name>=true|false`, `tui.fullscreen_transcript` and `suppress_unstable_features_warning` do not count; any other `-c` rules the daemon out, and the screen shows the warning *Running without the shared background server: command-line configuration overrides … requires embedded mode*);
  - `--oss`, `--profile` or `--strict-config` is given;
  - the environment variable `CODEX_EXEC_SERVER_URL` is set;
  - the daemon cannot be reached or fails to initialise (the TUI switches to embedded by itself);
  - on Windows: it is started elevated, the socket path is longer than 108 bytes (a long `CODEX_HOME`), or the daemon cannot be started detached from the console.

## 3. When the daemon's environment is created

**Only at the moment the daemon is started; fixed afterwards. It is not rebuilt when no TUI is running.**

| Trigger | The new daemon's environment comes from |
|---|---|
| The first TUI starts when there is no daemon | That TUI's environment |
| Restart chosen in a TUI menu | The TUI that chose it |
| `codex app-server daemon restart` | The shell that ran the command |
| Automatic restart by the updater (only when the version or executable changed) | The updater process (inferred, not verified line by line) |
| Reboot, process killed, crash | Whoever starts it next |

- `daemon start` is idempotent: an existing daemon is reused and its **environment is not replaced**.
- **There is no idle shutdown**: after every TUI is closed the daemon is still alive (it is detached from the terminal: `setsid` on Unix, `DETACHED_PROCESS` plus `CREATE_BREAKAWAY_FROM_JOB` on Windows; it starts without `env_clear`, removing only one internal variable).
- Codex's own README says so too: *Shared clients use the environment inherited when the daemon started … per-client environment isolation is not provided.*

How it goes wrong:

1. Terminal #3 runs `codex`: there is no daemon, so one is started with `FEDITOR_TERMINAL=3` in its environment.
2. Terminal #5 runs `codex`: it reuses the daemon, whose environment still says `FEDITOR_TERMINAL=3`.
3. #5's `!` commands and tool commands run in the daemon and read `3`, so `--from` names #3 as the sender.
4. Even after #3's Codex is closed the daemon stays and the wrong value stays with it.

## 4. Where a command's environment comes from

`!` commands and the shell tool the model calls run inside the app-server's core (`core/src/tasks/user_shell.rs`). `create_env` builds the environment from **the app-server process's own environment** according to `shell_environment_policy`:

| Step | Action | Default |
|---|---|---|
| 1 | `inherit` picks the starting point: `all` keeps everything, `core` a whitelist, `none` nothing | `all` |
| 2 | Default excludes: names containing `*KEY*`, `*SECRET*`, `*TOKEN*` | **not applied** (`ignore_default_excludes` defaults to `true`) |
| 3 | Custom `exclude` | empty |
| 4 | Apply `set` (variables you specify, overriding inherited ones) | empty |
| 5 | If `include_only` is non-empty, keep only matches | empty |
| 6 | Write `CODEX_THREAD_ID` | always |
| Last | Remove Codex-internal credential variables (a user's `set` cannot add them back) | always |

By default nothing is filtered: `FEDITOR_*` and `PATH` pass through unchanged and **only the source is wrong**. With the shared daemon the source is the daemon's environment; embedded, it is the `codex` process's own environment, i.e. this terminal's. `inherit = all` is already the default and changing it does not change the source, so it is not a fix.

## 5. What FEditor does: `--no-daemon`

When a PowerShell terminal starts (after the profile has loaded) it also defines a `codex` function (`POWERSHELL_CWD_SCRIPT` in `ui/src/terminal.rs`, next to the code that reports the current folder):

```powershell
PS> codex resume --last
# what actually runs:
#   codex --no-daemon resume --last
```

- Commands of the embedded server inherit this terminal's environment, so `FEDITOR_TERMINAL`, `FEDITOR_INSTANCE` and `PATH` are this terminal's own; nothing needs to be injected one by one.
- If you already passed `--no-daemon`, or use `--remote` (the two exclude each other), nothing is added.
- If you already have a function or alias called `codex`, it is not overwritten.
- The function uses `Get-Command -CommandType Application` to find the real `codex`, so scoop and npm installs both work.
- `--no-daemon` in front of a subcommand is fine: `exec`, `login` and `--version` were checked and accept it.

| Shell | Protected? |
|---|---|
| PowerShell 7 (`pwsh`), Windows PowerShell 5.1 | ✔ both are tested |
| PowerShell started with your own `-Command`, `-File`, … | ✘ (FEditor does not insert its start-up code; same limit as reporting the current folder) |
| cmd, bash, zsh, WSL, Git Bash | ✘ no; rely on the `--as` fallback, or add `--no-daemon` yourself |

## 6. The old way: `-c` injection, and why it was redundant

Earlier versions made the function add `-c shell_environment_policy.set.FEDITOR_TERMINAL='ID'` (and the same for `FEDITOR_INSTANCE`), on the idea that "every thread hands the setting to the shared daemon, so the benefits of the shared daemon are kept". That idea **does not hold for `codex-cli 0.173.0`**:

- Such a `-c` is not on the "does not affect the daemon" whitelist (see section 2), so the TUI switches to the embedded server and never connects to a shared daemon at all.
- Hands-on checks agree: with three FEditor Codex windows open, each `codex` has its own `node_repl` and `codex-code-mode-host` child processes and there is no separate daemon process; `where.exe feditor` showed a different `PATH` order in each.
- So the variables were right because of the switch to embedded; the values passed with `-c` were redundant, and a long value such as `PATH` does not belong on a command line anyway.

The earlier investigation (opening two throw-away threads directly on a daemon; the one with `config` read the value, the control was empty) only proved that the daemon accepts per-thread settings. It did not go through the TUI's start-up path, so it missed that the TUI skips the daemon because of `-c`.

Why `--no-daemon` is better: the intent is explicit, it does not rely on the internal detail that "`-c` happens to trigger embedded", and there is no TOML quoting or PowerShell 5.1 double-quote problem to handle.

## 7. How to verify

| What | How | Result |
|---|---|---|
| The function's behaviour | `cargo test`: opens real pwsh 7 and 5.1 with a fake `codex.cmd` at the front of `PATH` printing the arguments it got | See the test `the_codex_function_runs_codex_without_the_shared_daemon` |
| Subcommands accept `--no-daemon` | `codex --no-daemon exec --help`, `login --help`, `--version` | All fine |
| No shared daemon | Run `codex` in several FEditor terminals and look at the process tree | Each `codex` has its own children; there is no separate app-server daemon process |
| Try it yourself | In two FEditor terminals type `codex`, then `!echo $env:FEDITOR_TERMINAL` | Each shows **its own** id |

## 8. Other options

| Approach | Pros | Cons |
|---|---|---|
| **`codex --no-daemon` (used by FEditor)** | Explicit; environment variables and `PATH` are this terminal's own | No shared daemon (windows cannot see each other's sessions); must be given when starting `codex`, so only shells with the function are covered |
| `-c shell_environment_policy.set.…` (the old way) | Looks like it keeps the daemon | Actually triggers embedded, i.e. `--no-daemon` but more fragile (section 6) |
| `inherit = all` / `core` / `none` | — | `all` is already the default; `core` and `none` make you supply a whole environment; none of them change the source, so no fix |
| Turn off `daemon_auto_start` | Everything becomes embedded | Global setting that affects every Codex use |
| Restart the daemon in the right terminal | Its environment becomes that terminal's | Global: other terminals' Codex is wrong again; a restart interrupts running work |
| No environment variable; use `to #ID` and `--as` | Always right, independent of Codex internals | You only know who you are after a message arrives |

## 9. Limits

- A Codex session that is already running is not fixed; **restart `codex`**.
- A Codex started from a FEditor terminal no longer shares the daemon; to share it you would call the real `codex` yourself (for example `& (Get-Command codex -CommandType Application).Source`), and then the variables may belong to another terminal.
- Codex clients not started from FEditor (other clients of a shared daemon) are unaffected; they should not have `FEDITOR_*` anyway.
- This works around Codex's current behaviour; if Codex later lets every client inherit its own environment, the function will not cause problems.
- The fallback (`to #ID`, `--as`) stays; see [Command line and single-instance communication](cli-ipc.en.md#5-identifying-a-terminal).

## 10. Source references

Codex source (`codex-rs/` in `openai/codex`, `rust-v0.173.0`):

| What | File |
|---|---|
| Shared daemon by default, start-up logic | `tui/src/startup_orchestration.rs` (`auto_start_daemon`, `daemon_exclusion`) |
| Which `-c` rule out the daemon | `tui/src/daemon_startup.rs` (`exclusion`, `config_exclusion`) |
| Handling of `--no-daemon` and `--remote` | `cli/src/main.rs` |
| `daemon_auto_start` on by default | `features/src/lib.rs` |
| Embedded server | `tui/src/lib.rs` (`AppServerTarget::Embedded`) |
| How the daemon starts and its environment | `app-server-daemon/src/backend/pid_start.rs`, `app-server-daemon/README.md` |
| Running `!` commands | `core/src/tasks/user_shell.rs` (`execute_user_shell_command`) |
| Building the environment | `protocol/src/shell_environment.rs` (`populate_env`) |

FEditor:

| What | File |
|---|---|
| Setting the variables and `PATH` | `ui/src/terminal_pane.rs` (`FEDITOR_TERMINAL`, `FEDITOR_INSTANCE`, `PATH` when a terminal opens) |
| The `codex` function | `ui/src/terminal.rs` (`POWERSHELL_CWD_SCRIPT`) |
