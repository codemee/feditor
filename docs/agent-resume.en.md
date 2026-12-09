**English** | [繁體中文](agent-resume.md)

# AI agent resume

When FEditor closes, an AI agent (Claude Code, Codex…) still running in a terminal is remembered; the next time FEditor starts, its "resume the last conversation" command runs automatically in the restored terminal.

## How it works

```text
On close (and whenever the session is saved)     On the next start
┌─────────────────────────────────────┐      ┌───────────────────────────────────────┐
│ For every terminal:                  │      │ Restore the terminal (same folder,     │
│  which processes run under the shell?│      │ same shell)                            │
│  does a command line match the table?│ ───▶ │        ↓                               │
│  yes → record its id in session.conf │      │ session.conf has agent = id?           │
└─────────────────────────────────────┘      │        ↓                               │
                                             │ send the resume command from the table │
                                             └───────────────────────────────────────┘
```

| Item | Notes |
|---|---|
| Switch | Settings → Terminal → "AI Agent → Resume the conversation on restart", on by default (`agent_resume` in `settings.conf`) |
| Built-in agents | `claude` (`claude --continue`), `codex` (`codex resume --last`), `gemini` (`gemini --resume`, **not verified on a real machine yet**) |
| Table | `agents.conf` in the config folder; the "Agent table…" button in Settings opens it (a template is created if missing) |
| What is resumed | The **most recent** conversation in that folder; two agent terminals in the same folder both resume the latest one |
| Not restored | Earlier output on screen, a tool run that was in progress |

## Table format

`agents.conf` has one entry per line, fields separated by Tabs; lines starting with `#` are comments:

```text
# id<Tab>program names<Tab>resume command
claude<Tab>claude|claude-code<Tab>claude --continue
mytool<Tab>mytool|my-tool<Tab>mytool --last
```

- **id**: the name recorded in `session.conf`; the same id as a built-in one replaces it.
- **program names**: several separated by `|`, case-insensitive.
- **resume command**: sent to the shell as typed, followed by Enter; **leave it empty to disable** a built-in agent.
- **Restart FEditor** after editing for the change to take effect.

## How an agent is recognized

All descendants of the terminal's shell (up to 8 levels) are checked:

| Process | What is compared | Example |
|---|---|---|
| An ordinary program | The program file name (without `.exe`, `.cmd`…), the whole name must match | `claude.exe` ✔, `claudette.exe` ✘ |
| `node`, `bun`, `deno`, `python`, `npx`… | The script it runs: the package name under `node_modules` (with its `@scope/`), otherwise the file's own name | `node …\@openai\codex\bin\codex.js` ✔, `python C:\proj\claude\a.py` ✘ |

How the command line is obtained:

| Platform | Method |
|---|---|
| Windows | `NtQueryInformationProcess` (`ProcessCommandLineInformation`), only your own processes are readable; falls back to the program file name |
| macOS, Linux | `ps -A -o pid=,ppid=,args=` |

## Session file

After a terminal's `terminal =` line, a running agent adds a separate `agent = id` line:

```text
terminal = 0<Tab>1<Tab><Tab>C:\proj\tubetran<Tab>
agent = claude
```

It is a separate line for compatibility: an older FEditor does not know the `agent` key and simply skips it, leaving the shell field alone.

## Implementation notes

- Detection lives in `ui/src/agent_resume.rs`, called by `Terminal::running_agent` each time the session is saved.
- A terminal that was just restored and sent its resume command is treated as still running its agent for 30 seconds even if it cannot be detected yet (the agent is still starting, or the terminal tab has not been shown), so a save in that window does not lose the record.
- If the id is not in the table on restore (deleted or disabled by the user) it is skipped silently.
- The table is read once, the first time it is needed.
- The resume command comes only from the built-in table or the user's own `agents.conf`; the original command line is never replayed.

## Known limits

- Several agents in the same folder cannot be told apart (the first version only does "most recent", it does not record a session id).
- After a forced kill or a crash, only the state of the last session save can be restored.
- An agent running in another environment such as WSL is invisible to Windows and cannot be detected.
