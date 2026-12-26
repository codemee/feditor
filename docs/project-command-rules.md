[English](project-command-rules.en.md) | **繁體中文**

[← 回到 README](../README.md)

# 專案命令的規則檔

「在終端機執行」清單裡的[專案命令](project-commands.md)由 TOML 規則檔決定：哪種語言的檔案、往上找哪個專案設定檔、列出哪些命令、需要哪個工具。內建的規則（Cargo、uv、poetry、虛擬環境、npm）用的是同一種格式，放在 [`ui/project_commands`](../ui/project_commands)，可以當範例。

## 放在哪裡

用 `feditor install project` 安裝（FEditor 要先開著，在視窗裡確認後**立刻生效**，不用重開）：

```
feditor install project go.toml
feditor uninstall project go
```

確認對話框會列出這份規則會執行哪些命令，以及偵測工具時會自動執行什麼；有錯的檔案不會安裝，並告訴你哪一行、什麼原因。

檔案放在設定資料夾下的 `project-commands` 資料夾，也可以自己放進去。一個 `*.toml` 檔可以寫好幾段規則（設定面板「檔案類型」頁的「規則資料夾」會直接開啟它）：

- Windows：`%APPDATA%\feditor\project-commands\`
- macOS：`~/Library/Application Support/feditor/project-commands/`
- Linux：`~/.config/feditor/project-commands/`

自己放進去或改過之後，在狀態列的執行環境清單按「重新搜尋」就會生效；清單還沒出現時（例如第一次加新的語言）重新啟動 FEditor。檔案有錯會略過，輸出面板會寫原因。

- 檔名和內建的一樣（`cargo`、`uv`、`poetry`、`python-venv`、`npm`）時，**整份取代**內建的規則；取代的檔案有錯時內建的照用。
- 只想關掉內建的規則：放一份同名的檔案，內容只寫 `enabled = false`。

## 最小的例子

```toml
[tools.go]
hint_windows = "scoop install go"
hint_unix = "brew install go"
version_args = ["version"]      # go 沒有 --version

[[project]]
languages = ["Go"]
manifest = ["go.mod"]
tool = "go"

[[project.command]]
args = ["test", "./..."]
```

開啟 `.go` 檔、往上找得到 `go.mod`、系統上有 `go` 時，清單就會有 `go test ./...`；沒有 `go` 時只有一行說明。完整的版本在 [`examples/project-commands/go.toml`](../examples/project-commands/go.toml)。

## `[tools.名稱]`：工具

名稱就是執行檔的名稱（不含路徑與 `.exe`）。整段可以省略。

| 設定 | 說明 |
|---|---|
| `dirs` | `PATH` 找不到時另外試的資料夾，`~/` 是家目錄 |
| `hint_windows`、`hint_unix` | 缺少工具時顯示的安裝提示 |
| `version_args` | 確認工具能執行時用的參數，沒寫是 `["--version"]`。搜尋時會真的執行「工具＋這些參數」，所以只能寫沒有副作用的 |

## `[[project]]`：一種專案

| 設定 | 說明 |
|---|---|
| `languages` | 語言名稱（必填），和狀態列「語言」清單的名稱一樣，例如 `Python`、`JavaScript/TypeScript`；自訂語言也可以 |
| `manifest` | 往上找的設定檔檔名，最近的一層優先，走到有 `.git` 的資料夾或家目錄為止。沒寫就不找，直接用檔案所在的資料夾。`.toml`、`.json` 會讀內容，其他格式只看有沒有 |
| `tool` | 命令用的工具 |
| `when` | 條件，見下面。沒寫就是一定成立 |
| `cwd` | 執行的資料夾：`"root"`（設定檔所在，預設）或 `"file"`（目前檔案所在） |
| `auto` | `false`：使用者沒選過就不會執行（預設 `true`：語言沒有直譯器時，自動用第一個命令） |
| `label` | 清單標題裡的來源名稱，沒寫就是設定檔的檔名 |
| `evidence` | 缺少工具的說明裡，一併列出的檔名（存在的才列） |
| `program_dirs` | 給 `program` 用：在專案的哪些資料夾找執行檔。`{bin}` 是虛擬環境的執行檔資料夾（Windows `Scripts`，其他 `bin`），例如 `.venv/{bin}` |

## `[[project.command]]`：命令

| 設定 | 說明 |
|---|---|
| `args` | 參數，每個一項 |
| `program` | 不用 `tool`，直接執行 `program_dirs` 裡的這個程式；找不到就不列 |
| `file` | 目前的檔案符合其中一個樣式才列，例如 `["test_*.py"]`。樣式有 `/` 時比對相對於專案資料夾的路徑，沒有就只比對檔名 |
| `each` | 對清單（見下面）的每一項各列一個命令 |
| `when` | 條件 |
| `extra_sep` | `true`：使用者寫的「額外參數」前面加 `--`（`cargo run`、`npm run` 要；`uv run` 不要） |
| `id` | 記住選擇用的識別。沒寫會自動產生；命令以後可能改寫法時才需要自己取 |

參數裡可以用：

- `{file}`：目前檔案的完整路徑（清單上只顯示檔名）。
- `{item}`：`each` 的這一項。
- `{name}`：`file` 樣式裡 `{name}` 的部分，例如 `examples/{name}.rs`。

命令不經過 shell 拼接，每個參數會各自加上需要的引號。

## `[[project.lists.名稱]]`：清單

從專案裡讀出一串名稱給 `each` 用。同一個名稱可以寫好幾段，結果合併、重複的只留一個。每一段寫其中一種來源，也可以加 `when`：

| 設定 | 說明 |
|---|---|
| `keys` | 設定檔裡某個表格的每個鍵，例如 `scripts`。鍵的值是文字時，滑鼠停在命令上會顯示它 |
| `values` | 設定檔裡某個位置的文字，例如 `bin.*.name` |
| `files` | 符合的檔案，取 `{name}` 的部分，例如 `["src/bin/{name}.rs"]` |

設定檔裡的位置用 `.` 分層，`*` 是每一項。名稱裡有控制字元、雙引號、或以 `-` 開頭的項目不會列出。

```toml
[[project.lists.scripts]]
keys = "scripts"

[[project.command]]
each = "scripts"
args = ["run", "{item}"]
```

## `when`：條件

`when` 是一串條件，**任一項成立**就算；同一項 `{ … }` 裡寫了好幾個時**要全部成立**。

| 設定 | 成立的情況 |
|---|---|
| `exists = "uv.lock"` | 專案資料夾裡有它（可以用 `*`） |
| `key = "tool.uv"` | 設定檔裡有這個位置 |
| `names_in = ["project.dependencies"]`、`name = "pytest"` | 這些相依套件清單裡有這個套件（不看版本） |
| `file_lines = ["# /// script", "# ///"]` | 目前的檔案依序有這幾行 |
| `list = "bins"`、`min`、`max` | 清單的項目數在範圍內（`min` 沒寫是 1） |
| `not = { … }` | 裡面的條件不成立 |

## 實例：命令是怎麼找到的

### FEditor 自己（Rust）

開啟 `ui/src/main.rs`，會列出 `cargo run`、`cargo test`、`cargo build`。

1. **用語言挑規則**：`.rs` 檔的語言是 Rust，用到內建的 [`cargo.toml`](../ui/project_commands/cargo.toml)。
2. **往上找設定檔**：規則寫 `manifest = ["Cargo.toml"]`。`ui/src/` 沒有，`ui/` 有，就停在這裡。專案根目錄也有一份，但最近的優先，所以命令在 `ui/` 執行。
3. **算出清單**：規則的 `bins` 清單收集所有執行檔。這裡只有 `src/main.rs`，名稱取 `package.name`，結果是一項：`feditor`。
4. **用條件篩選命令**：執行檔剛好一個，下面的第一個條件成立，所以列出 `cargo run`。有兩個以上、又沒指定 `default-run` 時，改成每個執行檔各一項 `cargo run --bin 名稱`。`cargo test`、`cargo build` 沒有條件，一定會列。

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

5. **確認工具能用**：在 `PATH`（沒有再試 `~/.cargo/bin`）找到 `cargo`，並執行 `cargo --version`。成功才放進清單，否則只顯示一行說明。
6. **按「執行」**：Rust 沒有直譯器，沒選過別的命令時就用第一個，在 `ui/` 執行 `cargo run`。

換成 `core/src/lib.rs`，最近的是 `core/Cargo.toml`，那裡只有函式庫，`bins` 是空的，所以只列 `cargo test` 和 `cargo build`。

### tubetran（Python，uv 專案）

[tubetran](https://github.com/codemee/tubetran) 的根目錄有 `pyproject.toml`、`uv.lock` 和 `.venv`。`pyproject.toml` 裡和命令有關的是：

```toml
[project.scripts]
tubetran = "tubetran.cli:main"

[dependency-groups]
dev = ["httpx>=0.28.1", "pyinstaller>=6.22.3", "pytest>=9.2.0"]
```

開啟 `tubetran/cli.py`，會列出 `uv run cli.py`、`uv run tubetran`，以及直接執行 `.venv` 裡的 `tubetran`。

1. **用語言挑規則**：Python 有三份內建規則，都會試。設定檔都是往上找到的根目錄那份 `pyproject.toml`，命令也在根目錄執行。
2. **判斷是哪種專案**：

   | 規則 | 條件 | 結果 |
   |---|---|---|
   | [`uv.toml`](../ui/project_commands/uv.toml) | 有 `uv.lock` 或 `[tool.uv]` | 有 `uv.lock`，成立 |
   | [`poetry.toml`](../ui/project_commands/poetry.toml) | 有 `poetry.lock` 或 `[tool.poetry]` | 都沒有，跳過 |
   | [`python-venv.toml`](../ui/project_commands/python-venv.toml) | 虛擬環境裡有這個程式 | `.venv` 裡有 `tubetran`，成立 |

3. **從清單展開命令**：`scripts` 清單讀 `project.scripts` 的每個鍵，代入 `{item}` 就得到 `uv run tubetran`。

   ```toml
   [[project.lists.scripts]]
   keys = "project.scripts"

   [[project.command]]
   id = "uv:script:{item}"
   each = "scripts"
   args = ["run", "{item}"]
   ```

4. **確認工具能用**：`uv --version` 成功才列出 `uv run` 的命令。沒有 uv 時只顯示一行說明，但 `.venv` 裡的 `tubetran` 不需要 uv，照樣能選。
5. **按「執行」**：Python 有直譯器，預設仍是用它執行目前的檔案；在清單選過 `uv run tubetran` 之後，這個專案就記住它。

換成別的檔案：

- `tests/test_transcribe_audio.py`：檔名符合 `test_*.py`，`dev` 相依裡又有 pytest，所以最前面多了 `uv run pytest test_transcribe_audio.py`；`.venv` 裡也有 pytest，另外多一項直接執行的。
- `tubetran/static/app.js`：往上找不到 `package.json`，沒有任何命令。

## 安全

- 規則只從內建與你的設定資料夾讀，**不會讀專案資料夾裡的規則檔**，打開別人的專案不會多出規則。
- 搜尋時只讀檔案，並執行一次「工具＋`version_args`」；專案裡的命令只有你按「執行」才會跑。
- 規則檔能決定要執行什麼，所以別人給的規則檔請先看過內容再放進去。
