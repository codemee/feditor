# Project command rule reference

A rule file is a `*.toml` file that adds commands to the "Run in terminal" list: for files of which language, which
project file to look for, which commands to list and which tool they need. It has no code. Built in already: Cargo,
uv, PEP 723 scripts, poetry, programs in a virtual environment, and the `scripts` in `package.json` (npm).

## Installing: there is no `feditor install` kind

`feditor install` and `feditor uninstall` do **not** handle rule files, so nothing asks the user to confirm. A rule
decides which programs get executed, so do the asking yourself:

1. Write the file outside the config folder and show the user its content and the destination.
2. Only after the user agrees, copy it to `project-commands/NAME.toml` in the config folder (create the folder if it
   is missing). If you may not write there, tell the user to press **Rules folder** on the "File types" page of the
   settings panel and copy the file in.
3. Never overwrite a file that is already there without asking about that file specifically.
4. The user presses **Search again** in the runtime list on the status bar. If that list is not there yet (usual for
   the first rule of a language), FEditor has to be restarted.
5. Open a file of that language inside a project and check that the commands are listed. A file with a mistake is
   skipped; the output panel gives the line and the reason.

To undo it, delete that one file (ask first) and press **Search again**.

- A file named like a built-in one (`cargo`, `uv`, `poetry`, `python-venv`, `npm`) **replaces it entirely**, so
  use another name unless that is the goal. If the replacement has a mistake, the built-in one stays in use.
- To just turn a built-in file off, use its name and the single line `enabled = false`.
- Rules are read only from FEditor and the config folder, never from the project folder: do not put them in a project.
- Unknown settings are errors, not ignored. Use only the ones listed here.

## Example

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

With a `.go` file open, a `go.mod` in a folder above and `go` installed, the list gets `go test ./...`; without `go`
it only shows a notice. A fuller version is `examples/project-commands/go.toml` in this skill.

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

## Check before handing it over

- Every command needs `tool` on its `[[project]]`, or its own `program` together with `program_dirs`.
- `version_args` really runs during the search, so it must have no side effects.
- For a language without an interpreter the first command runs when the user presses Run without choosing. Put a
  harmless one first, or set `auto = false` when commands may deploy, publish or delete.
- One `args` item is one argument and is quoted as such, so `&&`, pipes and variables do not work.
