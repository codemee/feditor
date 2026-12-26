**English** | [繁體中文](project-command-rules.md)

[← Back to README](../README.en.md)

# Project command rules

The [project commands](project-commands.en.md) in the "Run in terminal" list are decided by TOML rule files: for files of which language, which project file to look for, which commands to list and which tool they need. The built-in rules (Cargo, uv, poetry, virtual environments, npm) use the same format and live in [`ui/project_commands`](../ui/project_commands), so they double as examples.

## Where they go

Install them with `feditor install project` (FEditor must be running; once you confirm in its window they take effect **immediately**, no restart):

```
feditor install project go.toml
feditor uninstall project go
```

The confirmation dialog lists the commands the rules run and what runs automatically to detect a tool. A file with a mistake is not installed, and you are told the line and the reason.

The files live in the `project-commands` folder inside the settings folder; you can also put them there yourself. One `*.toml` file can hold several rules ("Rules folder" on the "File types" page of the settings panel opens it):

- Windows: `%APPDATA%\feditor\project-commands\`
- macOS: `~/Library/Application Support/feditor/project-commands/`
- Linux: `~/.config/feditor/project-commands/`

After adding or changing a file by hand, press "Search again" in the runtime list on the status bar. If that list is not there yet (for example the first time you add a language), restart FEditor. A file with a mistake is skipped and the output panel says why.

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

## Worked examples: how commands are found

### FEditor itself (Rust)

Opening `ui/src/main.rs` lists `cargo run`, `cargo test` and `cargo build`.

1. **Pick the rules by language**: a `.rs` file is Rust, so the built-in [`cargo.toml`](../ui/project_commands/cargo.toml) applies.
2. **Look upwards for the project file**: the rule says `manifest = ["Cargo.toml"]`. There is none in `ui/src/`, but there is one in `ui/`, so the search stops there. The project root has one too, but the nearest wins, so the commands run in `ui/`.
3. **Build the list**: the rule's `bins` list collects every executable. Here there is only `src/main.rs`, named after `package.name`, which gives one item: `feditor`.
4. **Filter the commands with conditions**: there is exactly one executable, so the first condition below holds and `cargo run` is listed. With two or more and no `default-run`, each executable gets its own `cargo run --bin name` instead. `cargo test` and `cargo build` have no conditions and are always listed.

   ```toml
   [[project.command]]
   id = "cargo:run"
   when = [
     { list = "bins", min = 1, max = 1 },
     { list = "bins", min = 1, key = "package.default-run" },
   ]
   args = ["run"]
   extra_sep = true
   ```

5. **Check the tool**: `cargo` is looked up on `PATH` (then in `~/.cargo/bin`) and `cargo --version` is run. Only if that works do the commands go into the list; otherwise there is just a notice.
6. **Press Run**: Rust has no interpreter, so unless you picked another command the first one is used: `cargo run` in `ui/`.

With `core/src/lib.rs` the nearest file is `core/Cargo.toml`. That crate is only a library, `bins` is empty, and only `cargo test` and `cargo build` are listed.

### tubetran (Python, a uv project)

The root of [tubetran](https://github.com/codemee/tubetran) has a `pyproject.toml`, a `uv.lock` and a `.venv`. The parts of `pyproject.toml` that matter for commands are:

```toml
[project.scripts]
tubetran = "tubetran.cli:main"

[dependency-groups]
dev = ["httpx>=0.28.1", "pyinstaller>=6.22.3", "pytest>=9.2.0"]
```

Opening `tubetran/cli.py` lists `uv run cli.py`, `uv run tubetran`, and `tubetran` run directly from `.venv`.

1. **Pick the rules by language**: Python has three built-in rule files and all are tried. For each, the project file found upwards is the `pyproject.toml` in the root, where the commands also run.
2. **Decide what kind of project it is**:

   | Rule file | Condition | Result |
   |---|---|---|
   | [`uv.toml`](../ui/project_commands/uv.toml) | `uv.lock` or `[tool.uv]` exists | `uv.lock` exists, applies |
   | [`poetry.toml`](../ui/project_commands/poetry.toml) | `poetry.lock` or `[tool.poetry]` exists | Neither, skipped |
   | [`python-venv.toml`](../ui/project_commands/python-venv.toml) | The virtual environment contains the program | `.venv` has `tubetran`, applies |

3. **Expand commands from a list**: the `scripts` list reads every key of `project.scripts`; putting it in `{item}` gives `uv run tubetran`.

   ```toml
   [[project.lists.scripts]]
   keys = "project.scripts"

   [[project.command]]
   id = "uv:script:{item}"
   each = "scripts"
   args = ["run", "{item}"]
   ```

4. **Check the tool**: the `uv run` commands are listed only if `uv --version` works. Without uv there is just a notice, but `tubetran` in `.venv` does not need uv and can still be picked.
5. **Press Run**: Python has an interpreter, which still runs the current file by default; once you pick `uv run tubetran` in the list, it is remembered for this project.

With other files:

- `tests/test_transcribe_audio.py`: the name matches `test_*.py` and the `dev` dependencies include pytest, so `uv run pytest test_transcribe_audio.py` is added at the top; `.venv` has pytest too, which adds one that runs directly.
- `tubetran/static/app.js`: there is no `package.json` above it, so there are no commands.

## Security

- Rules are read only from FEditor itself and your settings folder, **never from the project folder**, so opening someone else's project adds no rules.
- The search only reads files and runs the tool once with `version_args`; a command from the project runs only when you press Run.
- A rule file decides what gets executed, so read one you got from someone else before you add it.
