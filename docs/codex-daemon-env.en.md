# Codex and environment variables: why `FEDITOR_TERMINAL` can be stale

[繁體中文](codex-daemon-env.md)

When you run Codex in a FEditor terminal, the commands Codex runs (including `!` commands) can read the `FEDITOR_TERMINAL` of **another terminal**. This page explains why, what FEditor does about it, and how to verify it. For usage see the [README](../README.en.md); for the wire protocol see [Command line and single-instance communication](cli-ipc.en.md).

> Based on the OpenAI Codex source (`openai/codex`, main branch, 2026-12-06) and hands-on checks with `codex-cli 0.173.0`. This part of Codex is still changing (the daemon's own README marks it experimental), so behaviour may change.

## Contents

1. [Summary](#1-summary)
2. [Two ways Codex runs](#2-two-ways-codex-runs)
3. [When the daemon's environment is created](#3-when-the-daemons-environment-is-created)
4. [Where a command's environment comes from](#4-where-a-commands-environment-comes-from)
5. [The fix: each thread brings its own variables](#5-the-fix-each-thread-brings-its-own-variables)
6. [What FEditor does, and what it covers](#6-what-feditor-does-and-what-it-covers)
7. [How to verify](#7-how-to-verify)
8. [Other options](#8-other-options)
9. [Limits](#9-limits)
10. [Source references](#10-source-references)

---

## 1. Summary

| | |
|---|---|
| Symptom | Commands inside Codex read the `FEDITOR_TERMINAL` of **another terminal** |
| Cause | Several Codex windows **share one background daemon**; commands run inside it and inherit the environment from the moment the daemon **was started** |
| Fix | Start `codex` with `-c shell_environment_policy.set.…` so the right values reach the daemon **per thread** |
| FEditor | PowerShell terminals predefine a `codex` function that adds these `-c` options for you |
| Fallback | When a message arrives, read `to #ID` and reply with `--as id:ID` (no environment variable involved, always correct) |

## 2. Two ways Codex runs

The Codex screen (TUI) is only a front end; the app-server is what runs the session and the commands. The TUI can attach in two ways:

```
 Embedded                               Shared daemon (LocalDaemon, the default)

 ┌─ terminal #3 ───────┐               ┌─ terminal #3 ┐   ┌─ terminal #5 ┐
 │ codex TUI           │               │ codex TUI    │   │ codex TUI    │
 │  └ app-server       │               └──────┬───────┘   └──────┬───────┘
 │    (same process)   │                      │ Unix socket      │
 │     └ commands      │                      └────────┬─────────┘
 └─────────────────────┘                      ┌────────▼─────────────────┐
 commands inherit the TUI's own env           │ background daemon        │
 → FEDITOR_TERMINAL is right                  │ (separate process)       │
                                              │  └ every window's        │
                                              │    commands run here     │
                                              └──────────────────────────┘
                                              commands inherit the env the
                                              daemon had when it started
                                              → possibly another terminal's
```

- **The default is the shared daemon**: the `daemon_auto_start` feature is on by default; the TUI connects to it (starting it if needed).
- **Back to embedded** when:
  - `--no-daemon` is on the command line, or `daemon_auto_start` is turned off;
  - the environment variable `CODEX_EXEC_SERVER_URL` is set;
  - the daemon cannot be reached or initialised (the TUI falls back by itself);
  - on Windows, the socket path exceeds 108 bytes (`CODEX_HOME` too long), or the daemon cannot be started detached from the console.

## 3. When the daemon's environment is created

**Only at the moment the daemon is started; fixed after that. Having no TUI running does not recreate it.**

| Trigger | New daemon's environment comes from |
|---|---|
| First TUI starts while no daemon exists | That TUI's environment |
| Restart from a TUI menu | The TUI that pressed restart |
| `codex app-server daemon restart` | The shell that ran the command |
| Automatic updater restart (only when the version or binary changed) | The updater process (inferred, not verified line by line) |
| Reboot, process killed, crash | Whoever starts it next |

- `daemon start` is idempotent: an existing daemon is reused and **its environment is not replaced**.
- **There is no idle shutdown**: the daemon stays alive after every TUI is closed (it is detached from the terminal: `setsid` on Unix, `DETACHED_PROCESS` plus `CREATE_BREAKAWAY_FROM_JOB` on Windows; it is started without `env_clear`, only one internal variable is removed).
- Codex's own README says so: *Shared clients use the environment inherited when the daemon started … per-client environment isolation is not provided.*

How to reproduce:

1. Terminal #3 runs `codex`: no daemon exists, so one is started with `FEDITOR_TERMINAL=3` in its environment.
2. Terminal #5 runs `codex`: it reuses the same daemon, whose environment still says `FEDITOR_TERMINAL=3`.
3. #5's `!` commands and tool commands run inside the daemon and read `3`, so `--from` names #3 as the sender.
4. Even after #3's Codex is closed the daemon lives on, and the wrong value stays.

## 4. Where a command's environment comes from

`!` commands and the shell tool the model calls both run inside the daemon's core (`core/src/tasks/user_shell.rs`). `create_env` builds the environment from **the daemon process's own environment** according to `shell_environment_policy`:

| Step | Action | Default |
|---|---|---|
| 1 | Starting set from `inherit`: `all` inherits everything, `core` keeps an allow-list, `none` starts empty | `all` |
| 2 | Default exclusion: names containing `*KEY*`, `*SECRET*`, `*TOKEN*` | **not applied** (`ignore_default_excludes` defaults to `true`) |
| 3 | Custom `exclude` | empty |
| 4 | **Apply `set`** (variables you specify, overriding inherited ones) | empty |
| 5 | If `include_only` is non-empty, keep only matches | empty |
| 6 | Write `CODEX_THREAD_ID` | always |
| Last | Remove Codex's internal credential variables (a user `set` cannot add them back) | always |

So by default nothing is filtered: `FEDITOR_*` is passed through untouched, and **only the source is wrong** (the daemon's environment, not this terminal's). Step 4, `set`, is where we can step in.

## 5. The fix: each thread brings its own variables

When the TUI opens a new thread (conversation) it also sends the `shell_environment_policy` from the command-line `-c` settings to the daemon (`ThreadStartParams.config`; resume and fork do the same). The daemon treats it as a command-line override for that thread and merges it into the configuration.

```
 codex -c shell_environment_policy.set.FEDITOR_TERMINAL='5'
   │
   ▼  TUI opens a thread: thread/start { config: { shell_environment_policy: { set: {…} } } }
 daemon: applies FEDITOR_TERMINAL=5 in step 4 of create_env for this thread only
   │
   ▼
 this thread's !commands and shell tool  →  $env:FEDITOR_TERMINAL = 5   ✔
 other threads (other terminals)         →  their own values, unaffected
```

Things to get right:

| Point | Explanation |
|---|---|
| Write the value as a TOML string `'5'` | `=5` is read as an integer and Codex fails to load the configuration: `invalid type: integer 5, expected a string` (checked) |
| Single quotes, not double | Windows PowerShell 5.1 strips double quotes from arguments passed to external programs |
| `-c` before a subcommand is fine | Checked with `exec`, `resume`, `login`, `app-server`, `--version` |
| Only affects **threads opened with these `-c`** | A Codex started without them still reads the daemon's old value |
| It must be a command-line `-c` | Only the command-line layer (SessionFlags) is forwarded; `config.toml` is shared globally and cannot hold a different id per terminal |

## 6. What FEditor does, and what it covers

When a PowerShell terminal starts (after the profile has loaded) it also defines a `codex` function (`POWERSHELL_CWD_SCRIPT` in `ui/src/terminal.rs`, next to the code that reports the current folder):

```powershell
PS> codex resume --last
# what actually runs:
#   codex -c shell_environment_policy.set.FEDITOR_TERMINAL='5' `
#         -c shell_environment_policy.set.FEDITOR_INSTANCE='default' resume --last
```

- Values may only contain letters, digits, `-` and `_` (ids and instance names always do); anything else is skipped.
- Outside a FEditor terminal (those variables are absent) it runs as before, adding nothing.
- If you already have your own function or alias called `codex`, it is left alone.
- The function finds the real `codex` with `Get-Command -CommandType Application`, so scoop and npm installs both work.

| Shell | Protected? |
|---|---|
| PowerShell 7 (`pwsh`), Windows PowerShell 5.1 | ✔ both are tested |
| PowerShell with its own `-Command` / `-File` arguments | ✘ (FEditor does not inject its start-up code, same limit as the current-folder report) |
| cmd, bash, zsh, WSL, Git Bash | ✘ not covered; rely on the `--as` fallback |

## 7. How to verify

| What | How | Result |
|---|---|---|
| Daemon side: a thread's `config` really affects `!` commands | Open two throw-away threads on the running daemon (one with `config.shell_environment_policy.set`, one without) and run `Write-Output "X=[$env:X]"` in each (`thread/shellCommand`, the path `!` uses) | The one with `config` read the value; the control was empty |
| How to write the value | `codex -c "shell_environment_policy.set.X=3" app-server --print-startup-config` versus `…='3'` | `=3` fails, `='3'` passes |
| The function | `cargo test`: starts real pwsh 7 and 5.1 with a fake `codex.cmd` first on `PATH` that prints the arguments it got | See the test `the_codex_function_passes_this_terminals_identity_to_codex` |
| Try it yourself | In a FEditor PowerShell terminal run `codex`, then type `!echo $env:FEDITOR_TERMINAL` | Must show **this** terminal's id (first leave a Codex running in another terminal to hold the daemon, so the two differ) |

The step where the TUI turns the command-line `-c` into thread settings was confirmed by reading the source (`tui/src/app_server_session/launch_overrides.rs`) and has no automated test of its own; the last row above is how you confirm it.

## 8. Other options

| Approach | Pros | Cons |
|---|---|---|
| **Per-thread `-c` (what FEditor does)** | No daemon restart, other windows untouched, keeps the benefits of the shared daemon | Must be on the command line when `codex` starts; only covers shells that have the function |
| `codex --no-daemon` | This window's environment is its own; simplest | No shared daemon (windows cannot see each other's sessions) |
| Turn off `daemon_auto_start` | Everything runs embedded | Same, and it is a global setting |
| Restart the daemon from the right terminal | The environment becomes that terminal's | Global: another terminal's Codex is wrong again; a restart interrupts running work |
| No environment variable: use `to #ID` and `--as` | Always correct, independent of Codex internals | You only learn who you are after a message arrives |

## 9. Limits

- A Codex session that is already running is not fixed; **restart `codex`**.
- Other clients of the same daemon (for example a Codex not started from FEditor) are unaffected; they should not have `FEDITOR_*` anyway.
- This works around Codex's current behaviour; if Codex later makes each client inherit its own environment, the function does no harm (the `set` value equals the inherited one).
- The fallback (`to #ID`, `--as`) stays; see [Command line and single-instance communication](cli-ipc.en.md#5-identifying-a-terminal).

## 10. Source references

Codex (`codex-rs/` in `openai/codex`):

| What | File |
|---|---|
| Shared daemon by default, start-up logic | `tui/src/startup_orchestration.rs` (`auto_start_daemon`, `start_with_features_classified`) |
| `daemon_auto_start` on by default | `features/src/lib.rs` |
| Embedded server | `tui/src/lib.rs` (`AppServerTarget::Embedded`, `InProcessAppServerClient`) |
| How the daemon is started, environment inheritance | `app-server-daemon/src/backend/pid_start.rs`, `app-server-daemon/README.md` |
| Restart decision | `app-server-daemon/src/lib.rs` (`restart_decision`) |
| Running a `!` command | `core/src/tasks/user_shell.rs` (`execute_user_shell_command`) |
| Building the environment | `protocol/src/shell_environment.rs` (`populate_env`) |
| TUI turns `-c` into thread settings | `tui/src/app_server_session/launch_overrides.rs`, `tui/src/app_server_session.rs` |
| Daemon merges thread settings | `app-server/src/config_manager.rs` (`load_with_validation`) |

FEditor:

| What | File |
|---|---|
| Setting the variables | `ui/src/terminal_pane.rs` (`FEDITOR_TERMINAL`, `FEDITOR_INSTANCE` when a terminal opens) |
| The `codex` function | `ui/src/terminal.rs` (`POWERSHELL_CWD_SCRIPT`) |
