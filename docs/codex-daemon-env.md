# Codex 與環境變數：為什麼 `FEDITOR_TERMINAL` 會是舊的

[English](codex-daemon-env.en.md)

在 FEditor 的終端機裡跑 Codex 時，Codex 執行的指令（包括輸入 `!` 開頭的指令）有時會讀到**別的終端機**的 `FEDITOR_TERMINAL`（`PATH` 也有同樣的風險）。這份文件說明原因、FEditor 怎麼處理，以及怎麼驗證。使用方式見 [README](../README.md)，通訊協定見[命令列與單一執行個體的通訊](cli-ipc.md)。

> 調查依據是 OpenAI Codex 的原始碼（`openai/codex` 的 `rust-v0.173.0` 標籤）與 `codex-cli 0.173.0` 的實測。Codex 的這部分還在演進（daemon 的 README 標註為 experimental），行為可能改變。

## 目錄

1. [一句話結論](#1-一句話結論)
2. [Codex 的兩種執行方式](#2-codex-的兩種執行方式)
3. [daemon 的環境什麼時候建立](#3-daemon-的環境什麼時候建立)
4. [指令的環境怎麼來](#4-指令的環境怎麼來)
5. [FEditor 的做法：`--no-daemon`](#5-feditor-的做法--no-daemon)
6. [舊做法：`-c` 注入，與它為什麼多餘](#6-舊做法-c-注入與它為什麼多餘)
7. [怎麼驗證](#7-怎麼驗證)
8. [其他選項](#8-其他選項)
9. [限制](#9-限制)
10. [原始碼出處](#10-原始碼出處)

---

## 1. 一句話結論

| | |
|---|---|
| 現象 | Codex 裡的指令讀到的 `FEDITOR_TERMINAL` 是**別的終端機**的編號 |
| 原因 | 多個 Codex 視窗**共用一個背景 daemon**，指令在 daemon 裡執行，繼承的是 daemon **啟動那一刻**的環境 |
| 解法 | 讓 Codex 改用**內嵌伺服器**：指令繼承的就是這個終端機自己的環境 |
| FEditor | PowerShell 終端機裡預先定義 `codex` 函式，自動加上 `--no-daemon` |
| 代價 | 從 FEditor 終端機啟動的 Codex 不共用 daemon（不同視窗看不到彼此的 session） |
| 備援 | 收到訊息時看 `to #編號`，回覆用 `--as id:編號`（完全不靠環境變數，永遠有效） |

## 2. Codex 的兩種執行方式

Codex 的畫面（TUI）只是前端，真正執行 session 與指令的是 app-server。TUI 啟動時有兩種接法：

**內嵌（Embedded）**：每個視窗自己帶一個 app-server。

```mermaid
flowchart TD
    T3["終端機 #3"] --> P3["codex TUI + app-server（同一個行程）"]
    P3 --> E3["指令繼承 #3 自己的環境<br/>FEDITOR_TERMINAL 正確"]
    T5["終端機 #5"] --> P5["codex TUI + app-server（同一個行程）"]
    P5 --> E5["指令繼承 #5 自己的環境<br/>FEDITOR_TERMINAL 正確"]
```

**共用 daemon（LocalDaemon，預設）**：所有視窗連到同一個背景行程。

```mermaid
flowchart TD
    T3["終端機 #3<br/>codex TUI"] -- "Unix socket" --> D["背景 daemon（獨立行程）<br/>所有視窗的指令都在這裡執行<br/>繼承 daemon 啟動時的環境<br/>→ 可能是別的終端機的"]
    T5["終端機 #5<br/>codex TUI"] -- "Unix socket" --> D
```

- **預設是共用 daemon**：功能 `daemon_auto_start` 預設開啟，TUI 啟動時會去連（沒有就啟動）。
- **改回內嵌**的情況：
  - 命令列帶 `--no-daemon`，或把 `daemon_auto_start` 關掉；
  - 命令列帶了**會影響設定的 `-c`**（只有 `features.<名稱>=true|false`、`tui.fullscreen_transcript`、`suppress_unstable_features_warning` 這幾種不算；其他任何 `-c` 都會排除 daemon，畫面上會出現警告 *Running without the shared background server: command-line configuration overrides … requires embedded mode*）；
  - 帶了 `--oss`、`--profile`、`--strict-config`；
  - 設了環境變數 `CODEX_EXEC_SERVER_URL`；
  - daemon 連不上或初始化失敗（TUI 會自動改用內嵌）；
  - Windows 上以系統管理員身分啟動、socket 路徑超過 108 位元組（`CODEX_HOME` 太長），或無法以脫離主控台的方式啟動 daemon。

## 3. daemon 的環境什麼時候建立

**只有在 daemon 被啟動的那一刻，之後固定。沒有 TUI 在跑也不會重建。**

| 觸發 | 新 daemon 的環境來自 |
|---|---|
| 沒有 daemon 時，第一個 TUI 啟動 | 那個 TUI 的環境 |
| 在 TUI 的選單裡按重啟 | 按下重啟的那個 TUI 的環境 |
| `codex app-server daemon restart` | 執行這個指令的 shell 的環境 |
| 更新器自動重啟（版本或執行檔變了才會） | 更新器行程的環境（推論，未逐行驗證） |
| 重開機、行程被結束、當機 | 下一次有人啟動時，由那個人決定 |

- `daemon start` 是冪等的：已經有 daemon 就直接重用，**不會換環境**。
- **沒有閒置自動關閉**：所有 TUI 都關掉之後 daemon 仍然活著（它是脫離終端機的行程：Unix 用 `setsid`，Windows 用 `DETACHED_PROCESS` 加 `CREATE_BREAKAWAY_FROM_JOB`；啟動時沒有 `env_clear`，只移除一個內部變數）。
- Codex 自己的 README 也寫明：*Shared clients use the environment inherited when the daemon started … per-client environment isolation is not provided.*

重現情境：

1. 終端機 #3 執行 `codex`：沒有 daemon，於是啟動一個，環境裡是 `FEDITOR_TERMINAL=3`。
2. 終端機 #5 執行 `codex`：重用同一個 daemon，環境仍是 `FEDITOR_TERMINAL=3`。
3. #5 的 `!` 指令與工具指令都在 daemon 裡執行，讀到 `3`，`--from` 就把寄件人認成 #3。
4. 就算 #3 的 Codex 已經關了，daemon 還在，錯的值一直留著。

## 4. 指令的環境怎麼來

`!` 指令與模型呼叫的 shell 工具都在 app-server 的 core 裡執行（`core/src/tasks/user_shell.rs`），環境由 `create_env` 依 `shell_environment_policy` 從 **app-server 行程自己的環境**組出來：

| 步驟 | 動作 | 預設 |
|---|---|---|
| 1 | 依 `inherit` 決定起點：`all` 全部繼承、`core` 只留白名單、`none` 全空 | `all` |
| 2 | 預設排除：名稱含 `*KEY*`、`*SECRET*`、`*TOKEN*` 的變數 | **不執行**（`ignore_default_excludes` 預設 `true`） |
| 3 | 自訂 `exclude` | 空 |
| 4 | 套用 `set`（使用者指定的變數，覆蓋繼承來的） | 空 |
| 5 | 若 `include_only` 非空，只保留符合的 | 空 |
| 6 | 寫入 `CODEX_THREAD_ID` | 一律 |
| 最後 | 移除 Codex 內部憑證類變數（使用者的 `set` 也加不回來） | 一律 |

預設沒有過濾：`FEDITOR_*`、`PATH` 都會原封不動傳進去，**錯的只是來源**。共用 daemon 時來源是 daemon 的環境；內嵌時來源是這個 `codex` 行程自己的環境，也就是這個終端機的環境。`inherit = all` 已經是預設，改它不會換來源，所以不是解法。

## 5. FEditor 的做法：`--no-daemon`

PowerShell 終端機啟動時（設定檔載入之後）會多定義一個 `codex` 函式（`ui/src/terminal.rs` 的 `POWERSHELL_CWD_SCRIPT`，和回報目前資料夾的程式放在一起）：

```powershell
PS> codex resume --last
# 實際執行：
#   codex --no-daemon resume --last
```

- 內嵌伺服器的指令繼承這個終端機的環境，所以 `FEDITOR_TERMINAL`、`FEDITOR_INSTANCE`、`PATH` 都是這個終端機自己的，不必逐項注入。
- 你自己已經帶了 `--no-daemon`，或用 `--remote` 連遠端（兩者互斥）時，不再加。
- 你自己已經有叫 `codex` 的函式或別名時，不會被蓋掉。
- 函式用 `Get-Command -CommandType Application` 找真正的 `codex`，所以 scoop、npm 安裝的都可以。
- `--no-daemon` 放在子指令前面沒問題：實測 `exec`、`login`、`--version` 都接受。

| Shell | 有沒有這個保護 |
|---|---|
| PowerShell 7（`pwsh`）、Windows PowerShell 5.1 | ✔ 兩種都有測試 |
| 自訂了 `-Command`、`-File` 等參數的 PowerShell | ✘（FEditor 不插入初始化程式，同回報目前資料夾的限制） |
| cmd、bash、zsh、WSL、Git Bash | ✘ 沒有；靠 `--as` 備援，或自己加 `--no-daemon` |

## 6. 舊做法：`-c` 注入，與它為什麼多餘

早期版本讓函式加上 `-c shell_environment_policy.set.FEDITOR_TERMINAL='編號'`（`FEDITOR_INSTANCE` 同理），原本的想法是「每個 thread 把設定交給共用 daemon，所以保留了共用 daemon 的好處」。這個想法**在 `codex-cli 0.173.0` 不成立**：

- 這種 `-c` 不在「不影響 daemon」的白名單裡（見第 2 節），TUI 會直接改用內嵌伺服器，根本沒有連到共用 daemon。
- 實測也一致：同時開三個 FEditor 的 Codex，行程各自帶著自己的 `node_repl`、`codex-code-mode-host` 子行程，沒有獨立的 daemon 行程；`where.exe feditor` 看到的 `PATH` 順序各自不同。
- 所以環境變數其實是因為「改用內嵌」才正確，`-c` 傳的值是多餘的，而且 `PATH` 這類很長的值也不適合塞進命令列。

早期的調查（直接對 daemon 開兩個臨時 thread，帶 `config` 的讀到值、對照組是空的）只證明了 daemon 端接受 thread 設定，沒有走 TUI 的啟動流程，所以沒有發現 TUI 會因為 `-c` 而不連 daemon。

改成 `--no-daemon` 的好處：意圖明確、不依賴「`-c` 剛好會觸發內嵌」這個內部行為，也不需要處理 TOML 引號與 PowerShell 5.1 吃雙引號的問題。

## 7. 怎麼驗證

| 驗證項目 | 方法 | 結果 |
|---|---|---|
| 函式的行為 | `cargo test`：開真的 pwsh 7 與 5.1，`PATH` 前面放假的 `codex.cmd` 印出收到的參數 | 見測試 `the_codex_function_runs_codex_without_the_shared_daemon` |
| 子命令接受 `--no-daemon` | `codex --no-daemon exec --help`、`login --help`、`--version` | 都正常 |
| 沒有共用 daemon | 開多個 FEditor 終端機各跑 `codex`，看行程樹 | 每個 `codex` 各帶子行程，沒有獨立的 app-server daemon 行程 |
| 自己動手試 | 在兩個 FEditor 終端機各輸入 `codex`，進去後輸入 `!echo $env:FEDITOR_TERMINAL` | 各自看到**自己**的編號 |

## 8. 其他選項

| 做法 | 優點 | 缺點 |
|---|---|---|
| **`codex --no-daemon`（FEditor 採用）** | 意圖明確，環境變數與 `PATH` 都是這個終端機自己的 | 不共用 daemon（不同視窗不能互相看到對方的 session）；要在啟動 `codex` 時帶，只涵蓋有函式的 shell |
| `-c shell_environment_policy.set.…`（舊做法） | 看起來能保留 daemon | 實際上會觸發內嵌，等於 `--no-daemon` 但更脆弱（見第 6 節） |
| `inherit = all`／`core`／`none` | — | `all` 本來就是預設；`core`、`none` 要自己補整份環境；都不會換來源，無法解決 |
| 關掉 `daemon_auto_start` | 全部改成內嵌 | 全域設定，影響所有 Codex 用法 |
| 在對的終端機重啟 daemon | 環境會變成那個終端機的 | 全域：別的終端機的 Codex 又錯了；重啟會中斷進行中的工作 |
| 不用環境變數，靠 `to #編號` 與 `--as` | 永遠正確、不依賴 Codex 內部行為 | 要等收到過訊息才知道自己是誰 |

## 9. 限制

- 已經在跑的 Codex session 不會被修正，要**重新啟動 `codex`**。
- 從 FEditor 終端機啟動的 Codex 不再共用 daemon；要共用就得自己呼叫真正的 `codex`（例如 `& (Get-Command codex -CommandType Application).Source`），但環境變數就可能是別的終端機的。
- 不是從 FEditor 啟動的 Codex（共用 daemon 上的其他用戶端）不受影響，它們本來就不該有 `FEDITOR_*`。
- 這是對 Codex 目前行為的因應；Codex 日後若改成每個用戶端各自繼承環境，這個函式也不會造成問題。
- 備援機制（`to #編號`、`--as`）仍然保留，見[命令列與單一執行個體的通訊](cli-ipc.md#5-終端機的識別)。

## 10. 原始碼出處

Codex 原始碼（`openai/codex` 的 `codex-rs/`，`rust-v0.173.0`）：

| 內容 | 檔案 |
|---|---|
| 預設用共用 daemon、啟動邏輯 | `tui/src/startup_orchestration.rs`（`auto_start_daemon`、`daemon_exclusion`） |
| 哪些 `-c` 會排除 daemon | `tui/src/daemon_startup.rs`（`exclusion`、`config_exclusion`） |
| `--no-daemon`、`--remote` 的處理 | `cli/src/main.rs` |
| `daemon_auto_start` 預設開啟 | `features/src/lib.rs` |
| 內嵌 server | `tui/src/lib.rs`（`AppServerTarget::Embedded`） |
| daemon 啟動方式與環境繼承 | `app-server-daemon/src/backend/pid_start.rs`、`app-server-daemon/README.md` |
| `!` 指令的執行 | `core/src/tasks/user_shell.rs`（`execute_user_shell_command`） |
| 環境怎麼組 | `protocol/src/shell_environment.rs`（`populate_env`） |

FEditor：

| 內容 | 檔案 |
|---|---|
| 設定環境變數與 `PATH` | `ui/src/terminal_pane.rs`（開終端機時的 `FEDITOR_TERMINAL`、`FEDITOR_INSTANCE`、`PATH`） |
| `codex` 函式 | `ui/src/terminal.rs`（`POWERSHELL_CWD_SCRIPT`） |
