**English** | [繁體中文](project-command-rules.md)

[← Back to README](../README.en.md)

# Project command rules

The [project commands](project-commands.en.md) in the "Run in terminal" list are decided by TOML rule files: for files of which language, which project file to look for, which commands to list and which tool they need. The built-in rules (Cargo, uv, poetry, virtual environments, npm) use the same format and live in [`ui/project_commands`](../ui/project_commands), so they double as examples.

## Where they go

Put them in the `project-commands` folder inside the settings folder. One `*.toml` file can hold several rules ("Rules folder" on the "File types" page of the settings panel opens it):

- Windows: `%APPDATA%\feditor\project-commands\`
- macOS: `~/Library/Application Support/feditor/project-commands/`
- Linux: `~/.config/feditor/project-commands/`

After adding or changing a file, press "Search again" in the runtime list on the status bar. If that list is not there yet (for example the first time you add a language), restart FEditor. A file with a mistake is skipped and the output panel says why.

- A file with the same name as a built-in one (`cargo`, `uv`, `poetry`, `python-venv`, `npm`) **replaces it entirely**; if the replacement has a mistake, the built-in one stays in use.
- To just turn a built-in file off, add a file with its name containing only `enabled = false`.

## Smallest example

```toml
[tools.go]
hint_windows = "scoop install go"
hint_unix = "brew install go"
version_args = ["version"]      # go has no --version

[[project]]
languages = ["Go"]
manifest = ["go.mod"]
tool = "go"

[[project.command]]
args = ["test", "./..."]
```

With a `.go` file open, a `go.mod` in a folder above and `go` installed, the list gets `go test ./...`; without `go` it only shows a notice. The full version is [`examples/project-commands/go.toml`](../examples/project-commands/go.toml).

## `[tools.name]`: a tool

The name is the name of the executable (no path, no `.exe`). The whole section is optional.

| Setting | Meaning |
|---|---|
| `dirs` | Folders to try when the tool is not on `PATH`; `~/` is the home folder |
| `hint_windows`, `hint_unix` | Install hint shown when the tool is missing |
| `version_args` | Arguments used to check that the tool runs, `["--version"]` by default. The search really runs the tool with these, so they must have no side effects |

## `[[project]]`: a kind of project

| Setting | Meaning |
|---|---|
| `languages` | Language names (required) as in the "Language" list on the status bar, such as `Python` or `JavaScript/TypeScript`; custom languages work too |
| `manifest` | Project file names to look for upwards. The nearest folder wins; the search stops at a folder with `.git` or at the home folder. Without it, the folder of the file is used. `.toml` and `.json` files are read, for other formats only their presence counts |
| `tool` | The tool the commands use |
| `when` | Conditions, see below. Without it the rule always applies |
| `cwd` | Folder to run in: `"root"` (where the project file is, the default) or `"file"` (where the current file is) |
| `auto` | `false`: never run before the user has picked a command (default `true`: for a language without an interpreter the first command is used) |
| `label` | Source name in the list heading; the project file name by default |
| `evidence` | File names also mentioned in the missing-tool notice, when they exist |
| `program_dirs` | For `program`: project folders to look for executables in. `{bin}` is the executable folder of a virtual environment (`Scripts` on Windows, `bin` elsewhere), as in `.venv/{bin}` |

## `[[project.command]]`: a command

| Setting | Meaning |
|---|---|
| `args` | The arguments, one per item |
| `program` | Run this program from `program_dirs` instead of `tool`; not listed when it does not exist |
| `file` | List the command only when the current file matches one of these patterns, such as `["test_*.py"]`. A pattern with `/` is compared with the path relative to the project folder, one without only with the file name |
| `each` | One command for every item of a list (see below) |
| `when` | Conditions |
| `extra_sep` | `true`: put `--` before the user's "extra arguments" (`cargo run` and `npm run` need it, `uv run` must not have it) |
| `id` | The identifier used to remember the choice. Generated when omitted; only needed when the command may be reworded later |

Arguments can contain:

- `{file}`: full path of the current file (the list shows only its name).
- `{item}`: the current item of `each`.
- `{name}`: what `{name}` matched in the `file` pattern, as in `examples/{name}.rs`.

Commands are not glued together as shell text; each argument is quoted on its own as needed.

## `[[project.lists.name]]`: a list

Reads names from the project for `each`. The same name can have several sections; the results are merged without duplicates. Each section has one source and may have a `when`:

| Setting | Meaning |
|---|---|
| `keys` | Every key of a table in the project file, such as `scripts`. When the value is text it is shown in the command's tooltip |
| `values` | The text at a position in the project file, such as `bin.*.name` |
| `files` | Matching files, taking the `{name}` part, such as `["src/bin/{name}.rs"]` |

Positions in the project file are separated with `.`, and `*` means every item. Names with control characters or double quotes, or starting with `-`, are not listed.

```toml
[[project.lists.scripts]]
keys = "scripts"

[[project.command]]
each = "scripts"
args = ["run", "{item}"]
```

## `when`: conditions

`when` is a list of conditions and holds when **any** of them holds; several settings inside one `{ … }` must **all** hold.

| Setting | Holds when |
|---|---|
| `exists = "uv.lock"` | The project folder contains it (`*` is allowed) |
| `key = "tool.uv"` | The project file has this position |
| `names_in = ["project.dependencies"]`, `name = "pytest"` | One of these dependency lists contains the package (versions are ignored) |
| `file_lines = ["# /// script", "# ///"]` | The current file has these lines, in this order |
| `list = "bins"`, `min`, `max` | The number of items in the list is in range (`min` is 1 by default) |
| `not = { … }` | The conditions inside do not hold |

## Security

- Rules are read only from FEditor itself and your settings folder, **never from the project folder**, so opening someone else's project adds no rules.
- The search only reads files and runs the tool once with `version_args`; a command from the project runs only when you press Run.
- A rule file decides what gets executed, so read one you got from someone else before you add it.
