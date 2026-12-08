# 命令列與單一執行個體的通訊

[English](cli-ipc.en.md)

這篇說明 `feditor` 命令列怎麼和**已經在執行的 FEditor** 溝通：開檔轉交和 `feditor terminal send|new|name|list` 都走同一條通道。使用方式請看 [README](../README.md)；這裡講為什麼這樣設計、協定長什麼樣、以及還有哪些替代做法。

## 目錄

1. [全貌](#1-全貌)
2. [命令列模式](#2-命令列模式)
3. [協定](#3-協定)
4. [一個要求的旅程](#4-一個要求的旅程)
5. [終端機的識別：編號、名稱、環境變數](#5-終端機的識別)
6. [埠的決定與測試](#6-埠的決定與測試)
7. [傳輸層的替代方案](#7-傳輸層的替代方案)
8. [已知限制](#8-已知限制)

---

## 1. 全貌

```
 feditor terminal send …    執行中的 FEditor
 （命令列行程，馬上結束）      ┌──────────────────────────────┐
        │                    │ 背景執行緒：每個連線一條       │
        │  TCP 127.0.0.1:埠   │   讀請求 → 丟進通道 → 等回覆   │
        ├───────────────────▶│            │                  │
        │   一行一筆文字       │            ▼                  │
        │                    │ 畫面執行緒：handle_send()      │
        │◀───────────────────┤   找終端機／開終端機／送內容    │
        │   OK 或 ERR        └──────────────────────────────┘
```

- **誰先綁到埠誰就是主角**：埠只能被一個行程綁住，所以不需要鎖檔，行程結束（含當掉）系統自動放掉。
- **後來的行程**綁不到，就連上去把要求交給主角；開檔交出去就結束，`terminal` 子命令等主角處理完才結束，才拿得到錯誤與結束碼。
- **UI 不在背景執行緒操作**：連線執行緒只負責收發，真正動終端機一律回到畫面執行緒（`terminal_pane.rs` 的 `handle_send`）。

## 2. 命令列模式

模式由**第一個參數**決定（`--port` 例外，可以放在它前面）：

| 第一個參數 | 做什麼 | 要等回覆 | 內容 |
|---|---|---|---|
| 檔案路徑、`-n`、`-w`… | 開檔；已有 FEditor 就轉交 | 只有 `-w` | `open` 行 |
| `terminal send` | 把文字、按鍵送進終端機 | 是 | `send` 加內容 |
| `terminal new` | 開新終端機，可順便送內容 | 是，回名稱 | `send`＋`new` |
| `terminal name 編號` | 用編號反查名稱 | 是，回名稱 | `send`＋`lookup`＋`to` |
| `terminal list` | 列出所有終端機 | 是，回清單 | `send`＋`list` |
| `install 種類 檔案` | 把巨集、預覽外掛、語法檔、配色檔裝進設定資料夾 | 是，**等使用者在視窗裡按確認**（最多 2 分鐘） | `install`＋`body` |

解析在 `ui/src/cli.rs`，不碰畫面也不連線，所以可以單元測試。

### 子命令與檔名

`terminal` 放在第一個字（或只在最前面的 `--port` 之後）時**一律是子命令**，和目前資料夾裡有沒有同名的檔案無關。檔案存在與否會讓同一行指令的意思改變，腳本會因為某個資料夾剛好有同名檔案而悄悄壞掉，所以不這樣判斷。

| 你打的 | 結果 |
|---|---|
| `feditor terminal list` | 子命令 |
| `feditor ./terminal`、`feditor -- terminal` | 開叫 `terminal` 的檔案 |
| `feditor send`、`feditor a.txt terminal` | 都是檔名（只有第一個字的 `terminal` 是子命令；`send` 不是保留字） |
| 檔案總管、Finder、檔案管理員開檔 | 傳來的是完整路徑（`"feditor.exe" "%1"`、Apple Event、`.desktop` 的 `%F`），不會是單獨的 `terminal` |

macOS 的 Finder 是用 Apple Event 送路徑，程式直接呼叫 `parse_target`，**完全不經過命令列解析**。

舊版的 `--send`、`--new-terminal`、`--name-of` 已經移除；打了會得到「已改成 feditor terminal send」之類的提示。

## 3. 協定

一行一筆文字，空行結束。第一行必須是 `FEDITOR2 <使用者名稱>`（開檔）或 `FEDITOR3 <使用者名稱>`（`send` 系列）；對不上就直接丟掉，網頁或別的使用者的 FEditor 亂送的資料不會被當成要求。

| 用戶端送的行 | 意思 |
|---|---|
| `wait` | 開檔要等檔案都關閉才回 `DONE` |
| `open⇥行⇥欄⇥路徑` | 要開的檔案（絕對路徑，行欄 0 表示沒指定） |
| `send⇥名稱` | 開始一個 send 要求；名稱可空 |
| `text⇥文字`、`key⇥按鍵` | 依序送出的內容（`\\ \n \r \t` 跳脫；文字每 4000 字元拆一行） |
| `paste` | 文字用括號貼上 |
| `delay⇥毫秒` | 貼上和後面的按鍵之間等多久（`--delay`）；沒有這行就依貼上的文字長度自動決定（200 毫秒 + 每字 1.5 毫秒，上限 8 秒） |
| `to⇥編號` | 用終端機識別編號指定目的地（`-t id:編號`，優先於名稱）；`lookup` 時是要查的編號 |
| `from⇥編號` | 送出者所在終端機的編號，要加前綴 |
| `new⇥名稱⇥shell⇥資料夾` | 先開新終端機（三個欄位都可空） |
| `lookup` | 只查 `to` 那個終端機的名稱，不送內容 |
| `list` | 只問現在有哪些終端機，不送內容 |
| `install⇥種類⇥名稱` | 開始一個 install 要求：種類是 `macro`、`preview`、`syntax`、`theme`，名稱是檔名的主檔名（副檔名由種類決定） |
| `body⇥內容` | install 的檔案內容，依序串起來（`\\ \n \r \t` 跳脫；每 4000 字元拆一行） |

| 伺服器回的行 | 意思 |
|---|---|
| `OK` | 成功 |
| `OK⇥資訊` | 成功，附帶資訊：開了新終端機或 `lookup` 時是名稱；`list` 時是清單（每行 `#編號⇥名稱⇥資料夾`） |
| `ERR⇥原因` | 失敗，原因直接顯示給使用者 |
| `DONE` | 只有 `wait`：檔案都關閉了 |

**版本相容**：`send` 系列用 `FEDITOR3` 開頭，不認得的舊版會把它當陌生資料丟掉，用戶端就知道對方太舊；新增的行（`to`、`from`、`new`、`lookup`）舊版也會直接忽略，但舊版會**照常送出內容**，所以要求新功能時對方一定要是新版。

## 4. 一個要求的旅程

以 `feditor terminal send --from -t 審查 "你好" -e` 為例：

```
1. cli.rs        解析 → SendArgs { terminal: 審查, items: [你好, Enter], from: true }
2. main.rs       resolve_from：讀環境變數 FEDITOR_TERMINAL → from_uid = 3
                 resolve_inputs：--stdin／--file 換成文字
3. single_instance::send   組成協定文字，連到埠，等回覆
4. 連線執行緒    讀成 SendRequest，丟進通道，喚醒畫面，等回覆（最多 8 秒）
5. handle_send   a. from_uid 找到名稱 → 在內容最前面插入 "[from 開發 #3 to 審查 #5] "（收件者找到之後才組得出來）
                 b. 依 -t（名稱，或 #編號）找到目的地（或先開新終端機）
                 c. send_input：shell 還沒開起來就先收在 pending_input
6. 回覆          OK（或 OK⇥名稱、ERR⇥原因）→ 用戶端印出名稱或錯誤、設結束碼
```

**開新終端機的細節**（`open_terminal`／`handle_send`）：

- 同名檢查在開之前做：`-t 名稱` 之後分不清就沒有意義。
- 資料夾沒指定時用**用戶端行程的目前資料夾**（相對路徑也以它為準），不是 FEditor 的。
- 新終端機開在新窗格並取得焦點，所以開完立刻 `focus_pane(原窗格)`，不搶走送出者的輸入焦點；也不呼叫視窗的 Focus／Minimized，和 `terminal send` 一致。
- 窗格放不下時回 `ERR`，不像在畫面上操作時只跳警告。

## 5. 終端機的識別

| 識別方式 | 穩定嗎 | 唯一嗎 | 用在哪 |
|---|---|---|---|
| 名稱（`-t`） | 使用者可以改名 | 不保證，可能重名 | 給人打指令 |
| 預設編號（`-t 2`） | 關掉再開會重用最小的空號 | 同一時間唯一 | 給人打指令 |
| **識別編號（uid，`-t id:編號`）** | 開的當下配一個，關掉也不重複使用 | 是 | 給程式用、`--from` 的前綴 |

**為什麼用 `id:7`，不是 `#7`**：`#` 在 PowerShell 和 bash（互動模式）裡出現在字的開頭就是註解，後面整行都會被丟掉，所以 `#7` 一定要加引號（`-t "#7"`；雙引號在 PowerShell、bash、cmd 都有效，單引號在 cmd 不行）。`id:7` 沒有任何 shell 的特殊字元，不用引號，所以文件和說明都用它；`#7` 仍然接受（`--from` 的前綴也顯示成 `#7`，方便人看）。`id:` 不分大小寫；`id:` 後面不是數字就當成名稱。`terminal name` 另外也接純數字（`terminal name 7`）。

### install：要使用者確認的請求

`feditor install` 和 `terminal` 子命令不同的地方，是**會改使用者的設定資料夾**，所以：

- **用戶端讀檔，伺服器不讀路徑**：命令列行程讀來源檔案（UTF-8、不超過 256 KB），把內容送過去；FEditor 不會依對方給的路徑去讀任何檔案。
- **畫面執行緒先檢查、再問使用者**：檔名只能是單純的名稱（不能有路徑、`..`、保留名稱），位置由種類固定（`macros/`、`previews/`、`syntax/`、`themes/`）；內容用 FEditor 自己的解析器驗過，壞的直接回 `ERR`，不打擾使用者。
- **對話框的預設按鈕是「取消」**：視窗會被叫到前面，使用者可能剛好在按 Enter，不能因此誤裝。內容和已安裝的一樣就不問，直接回 `OK`。
- **等的時間長**：回覆最多等 120 秒（`INSTALL_WAIT_SECS`），用戶端多等 10 秒；一次只問一個，前一個的對話框關了才輪到下一個。視窗在等待中關閉，用戶端馬上得到「已經關閉，沒有安裝」。
- **格式不對就整個丟掉**：不認得的種類、沒有 `install` 就先送 `body`、內容超過上限、一行長過 32 KB 被截斷（沒有換行結尾），都不回覆也不進畫面。

**uninstall** 是同一條路：`uninstall⇥種類⇥名稱`（沒有 `body`；送了就整個丟掉）。畫面執行緒只在設定資料夾裡找那個檔案（同樣的檔名規則、只認一般檔案與該種類的副檔名），找不到直接回 `ERR`；找到才跳確認對話框（預設「取消」，顯示路徑與內容開頭），同意才刪那一個檔案，並立刻重新載入該類（語法重載、配色清單重掃並套用、外掛重載、巨集重掃）。設定面板的移除鈕走同一個確認對話框，只是沒有指令在等回覆。

**為什麼環境變數放編號，不放名稱**：名稱可以雙擊改掉，shell 的環境變數卻改不了。放編號，名稱永遠在 FEditor 那邊現查（`--from` 的前綴、`terminal name`、`terminal list`），改名之後也正確。

FEditor 開每個終端機時設定兩個環境變數（`terminal.rs` 的 `spawn_with_env`）：

| 變數 | 內容 | 用途 |
|---|---|---|
| `FEDITOR_TERMINAL` | 這個終端機的 uid | `--from` 認出送出者 |
| `FEDITOR_PORT` | 這個 FEditor 用的埠 | 裡面下的 `feditor` 指令找到同一個 FEditor |

**前綴格式固定是 `[from 寄件人 #編號 to 收件者 #編號] `**，不隨介面語言變：收的一方常常是程式（Claude Code），格式穩定才好解析，也方便它用編號回覆。**帶上 `to`** 是因為 Codex 這類 Agent 的指令由背景常駐程序執行，環境變數 `FEDITOR_TERMINAL` 可能是舊值（例如別的終端機）；收件者那個編號是 FEditor 在送進去時才決定的，一定是對方真正所在的終端機。回覆時用 `--as id:5`（`to` 那個編號）明確指定寄件人，不再依賴環境變數。為什麼會是舊值、PowerShell 終端機怎麼自動修正，見 [Codex 與環境變數](codex-daemon-env.md)。

## 6. 埠的決定與測試

優先順序：

```
 --port 埠   >   環境變數 FEDITOR_PORT   >   預設 49731
```

- 預設埠 49731 在 IANA 的動態埠範圍（49152 起）內：連外連線偶爾可能剛好佔到。佔到時 FEditor 當成「連不上」，照常自己啟動，只是不會互相轉交（有測試）。
- 這台 Windows 的動態埠範圍是 1024–15000（`netsh int ipv4 show dynamicport tcp` 查得到），不受影響。
- `--port` 在 `main` 一開始就用 `single_instance::set_port` 設成全域值，之後所有溝通與新開的終端機都用它。

**同時跑兩個互不干擾的 FEditor（例如分支版與正式版）**：

```
feditor.exe --port 49732              ← 測試版，另起一個「世界」
```

在測試版的終端機裡下 `feditor` 指令會自動送到測試版（`FEDITOR_PORT` 被繼承）；不在裡面時要自己加 `--port 49732`。

## 7. 傳輸層的替代方案

目前用 **TCP 127.0.0.1 固定埠**。它的好處是一套程式碼三個平台通用，缺點是埠可能被佔、本機任何使用者和程式都連得到（只靠 `FEDITOR3 <使用者名稱>` 開頭擋）。

| 方式 | 平台 | 優點 | 缺點 |
|---|---|---|---|
| **TCP 固定埠**（現況） | 全部 | 一套程式碼；綁得到就是主角，沒有鎖檔；已有完整測試 | 埠可能被別的程式佔走；本機所有使用者都連得到；`--port` 才能多開 |
| **具名管道** `\\.\pipe\feditor-<使用者>` | Windows | 沒有埠衝突；預設只有同一使用者連得到；不經網路堆疊，防火牆不會詢問 | 標準庫沒有：要用 `windows-sys`（專案已有）自己寫，或加 `interprocess` |
| **Unix domain socket** `$XDG_RUNTIME_DIR/feditor.sock` | macOS、Linux | 標準庫直接支援（`UnixListener`）；檔案權限就是隔離 | 當掉會留下 socket 檔，要判斷是不是殭屍（連得上才算活著，否則刪掉重綁） |
| **Windows 的 AF_UNIX** | Windows 10 1803+ | 可和 Unix 共用同一套寫法 | 標準庫不支援，要靠 `uds_windows` 之類的套件；舊系統不能用 |
| 鎖檔＋輪詢檔案 | 全部 | 不需要任何 socket | 延遲高、要輪詢、`terminal send` 要等回覆很難做，不建議 |

**建議的路線**（另開分支做，不和 CLI 功能混在一起）：

```
1. 協定文字原樣保留，只換傳輸層（single_instance.rs 裡 TcpListener／TcpStream 的部分）
2. Windows → 具名管道；macOS、Linux → Unix domain socket
3. 管道名／socket 檔名帶「執行個體名稱」：--port 變成 --instance 名稱
   預設名稱 default；測試版用 --instance dev，不再需要挑埠
4. 使用者名稱的握手可以拿掉（管道與 socket 本來就只有同一使用者連得到）
5. 過渡期：新版同時監聽舊的 TCP 埠一陣子，舊版 FEditor 還能轉交進來
```

只想**降低撞埠機率**的最小改法：把預設埠換到動態範圍之外（例如 4 萬以下）。代價是已安裝的舊版連不上新版，兩邊要同時升級。

### 實際案例：repdf

同一位作者的 [repdf](https://github.com/codemee/repdf)（Python＋PySide6 的 PDF 工具）已經用「具名管道／Unix socket」做單一執行個體，沒有用埠。程式在它的 `src/repdf/desktop_open.py` 與 `early_open.py`。

| 項目 | repdf 的做法 |
|---|---|
| **通道** | Qt 的 `QLocalServer`／`QLocalSocket`：Windows 底層是具名管道，macOS、Linux 是 Unix domain socket |
| **隔離** | `UserAccessOption`：只有同一使用者連得到，不需要使用者名稱的握手 |
| **名稱** | `io.github.codemee.repdf-<家目錄路徑 sha256 的前 20 碼>`：不同使用者名稱不同，沒有埠要挑 |
| **誰是主角** | 暫存資料夾裡的鎖檔（`QLockFile`）。搶到鎖的才能 listen；搶不到的連上去交付後結束（最多重試 5 秒） |
| **殭屍 socket** | 搶到鎖之後才呼叫 `QLocalServer.removeServer(名稱)` 清掉舊檔再 listen，不需要判斷「連不連得上」 |
| **協定** | 一行 UTF-8 JSON（絕對路徑的陣列），上限 1 MB，收到後驗證都是絕對路徑才處理 |
| **快速路徑** | Windows 在載入 Qt 之前先用 ctypes 呼叫原生 API（`CreateFileW` 開 `\\.\pipe\<名稱>`、`WriteFile` 寫入，逾時用 `CancelIoEx` 取消）；成功就直接結束，失敗才走完整啟動 |

**和 FEditor 比較**

| | FEditor 現況 | repdf |
|---|---|---|
| 傳輸 | TCP 127.0.0.1 固定埠 | 具名管道／Unix socket |
| 多開隔離 | `--port` | 名稱由家目錄雜湊決定 |
| 同機其他使用者 | 靠 `FEDITOR3 <使用者名稱>` 開頭擋 | 系統權限 |
| 誰是主角 | 誰先綁到埠 | 鎖檔，再 listen |
| 回覆 | 有（`OK`／`ERR`，`terminal` 要等結果與結束碼） | 沒有，單向傳檔名 |

**可以借用的**

- **鎖檔加 `removeServer`**：解決上表「當掉會留下 socket 檔」的問題，比「連得上才算活著」簡單。
- **名稱規則**：用家目錄雜湊分開不同使用者；FEditor 再把 `--instance 名稱` 放進雜湊，就取代 `--port`。
- **Windows 原生管道的寫法**：`CreateFileW`、`WriteFile`、`CancelIoEx` 的流程，可以用專案已有的 `windows-sys` 在 Rust 對應寫出來。

**要注意的差異**

- **repdf 是單向的**：送完就走，不等回覆。FEditor 的 `terminal send` 需要雙向（回報找不到終端機、結束碼），所以不能只照抄「寫完就結束」，管道上還要讀回覆。
- **語言不同**：repdf 靠 Qt 現成的類別；FEditor 是 Rust，標準庫沒有具名管道，Windows 要自己用 `windows-sys` 寫，或加 `interprocess` 套件。

## 8. 已知限制

| 限制 | 原因 | 解法 |
|---|---|---|
| 已經開著的終端機沒有 `FEDITOR_TERMINAL` | 環境變數只在開 shell 的當下設定 | 重開那個終端機 |
| 工作階段還原的終端機 | 是全新的 shell，也拿到新的 uid | 不用處理：環境變數用的是新 uid |
| ssh、WSL 裡不一定帶得到環境變數 | 要看遠端怎麼接收環境變數 | 在遠端手動 `export`，或改用名稱 `-t` |
| 多個 FEditor 視窗（`-n`）只有一個收得到 | 只有佔住埠的那個在聽 | 用 `--port` 分開；或之後做 `--instance` |
| `--from` 的終端機在另一個 FEditor 視窗 | uid 只在各自的行程內唯一 | 回報「找不到送出者」，不會送出 |
| `terminal` 子命令等回覆最多 8 秒 | FEditor 正在顯示對話框時畫面執行緒不處理 | 關掉對話框再試 |

---

**相關文件**：[開發終端機需要知道的事](terminal-guide.md)｜[內部實作](internals.md)｜[README](../README.md)｜[English version](cli-ipc.en.md)
