# 命令列與單一執行個體的通訊

[English](cli-ipc.en.md)

這篇說明 `feditor` 命令列怎麼和**已經在執行的 FEditor** 溝通：開檔轉交和 `feditor terminal send|new|name|list` 都走同一條通道。使用方式請看 [README](../README.md)；這裡講為什麼這樣設計、協定長什麼樣、以及還有哪些替代做法。

## 目錄

1. [全貌](#1-全貌)
2. [命令列模式](#2-命令列模式)
3. [協定](#3-協定)
4. [一個要求的旅程](#4-一個要求的旅程)
5. [終端機的識別：編號、名稱、環境變數](#5-終端機的識別)
6. [執行個體名稱與測試](#6-執行個體名稱與測試)
7. [傳輸層](#7-傳輸層)
8. [已知限制](#8-已知限制)

---

## 1. 全貌

```mermaid
sequenceDiagram
    participant C as feditor terminal send …<br/>（命令列行程，馬上結束）
    participant T as 執行中的 FEditor<br/>背景執行緒（每個連線一條）
    participant U as 畫面執行緒
    C->>T: 本機 socket，一行文字
    T->>U: 讀請求 → 丟進通道 → 等回覆
    U->>U: handle_send()：找終端機、開終端機、送內容
    U-->>T: 處理結果
    T-->>C: OK 或 ERR
```

- **誰先搶到鎖檔誰就是主角**：鎖由系統在行程結束（含當掉）時放掉；主角在本機 socket 上監聽，細節見[第 7 節](#7-傳輸層)。
- **後來的行程**搶不到鎖，就連上去把要求交給主角；開檔交出去就結束，`terminal` 子命令等主角處理完才結束，才拿得到錯誤與結束碼。
- **UI 不在背景執行緒操作**：連線執行緒只負責收發，真正動終端機一律回到畫面執行緒（`terminal_pane.rs` 的 `handle_send`）。

## 2. 命令列模式

模式由**第一個參數**決定（`--instance`、`--port` 例外，可以放在它前面）：

| 第一個參數 | 做什麼 | 要等回覆 | 內容 |
|---|---|---|---|
| 檔案路徑、`-n`、`-w`… | 開檔；已有 FEditor 就轉交 | 只有 `-w` | `open` 行 |
| `-e 程式…`、`--open-terminal`（可以在 `-n`、`--cwd` 之後） | 開終端機分頁；已有 FEditor 就轉交，沒有就啟動 | 只等對方收到 | `cwd`＋`arg` |
| `terminal send` | 把文字、按鍵送進終端機 | 是 | `send` 加內容 |
| `terminal new` | 開新終端機，可順便送內容 | 是，回名稱 | `send`＋`new` |
| `terminal name 編號` | 用編號反查名稱 | 是，回名稱 | `send`＋`lookup`＋`to` |
| `terminal list` | 列出所有終端機 | 是，回清單 | `send`＋`list` |
| `install 種類 檔案` | 把巨集、預覽外掛、語法檔、配色檔、專案命令規則裝進設定資料夾 | 是，**等使用者在視窗裡按確認**（最多 2 分鐘） | `install`＋`body` |

解析在 `ui/src/cli.rs`，不碰畫面也不連線，所以可以單元測試。

### 子命令與檔名

`terminal` 放在第一個字（或只在最前面的 `--instance`、`--port` 之後）時**一律是子命令**，和目前資料夾裡有沒有同名的檔案無關。檔案存在與否會讓同一行指令的意思改變，腳本會因為某個資料夾剛好有同名檔案而悄悄壞掉，所以不這樣判斷。

| 你打的 | 結果 |
|---|---|
| `feditor terminal list` | 子命令 |
| `feditor ./terminal`、`feditor -- terminal` | 開叫 `terminal` 的檔案 |
| `feditor send`、`feditor a.txt terminal` | 都是檔名（只有第一個字的 `terminal` 是子命令；`send` 不是保留字） |
| 檔案總管、Finder、檔案管理員開檔 | 傳來的是完整路徑（`"feditor.exe" "%1"`、Apple Event、`.desktop` 的 `%F`），不會是單獨的 `terminal` |

macOS 的 Finder 是用 Apple Event 送路徑，程式直接呼叫 `parse_target`，**完全不經過命令列解析**。

舊版的 `--send`、`--new-terminal`、`--name-of` 已經移除；打了會得到「已改成 feditor terminal send」之類的提示。

## 3. 協定

一行一筆文字，空行結束。第一行必須是 `FEDITOR2 <使用者名稱>`（開檔）、`FEDITOR3 <使用者名稱>`（`send` 系列）或 `FEDITOR4 <使用者名稱>`（`-e`、`--open-terminal`）；對不上就直接丟掉，網頁或別的使用者的 FEditor 亂送的資料不會被當成要求。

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
| `install⇥種類⇥名稱` | 開始一個 install 要求：種類是 `macro`、`preview`、`syntax`、`theme`、`project`，名稱是檔名的主檔名（副檔名由種類決定） |
| `body⇥內容` | install 的檔案內容，依序串起來（`\\ \n \r \t` 跳脫；每 4000 字元拆一行） |

`FEDITOR4` 只有兩種行：`cwd⇥資料夾`、`arg⇥程式或參數`（一個一行，跳脫同上）。它能執行任何程式，所以只有本機 socket 認得，區網連線解析不出來；用新的開頭，是為了讓舊版整個丟掉，而不是只開一個 shell。

| 伺服器回的行 | 意思 |
|---|---|
| `OK` | 成功 |
| `OK⇥資訊` | 成功，附帶資訊：開了新終端機或 `lookup` 時是名稱；`list` 時是清單（每行 `#編號⇥名稱⇥資料夾`） |
| `ERR⇥原因` | 失敗，原因直接顯示給使用者 |
| `DONE⇥結束碼` | 只有 `wait`：檔案都關閉了，並帶上結束碼（見下面「`--wait` 與結束碼」）。舊版只回 `DONE`，用戶端當作 0 |

**版本相容**：`send` 系列用 `FEDITOR3` 開頭，不認得的舊版會把它當陌生資料丟掉，用戶端就知道對方太舊；新增的行（`to`、`from`、`new`、`lookup`）舊版也會直接忽略，但舊版會**照常送出內容**，所以要求新功能時對方一定要是新版。

### `--wait` 與結束碼

給 `git commit` 這類「叫編輯器、等它結束、看結束碼」的程式用：`git config --global core.editor "feditor --wait"`。

```text
沒有 FEditor 在執行：
  feditor --wait 檔案                        另外啟動的 FEditor（視窗）
  ├─ 搶到鎖檔 → 放掉（不當視窗）
  ├─ 啟動 feditor --instance 名稱 ─────────▶ 搶到鎖檔、開始接收
  └─ 重試轉交（每 100 毫秒，最多 15 秒）──▶ open ＋ wait
                                              │ 檔案的分頁都關了
  結束（結束碼）◀──────── DONE⇥碼 ────────────┘
```

- **為什麼不自己當視窗**：這個行程要在檔案關閉時結束，視窗卻要留著（還有別的分頁），兩件事不能由同一個行程做。已有 FEditor 在執行時，就是上圖後半段，不必啟動。
- **脫鉤**：另外啟動的視窗不繼承標準輸出入，Windows 還要先把這個行程的標準輸出入 handle 標成不可繼承。不然 git 的管線（或被重新導向的檔案）會被視窗握著，呼叫端等不到管線關閉。
- **啟動失敗或一直連不上**：這個行程自己當視窗（等不到檔案關閉，但至少能編輯）。

| 結束碼 | 什麼時候 |
|---|---|
| `0` | 檔案都關了：沒改、改了而且存了（包含在關閉對話框按「儲存」） |
| `1` | 帶著沒存的修改關掉（選了「不儲存」），呼叫端（git）會因此中止 |

**判斷方式**（`ui/src/wait_files.rs`）：不去攔每一條關閉分頁的路徑（關分頁、關窗格、關視窗、各種對話框）。每次看到某個檔案有未儲存的修改，就記下它在磁碟上的狀態（修改時間與大小）；分頁消失時狀態還一樣就是修改被丟掉，變了就是關閉前存了檔。這樣「在對話框按儲存」（存檔與關閉在同一個畫面更新裡）也不會誤判。

### 區網連線（`FEDITOR4`、`PAIR`，實驗）

設定面板打開「允許區網訊息」才會有的第二條入口（`ui/src/lan.rs`），**預設關閉**。和本機 socket 不同的地方：

```mermaid
sequenceDiagram
    participant C as 用戶端
    participant S as 伺服器
    S->>C: CHALLENGE 隨機數（32 個十六進位字元）、伺服器的識別碼（連上來就先送）
    C->>S: FEDITOR4 用戶端的識別碼、HMAC（十六進位）
    Note right of C: HMAC-SHA256(這一對的金鑰, 隨機數 ‖ 請求全文)
    C->>S: send、text、key、list、to、port 各行（欄位以 Tab 分隔）
    Note right of C: 和本機的 send 系列一樣，到空行結束
    S-->>C: OK、OK 加資訊、或 ERR 加原因（Tab 分隔）
```

| 項目 | 做法 |
|---|---|
| 配對 | 沒有配對過的機器不能送。每一對機器有一把只屬於它們的金鑰，存在通訊錄 `lan_machines.conf`（識別碼、名稱、金鑰，**不記位址**）；用戶端連上去後，用伺服器在 `CHALLENGE` 報上的識別碼查金鑰，查不到就在送出任何內容之前中止；伺服器用用戶端的識別碼查金鑰，查不到回 `ERR⇥沒有配對` |
| 認證 | 認證碼綁定隨機數與請求全文，所以不能重放（每個連線的隨機數不同）、內容被改過也驗不過；比對用定時比較，失敗時多等 1 秒再回 |
| 放行 | 用**允許清單**：只有 `send`（文字、按鍵、`paste`、`delay`、`-t 名稱` 或 `to` 編號）、`list`、`lookup`，以及 `port`（寄件端接收訊息的埠）。`open`、`wait`、`install`、`uninstall`、`new`、`from` 一律回 `ERR` |
| 來源 | 接收端用配對時認定的名稱加連線的來源位址填 `SendRequest.remote`，例如 `機器A@192.168.0.5`（寄件端的接收埠不是預設的 49800 時加 `:埠`），寄件端不能自己指定。**只有寄件端用了 `--from` 才加前綴**：`[from 機器A@192.168.0.5 #3 to 名稱 #編號] `（`#3` 是寄件端的終端機編號，供對方回覆）；沒用 `--from` 就和本機互傳一樣原樣送進去。是否加前綴只由寄件端的 `--from` 決定，接收端沒有開關（舊版的設定 `lan_prefix` 已移除，設定檔裡留著也會被略過） |
| 終端機 | 區網訊息的總開關開著，就能看到、送進這台所有的終端機（`App::handle_remote_send`）；沒有逐終端機的開關 |
| 連線限制 | 只接受私有網段（10/8、172.16/12、192.168/16）、`100.64.0.0/10`（Tailscale 等 VPN）、連結本地與本機的位址；同時最多 8 個連線；請求全文最多 1 MB、每行 32 KB、2000 行 |
| 加密 | **沒有**。內容在網路上是明文，只適合信任的網路（Tailscale 本身是加密的） |

**配對**（`PAIR`，不送任何內容）：

```mermaid
sequenceDiagram
    participant C as 用戶端
    participant S as 伺服器
    S->>C: CHALLENGE 隨機數、伺服器的識別碼
    C->>S: PAIR 用戶端識別碼、用戶端名稱（十六進位）、HMAC(配對碼, 隨機數, "pair", 識別碼, 名稱)
    S-->>C: OK（Tab）伺服器識別碼、伺服器名稱（十六進位）、新金鑰 XOR 密流、HMAC(配對碼, 隨機數, "r", …)
```

- **配對碼**是接收端按「新增配對」才產生的一次性密碼：20 個英數字（約 100 位元）、5 分鐘、最多 5 次嘗試、用過一次就作廢，只存在記憶體裡。
- **新金鑰不在網路上出現**：用 `HMAC(配對碼, 隨機數, "k", 用戶端識別碼)` 推導出的密流遮住（XOR）再傳；回覆另外帶一個知道配對碼才算得出的認證碼，用戶端先驗證它才解開金鑰，所以偽造的回覆沒有用。配對碼要夠長（不能用 6 位數），否則拿攔到的封包可以離線試。
- 配對成功後雙方各自把對方（識別碼、名稱、新金鑰）寫進自己的通訊錄；名稱被別台用了會自動加 `-2`、`-3`。同一個識別碼再配對一次是覆蓋（重新配對）。
- 通訊錄每次連線都重新讀，所以 `feditor machines remove` 馬上生效。

用戶端是 `feditor terminal send|list|name --host 位址[:埠]`（預設埠 49800，`lan::send_remote`）與 `feditor pair 位址 --code 配對碼`（`lan::pair`）。前面的 `FEDITOR2`／`FEDITOR3` 握手只存在於本機 socket；區網版不看使用者名稱。設計與還沒做的部分見[設計提案](lan-messaging.md)。

## 4. 一個要求的旅程

以 `feditor terminal send --from -t 審查 "你好" -e` 為例：

```
1. cli.rs        解析 → SendArgs { terminal: 審查, items: [你好, Enter], from: true }
2. main.rs       resolve_from：讀環境變數 FEDITOR_TERMINAL → from_uid = 3
                 resolve_inputs：--stdin／--file 換成文字
3. single_instance::send   組成協定文字，連到 socket，等回覆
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
- 目的地是管理員終端機時回 `ERR`，什麼都不送（見[管理員終端機](elevated-terminal.md#4-安全模型)）。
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
- **畫面執行緒先檢查、再問使用者**：檔名只能是單純的名稱（不能有路徑、`..`、保留名稱），位置由種類固定（`macros/`、`previews/`、`syntax/`、`themes/`、`project-commands/`）；內容用 FEditor 自己的解析器驗過，壞的直接回 `ERR`，不打擾使用者。專案命令規則決定會執行哪些程式，所以對話框另外列出全部的命令，以及偵測工具時自動執行的命令。
- **對話框的預設按鈕是「取消」**：視窗會被叫到前面，使用者可能剛好在按 Enter，不能因此誤裝。內容和已安裝的一樣就不問，直接回 `OK`。
- **等的時間長**：回覆最多等 120 秒（`INSTALL_WAIT_SECS`），用戶端多等 10 秒；一次只問一個，前一個的對話框關了才輪到下一個。視窗在等待中關閉，用戶端馬上得到「已經關閉，沒有安裝」。
- **格式不對就整個丟掉**：不認得的種類、沒有 `install` 就先送 `body`、內容超過上限、一行長過 32 KB 被截斷（沒有換行結尾），都不回覆也不進畫面。

**uninstall** 是同一條路：`uninstall⇥種類⇥名稱`（沒有 `body`；送了就整個丟掉）。畫面執行緒只在設定資料夾裡找那個檔案（同樣的檔名規則、只認一般檔案與該種類的副檔名），找不到直接回 `ERR`；找到才跳確認對話框（預設「取消」，顯示路徑與完整內容），同意才刪那一個檔案，並立刻重新載入該類（語法重載、配色清單重掃並套用、外掛重載、巨集重掃、專案命令規則重讀）。設定面板的移除鈕走同一個確認對話框，只是沒有指令在等回覆。

**為什麼環境變數放編號，不放名稱**：名稱可以雙擊改掉，shell 的環境變數卻改不了。放編號，名稱永遠在 FEditor 那邊現查（`--from` 的前綴、`terminal name`、`terminal list`），改名之後也正確。

FEditor 開每個終端機時設定兩個環境變數（`terminal.rs` 的 `spawn_with_env`）：

| 變數 | 內容 | 用途 |
|---|---|---|
| `FEDITOR_TERMINAL` | 這個終端機的 uid | `--from` 認出送出者 |
| `FEDITOR_INSTANCE` | 這個 FEditor 的執行個體名稱 | 裡面下的 `feditor` 指令找到同一個 FEditor |

**前綴格式固定是 `[from 寄件人 #編號 to 收件者 #編號] `**，不隨介面語言變：收的一方常常是程式（Claude Code），格式穩定才好解析，也方便它用編號回覆。**帶上 `to`** 是因為 Codex 這類 Agent 的指令由背景常駐程序執行，環境變數 `FEDITOR_TERMINAL` 可能是舊值（例如別的終端機）；收件者那個編號是 FEditor 在送進去時才決定的，一定是對方真正所在的終端機。回覆時用 `--as id:5`（`to` 那個編號）明確指定寄件人，不再依賴環境變數。為什麼會是舊值、PowerShell 終端機怎麼自動修正，見 [Codex 與環境變數](codex-daemon-env.md)。

## 6. 執行個體名稱與測試

通訊管道是**本機 socket**（見[第 7 節](#7-傳輸層)），一個 FEditor 對應一個「執行個體名稱」，優先順序：

```
 --instance 名稱   >   環境變數 FEDITOR_INSTANCE   >   舊的 --port／FEDITOR_PORT   >   預設 default
```

- 名稱只能用英數、`-`、`_`，1 到 32 個字元（它會變成檔名的一部分），解析在 `cli.rs` 的 `parse_instance`。
- `--instance` 在 `main` 一開始就用 `single_instance::set_instance` 設成全域值，之後所有溝通與新開的終端機都用它。
- **舊的 `--port 埠`、`FEDITOR_PORT` 還能用**：對應成 `port-埠`；舊的預設埠 49731 對應到 `default`，因為舊版開的終端機帶著 `FEDITOR_PORT=49731`，對到別的名稱的話，裡面的 `feditor` 就找不到現在的視窗（有測試）。

**同時跑兩個互不干擾的 FEditor（例如分支版與正式版）**：

```
feditor.exe --instance dev            ← 測試版，另起一個「世界」
```

在測試版的終端機裡下 `feditor` 指令會自動送到測試版（`FEDITOR_INSTANCE` 被繼承）；不在裡面時要自己加 `--instance dev`。

## 7. 傳輸層

**現況：本機 socket，不佔網路埠。** 三個平台共用同一套程式（`ui/src/single_instance.rs`）：

| 平台 | 實作 |
|---|---|
| Linux、macOS | Unix domain socket（標準庫的 `UnixListener`／`UnixStream`） |
| Windows | AF_UNIX socket（`uds_windows` 套件，API 與標準庫相同） |

**檔案放在哪裡**：`feditor-<使用者>-<執行個體名稱>.sock`（socket）與 `.lock`（鎖檔），放在 Linux 的 `$XDG_RUNTIME_DIR`（只有自己讀得到），沒有的話（以及 Windows、macOS）放系統的暫存資料夾（每個使用者各自一個）。

**誰是主角**：先用鎖檔決定。

```
1. 開鎖檔，try_lock                搶不到 → 已經有主角，連它的 socket 轉交
2. 搶到：刪掉舊的 socket 檔        有鎖才動 socket 檔，留著的一定是上次當掉的殘骸
3. bind、listen；socket 權限 0600   （Unix）
```

鎖由系統在行程結束（含當掉）時放掉，所以不會有殘留的鎖，也不需要判斷「連不連得上」才知道 socket 是不是殭屍。

**隔離**：socket 檔在使用者自己的資料夾、權限 0600，同一台機器的其他使用者連不到；協定第一行的 `FEDITOR2／FEDITOR3 <使用者名稱>` 只是再擋一層別的程式亂送的資料，**不是認證**。

**歷史**：舊版（0.14.2 以前）用 `TCP 127.0.0.1:49731`，缺點是埠可能被別的程式佔走、本機任何使用者與程式都連得到。改成本機 socket 之後沒有埠衝突，`--port` 也被 `--instance` 取代（保留舊寫法的對應，見第 6 節）。

### 為什麼不是具名管道

Windows 也可以用具名管道（`\\.\pipe\feditor-<使用者>`），但標準庫沒有，要用 `windows-sys` 自己寫或加 `interprocess`。AF_UNIX 讓三個平台共用同一套寫法，所以選它；缺點是需要 Windows 10 1803 以上。

### 往區網延伸要注意什麼

完整的評估與分階段做法見[設計提案：區網內送訊息給別台機器的 FEditor](lan-messaging.md)，下面只是摘要。

現在的設計**只在本機**：沒有網路監聽，也沒有真正的認證（socket 檔的權限才是隔離）。要送訊息到區網內別台機器的 FEditor，不能把這個 socket 直接對外，要另外加一個**帶認證的網路監聽**，本機的 socket 原樣保留：

- **預設關閉、使用者明確開啟**：`send` 能把文字與 Enter 送進終端機，等於在那台機器上執行指令。
- **只開放安全的子命令**：`send`、`list`、`name` 可以；`open`（路徑是本機路徑）、`install`、`uninstall`（會改設定資料夾）要直接拒絕。
- **要真正的認證與加密**（配對碼或共用金鑰、TLS 或 Noise）；現在的使用者名稱握手在區網上可以偽造。
- **定址要加機器**：`-t 機器名/名稱`，`[from 寄件人 #編號 to …]` 前綴也要帶機器名。

### 實際案例：repdf

同一位作者的 [repdf](https://github.com/codemee/repdf)（Python＋PySide6 的 PDF 工具）也用本機 socket 做單一執行個體。程式在它的 `src/repdf/desktop_open.py` 與 `early_open.py`。

| 項目 | repdf 的做法 |
|---|---|
| **通道** | Qt 的 `QLocalServer`／`QLocalSocket`：Windows 底層是具名管道，macOS、Linux 是 Unix domain socket |
| **隔離** | `UserAccessOption`：只有同一使用者連得到，不需要使用者名稱的握手 |
| **名稱** | `io.github.codemee.repdf-<家目錄路徑 sha256 的前 20 碼>`：不同使用者名稱不同，沒有埠要挑 |
| **誰是主角** | 暫存資料夾裡的鎖檔（`QLockFile`）。搶到鎖的才能 listen；搶不到的連上去交付後結束（最多重試 5 秒） |
| **殭屍 socket** | 搶到鎖之後才呼叫 `QLocalServer.removeServer(名稱)` 清掉舊檔再 listen |
| **協定** | 一行 UTF-8 JSON（絕對路徑的陣列），上限 1 MB，收到後驗證都是絕對路徑才處理 |
| **快速路徑** | Windows 在載入 Qt 之前先用 ctypes 呼叫原生 API（`CreateFileW` 開 `\\.\pipe\<名稱>`、`WriteFile` 寫入，逾時用 `CancelIoEx` 取消）；成功就直接結束，失敗才走完整啟動 |

**和 FEditor 比較**

| | FEditor | repdf |
|---|---|---|
| 傳輸 | Unix domain socket／AF_UNIX | 具名管道／Unix socket（Qt 包好） |
| 多開隔離 | `--instance 名稱` | 名稱由家目錄雜湊決定 |
| 同機其他使用者 | socket 檔放自己的資料夾、權限 0600 | 系統權限 |
| 誰是主角 | 鎖檔，再 listen（同 repdf） | 鎖檔，再 listen |
| 回覆 | 有（`OK`／`ERR`，`terminal` 要等結果與結束碼） | 沒有，單向傳檔名 |

兩邊的鎖檔加「搶到鎖才清舊 socket」做法相同。repdf 是單向的，送完就走；FEditor 的 `terminal send` 需要雙向（回報找不到終端機、結束碼），所以連上去之後還要讀回覆。

## 8. 已知限制

| 限制 | 原因 | 解法 |
|---|---|---|
| 已經開著的終端機沒有 `FEDITOR_TERMINAL` | 環境變數只在開 shell 的當下設定 | 重開那個終端機 |
| 工作階段還原的終端機 | 是全新的 shell，也拿到新的 uid | 不用處理：環境變數用的是新 uid |
| ssh、WSL 裡不一定帶得到環境變數 | 要看遠端怎麼接收環境變數 | 在遠端手動 `export`，或改用名稱 `-t` |
| 多個 FEditor 視窗（`-n`）只有一個收得到 | 只有搶到鎖檔的那個在聽 | 用 `--instance 名稱` 分開 |
| `--from` 的終端機在另一個 FEditor 視窗 | uid 只在各自的行程內唯一 | 回報「找不到送出者」，不會送出 |
| `-n` 加 `--wait` 時 `--wait` 不生效 | `-n` 開的視窗就是這個行程本身，沒有別的行程能在檔案關閉時單獨結束 | 要等檔案關閉就不要加 `-n` |
| `terminal` 子命令等回覆最多 8 秒 | FEditor 正在顯示對話框時畫面執行緒不處理 | 關掉對話框再試 |

---

**相關文件**：[開發終端機需要知道的事](terminal-guide.md)｜[內部實作](internals.md)｜[README](../README.md)｜[English version](cli-ipc.en.md)
