# Codex 與環境變數：為什麼 `FEDITOR_TERMINAL` 會是舊的

[English](codex-daemon-env.en.md)

在 FEditor 的終端機裡跑 Codex 時，Codex 執行的指令（包括輸入 `!` 開頭的指令）有時會讀到**別的終端機**的 `FEDITOR_TERMINAL`。這份文件說明原因、FEditor 怎麼處理，以及怎麼驗證。使用方式見 [README](../README.md)，通訊協定見[命令列與單一執行個體的通訊](cli-ipc.md)。

> 調查依據是 OpenAI Codex 的原始碼（`openai/codex` main 分支，2026-12-06）與 `codex-cli 0.173.0` 的實測。Codex 的這部分還在演進（daemon 的 README 標註為 experimental），行為可能改變。

## 目錄

1. [一句話結論](#1-一句話結論)
2. [Codex 的兩種執行方式](#2-codex-的兩種執行方式)
3. [daemon 的環境什麼時候建立](#3-daemon-的環境什麼時候建立)
4. [`!` 指令的環境怎麼來](#4-指令的環境怎麼來)
5. [解法：每個 thread 自己帶環境變數](#5-解法每個-thread-自己帶環境變數)
6. [FEditor 的做法與涵蓋範圍](#6-feditor-的做法與涵蓋範圍)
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
| 解法 | 啟動 `codex` 時用 `-c shell_environment_policy.set.…` 把正確的值**逐 thread** 交給 daemon |
| FEditor | PowerShell 終端機裡預先定義 `codex` 函式，自動加上這些 `-c` |
| 備援 | 收到訊息時看 `to #編號`，回覆用 `--as id:編號`（完全不靠環境變數，永遠有效） |

## 2. Codex 的兩種執行方式

Codex 的畫面（TUI）只是前端，真正執行 session 與指令的是 app-server。TUI 啟動時有兩種接法：

```
 內嵌（Embedded）                       共用 daemon（LocalDaemon，預設）

 ┌─ 終端機 #3 ─────────┐               ┌─ 終端機 #3 ─┐   ┌─ 終端機 #5 ─┐
 │ codex TUI           │               │ codex TUI   │   │ codex TUI   │
 │  └ app-server（同行程）│               └──────┬──────┘   └──────┬──────┘
 │     └ 指令           │                      │ Unix socket      │
 └─────────────────────┘                      └────────┬─────────┘
 指令繼承 TUI 自己的環境                        ┌────────▼─────────────────┐
 → FEDITOR_TERMINAL 正確                       │ 背景 daemon（獨立行程）    │
                                              │  └ 所有視窗的指令在這裡執行 │
                                              └──────────────────────────┘
                                              指令繼承 daemon 啟動時的環境
                                              → 可能是別的終端機的
```

- **預設是共用 daemon**：功能 `daemon_auto_start` 預設開啟，TUI 啟動時會去連（沒有就啟動）。
- **改回內嵌**的情況：
  - 命令列帶 `--no-daemon`，或把 `daemon_auto_start` 關掉；
  - 設了環境變數 `CODEX_EXEC_SERVER_URL`；
  - daemon 連不上或初始化失敗（TUI 會自動改用內嵌）；
  - Windows 上 socket 路徑超過 108 位元組（`CODEX_HOME` 太長），或無法以脫離主控台的方式啟動 daemon。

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

`!` 指令與模型呼叫的 shell 工具都是在 daemon 的 core 裡執行（`core/src/tasks/user_shell.rs`），環境由 `create_env` 依 `shell_environment_policy` 從 **daemon 行程自己的環境**組出來：

| 步驟 | 動作 | 預設 |
|---|---|---|
| 1 | 依 `inherit` 決定起點：`all` 全部繼承、`core` 只留白名單、`none` 全空 | `all` |
| 2 | 預設排除：名稱含 `*KEY*`、`*SECRET*`、`*TOKEN*` 的變數 | **不執行**（`ignore_default_excludes` 預設 `true`） |
| 3 | 自訂 `exclude` | 空 |
| 4 | **套用 `set`**（使用者指定的變數，覆蓋繼承來的） | 空 |
| 5 | 若 `include_only` 非空，只保留符合的 | 空 |
| 6 | 寫入 `CODEX_THREAD_ID` | 一律 |
| 最後 | 移除 Codex 內部憑證類變數（使用者的 `set` 也加不回來） | 一律 |

所以預設沒有過濾：`FEDITOR_*` 會原封不動傳進去，**錯的只是來源**（daemon 的環境，不是你這個終端機的）。第 4 步的 `set` 就是我們能介入的地方。

## 5. 解法：每個 thread 自己帶環境變數

TUI 開新的 thread（對話）時，會把命令列 `-c` 設定裡的 `shell_environment_policy` 一起交給 daemon（`ThreadStartParams.config`；resume 與 fork 也一樣）。daemon 把它當成這個 thread 的命令列覆寫，併進設定。

```
 codex -c shell_environment_policy.set.FEDITOR_TERMINAL='5'
   │
   ▼  TUI 開 thread：thread/start { config: { shell_environment_policy: { set: {…} } } }
 daemon：只對這個 thread 把 FEDITOR_TERMINAL=5 套進 create_env 的第 4 步
   │
   ▼
 這個 thread 的 !指令、shell 工具  →  $env:FEDITOR_TERMINAL = 5   ✔
 其他 thread（別的終端機）          →  各自的值，互不影響
```

寫法的重點：

| 重點 | 說明 |
|---|---|
| 值要寫成 TOML 字串 `'5'` | `=5` 會被當成整數，Codex 載入設定時報錯：`invalid type: integer 5, expected a string`（實測） |
| 用單引號，不用雙引號 | Windows PowerShell 5.1 傳給外部程式時會吃掉參數裡的雙引號 |
| `-c` 放在子指令前面沒問題 | 實測 `exec`、`resume`、`login`、`app-server`、`--version` 前面加 `-c` 都正常 |
| 只對**用這組 `-c` 開的 thread** 有效 | 沒帶 `-c` 開的 Codex 仍然會讀到 daemon 的舊值 |
| 要放在命令列的 `-c` | 只認命令列層（SessionFlags）；`config.toml` 是全域共用，放不進每個終端機不同的編號 |

## 6. FEditor 的做法與涵蓋範圍

PowerShell 終端機啟動時（設定檔載入之後）會多定義一個 `codex` 函式（`ui/src/terminal.rs` 的 `POWERSHELL_CWD_SCRIPT`，和回報目前資料夾的程式放在一起）：

```powershell
PS> codex resume --last
# 實際執行：
#   codex -c shell_environment_policy.set.FEDITOR_TERMINAL='5' `
#         -c shell_environment_policy.set.FEDITOR_INSTANCE='default' resume --last
```

- 變數值只接受英數、`-`、`_`（編號與執行個體名稱本來就是），不合格的略過。
- 不在 FEditor 的終端機裡（沒有這些環境變數）時，原樣執行，不加任何參數。
- 你自己已經有叫 `codex` 的函式或別名時，不會被蓋掉。
- 函式用 `Get-Command -CommandType Application` 找真正的 `codex`，所以 scoop、npm 安裝的都可以。

| Shell | 有沒有這個保護 |
|---|---|
| PowerShell 7（`pwsh`）、Windows PowerShell 5.1 | ✔ 兩種都有測試 |
| 自訂了 `-Command`、`-File` 等參數的 PowerShell | ✘（FEditor 不插入初始化程式，同回報目前資料夾的限制） |
| cmd、bash、zsh、WSL、Git Bash | ✘ 沒有；靠 `--as` 備援 |

## 7. 怎麼驗證

| 驗證項目 | 方法 | 結果 |
|---|---|---|
| daemon 端：thread 的 `config` 真的會影響 `!` 指令 | 對正在跑的 daemon 開兩個臨時 thread（一個帶 `config.shell_environment_policy.set`、一個不帶），各執行 `Write-Output "X=[$env:X]"`（`thread/shellCommand`，就是 `!` 走的路徑） | 帶 `config` 的讀到值，對照組是空的 |
| 值的寫法 | `codex -c "shell_environment_policy.set.X=3" app-server --print-startup-config` 與 `…='3'` | `=3` 報錯、`='3'` 通過 |
| 函式的行為 | `cargo test`：開真的 pwsh 7 與 5.1，`PATH` 前面放假的 `codex.cmd` 印出收到的參數 | 見測試 `the_codex_function_passes_this_terminals_identity_to_codex` |
| 自己動手試 | 在 FEditor 的 PowerShell 終端機輸入 `codex`，進去後輸入 `!echo $env:FEDITOR_TERMINAL` | 要看到**這個**終端機的編號（可在另一個終端機先開一個 Codex 佔著 daemon，確認兩邊不一樣） |

TUI 把命令列 `-c` 轉成 thread 設定的那一段，是讀原始碼確認的（`tui/src/app_server_session/launch_overrides.rs`），沒有另外寫自動化測試；上表最後一項就是用來確認它。

## 8. 其他選項

| 做法 | 優點 | 缺點 |
|---|---|---|
| **`-c` 逐 thread 注入（FEditor 採用）** | 不必重啟 daemon、不影響別的視窗、保留共用 daemon 的好處 | 要在啟動 `codex` 時帶；只涵蓋有函式的 shell |
| `codex --no-daemon` | 這個視窗的環境就是自己的，最單純 | 不共用 daemon（不同視窗不能互相看到對方的 session） |
| 關掉 `daemon_auto_start` | 全部改成內嵌 | 同上，而且是全域設定 |
| 在對的終端機重啟 daemon | 環境會變成那個終端機的 | 全域：別的終端機的 Codex 又錯了；重啟會中斷進行中的工作 |
| 不用環境變數，靠 `to #編號` 與 `--as` | 永遠正確、不依賴 Codex 內部行為 | 要等收到過訊息才知道自己是誰 |

## 9. 限制

- 已經在跑的 Codex session 不會被修正，要**重新啟動 `codex`**。
- 同一個 daemon 上的其他用戶端（例如不是從 FEditor 啟動的 Codex）不受影響，它們本來就不該有 `FEDITOR_*`。
- 這是對 Codex 目前行為的因應；如果 Codex 日後改成每個用戶端各自繼承環境，這個函式不會造成問題（`set` 的值和繼承的一樣）。
- 備援機制（`to #編號`、`--as`）仍然保留，見[命令列與單一執行個體的通訊](cli-ipc.md#5-終端機的識別)。

## 10. 原始碼出處

Codex 原始碼（`openai/codex` 的 `codex-rs/`）：

| 內容 | 檔案 |
|---|---|
| 預設用共用 daemon、啟動邏輯 | `tui/src/startup_orchestration.rs`（`auto_start_daemon`、`start_with_features_classified`） |
| `daemon_auto_start` 預設開啟 | `features/src/lib.rs` |
| 內嵌 server | `tui/src/lib.rs`（`AppServerTarget::Embedded`、`InProcessAppServerClient`） |
| daemon 啟動方式與環境繼承 | `app-server-daemon/src/backend/pid_start.rs`、`app-server-daemon/README.md` |
| 重啟的判斷 | `app-server-daemon/src/lib.rs`（`restart_decision`） |
| `!` 指令的執行 | `core/src/tasks/user_shell.rs`（`execute_user_shell_command`） |
| 環境怎麼組 | `protocol/src/shell_environment.rs`（`populate_env`） |
| TUI 把 `-c` 轉成 thread 設定 | `tui/src/app_server_session/launch_overrides.rs`、`tui/src/app_server_session.rs` |
| daemon 合併 thread 設定 | `app-server/src/config_manager.rs`（`load_with_validation`） |

FEditor：

| 內容 | 檔案 |
|---|---|
| 設定環境變數 | `ui/src/terminal_pane.rs`（開終端機時的 `FEDITOR_TERMINAL`、`FEDITOR_INSTANCE`） |
| `codex` 函式 | `ui/src/terminal.rs`（`POWERSHELL_CWD_SCRIPT`） |
