# 管理員終端機：設計與實作

[English](elevated-terminal.en.md)

按住 Ctrl 點「新增終端機」，開出一個以**系統管理員身分**執行 shell 的終端機（只有 Windows）。它是**應急用**的：臨時需要最高權限（改系統設定、裝服務、讀寫受保護的資料夾）時開一個，用完關掉。所以它刻意不做成常態功能：不記進工作階段、重開之後不復原、不提供「預設以管理員開啟」。

![左邊是管理員終端機，右邊是一般終端機；同樣的 `net session`，管理員顯示清單是空的，一般權限顯示存取被拒](images/elevated-terminal.png)

使用方式見 [README 的終端機一節](../README.md#終端機)；這篇講為什麼這樣做、怎麼做、安全上做了什麼與沒做什麼。

## 1. 為什麼不能直接開

| 事實 | 影響 |
|---|---|
| shell 是 FEditor 自己建立的 ConPTY 的子程序，權限繼承自 FEditor | FEditor 是一般權限，shell 就是一般權限 |
| Windows 不允許一般權限的程序用 ConPTY 直接建立管理員權限的子程序 | 提升權限一定要經過 UAC |
| UAC 只能用來**啟動一個新程序**，沒辦法把一個既有的 shell 升級 | 新程序和 FEditor 之間要自己接資料 |

所以做法是：FEditor 以系統管理員身分再啟動一份自己（helper），由 helper 在它那邊開 ConPTY 和 shell，再把輸入輸出轉給 FEditor 的終端機畫面。

## 2. 全貌

```
 FEditor (normal)                                  helper (administrator)
 +----------------------------+                    +----------------------------+
 | terminal pane (Terminal)   |  1. runas + UAC    | feditor.exe                |
 |   RemotePty                | -----------------> |   --elevated-host          |
 |     reader / writer threads|                    |   ConPTY + shell (in a Job)|
 |                            |  2. connect, Hello |                            |
 |                            | <----------------- |                            |
 |                            |  3. Spawn          |                            |
 |                            | -----------------> |                            |
 |                            |  4. Started(pid)   |                            |
 |                            | <----------------- |                            |
 |                            |  Input / Resize    |                            |
 |                            | -----------------> |                            |
 |                            |  Output / Exited   |                            |
 |                            | <----------------- |                            |
 +----------------------------+  (local socket)    +----------------------------+
```

| 步驟 | 誰做 | 做什麼 |
|---|---|---|
| 1 | FEditor | 在暫存資料夾開本機 socket（檔名帶隨機的一次性代碼），用 `ShellExecuteExW` 的 `runas` 啟動 `feditor.exe --elevated-host <socket> <代碼>`，Windows 彈出 UAC |
| 2 | helper | 連回 socket，送出 `Hello(代碼)` |
| 3 | FEditor | 比對代碼，送出 `Spawn`（要開的 shell、資料夾、環境變數、大小） |
| 4 | helper | 開 ConPTY 與 shell，回報 `Started(程序編號)`，之後原樣轉送輸入輸出 |
| 結束 | 任一邊 | shell 結束時 helper 送 `Exited(結束碼)` 後自己結束；FEditor 關掉終端機或斷線時，helper 結束、shell 跟著被殺 |

等 UAC 在背景執行緒進行，畫面顯示說明文字，不會卡住；使用者按「否」、helper 在連上之前就結束、或等超過 2 分鐘，都會顯示原因。

## 3. 元件

| 檔案 | 角色 |
|---|---|
| `ui/src/elevated_proto.rs` | 傳輸格式（訊框、訊息、一次性代碼）。沒有平台相關的程式，可單元測試 |
| `ui/src/elevated_host.rs` | helper：連回 socket、開 ConPTY 與 shell、轉送資料；shell 放在 Job 物件裡 |
| `ui/src/remote_pty.rs` | 畫面端：`RemotePty` 實作 `alacritty_terminal` 的 `EventedPty`，讓事件迴圈把 helper 當成一般的偽終端機 |
| `ui/src/elevate.rs` | 向使用者要權限：開 socket、`runas`、等連線、逾時與取消的處理 |
| `ui/src/terminal.rs` | `prepare_shell`（一般與管理員終端機共用）、`Terminal::spawn_elevated` |
| `ui/src/terminal_pane.rs` | `step_elevated`（每一幀推進一步）、`admin_accent`（強調色）、外框 |
| `ui/src/pane_ops.rs`、`ui/src/icons.rs` | 分頁標籤的強調色、盾牌圖示（`Icon::Shield`） |
| `ui/src/tabs.rs` | 工作階段記錄時略過管理員終端機 |

### 傳輸格式

每個訊息是一個訊框：`類型（1 位元組）｜長度（4 位元組，小端）｜內容`，內容上限 1 MiB；超過上限、不認得的類型、長度對不上都視為錯誤。

| 訊息 | 方向 | 內容 |
|---|---|---|
| `Hello` | helper → FEditor | 16 位元組一次性代碼 |
| `Spawn` | FEditor → helper | 程式、參數、起始資料夾、環境變數、大小 |
| `Started` | helper → FEditor | shell 的程序編號（FEditor 用來查它底下有沒有程式在跑） |
| `Failed` | helper → FEditor | 開不了 shell 的原因 |
| `Input` / `Resize` | FEditor → helper | 使用者輸入、視窗大小 |
| `Output` | helper → FEditor | shell 輸出（含跳脫序列，原樣轉送） |
| `Exited` | helper → FEditor | 結束碼 |

### 為什麼自己寫 `EventedPty`

事件迴圈只認 `EventedPty`。`alacritty_terminal` 把「在另一條執行緒讀寫、有資料時通知事件迴圈」的部分放在私有的 `blocking` 模組，借不來，所以照同樣的做法自己做一份：

- **輸出**：讀取執行緒把 socket 收到的資料放進佇列，用 `polling` 的 IOCP 擴充（`CompletionPacket`）通知事件迴圈。讀取端「現在沒有資料」要回 0 個位元組，不是錯誤。
- **背壓**：佇列超過 1 MiB 就暫停從 socket 收，程式狂噴輸出時不會吃掉無限的記憶體。
- **輸入**：寫入執行緒依序送出輸入與調整大小，永遠馬上收下，事件迴圈不會被卡住。
- **結束**：shell 在事件迴圈登記之前就結束時，登記當下補發通知。

## 4. 安全模型

| 威脅 | 做法 |
|---|---|
| helper 變成「任何人都能叫它執行指令的管理員後門」 | helper **只連出去一次**，不聽任何連線；要執行什麼完全由建立它的 FEditor 決定 |
| 別的程式冒充 helper 連上來 | 連上來的第一個訊息必須帶一次性代碼，FEditor 用固定時間比對（不因第幾個位元組不同而快慢不同）；不符就拒絕 |
| 管理員程序沒人管 | shell 放在設了「Job 關閉就殺掉」的 Job 物件裡；helper 結束、連線斷掉，shell 和它開的程式一起結束 |
| 悄悄提升權限 | 每開一個管理員終端機都會彈一次 UAC，使用者按「是」才會開 |
| 亂送的資料 | 訊框長度有上限，不認得的類型與格式錯誤一律斷線，不嘗試猜 |
| 提權的終端機被忘在背景 | 分頁用盾牌、強調色的標籤與整圈強調色的框線標示，名稱後面加「（管理員）」 |

### 沒有防的事（已知缺口）

- **同一使用者的其他程式**：一次性代碼放在 socket 的檔名裡，同一個帳號的其他程式看得到。它們可以搶在真的 helper 之前連上來**冒充**，讓管理員終端機顯示它們偽造的內容；但這不會讓它們得到管理員權限（真的 helper 不接受任何指令）。可以加強的做法：把 socket 放在只有自己能進的資料夾、用 `SIO_AF_UNIX_GETPEERPID` 確認連上來的是剛啟動的那個程序。
- **能注入 FEditor 的程式**：能操控 FEditor 的程式，就能對管理員終端機送輸入。這是「在一般權限的視窗裡操作管理員 shell」這個設計本身的代價。
- **UAC 要求輸入另一個管理員的帳號密碼時**：helper 是另一個使用者，連不到原使用者的暫存資料夾，會顯示逾時或連線錯誤。沒有測過。

## 5. 限制

| 項目 | 說明 |
|---|---|
| 只有 Windows | 其他系統按住 Ctrl 點擊就是一般的新增終端機 |
| 不記錄、不復原 | 應急用：管理員終端機不進工作階段，重開 FEditor 後不會出現，也不會變成一般權限的終端機回來 |
| `feditor` 指令開不了需要管理員的檔案 | 管理員終端機裡的 `feditor 檔案` 會把路徑交給一般權限的 FEditor，由它讀寫檔案，所以只有管理員能讀寫的檔案會失敗（存取被拒）。想編輯這類檔案，用 `--instance admin` 另外以管理員身分開一個 FEditor |
| UAC 逾時 | 等 2 分鐘還沒按就放棄並結束 helper |

## 6. 測試

| 範圍 | 怎麼測 |
|---|---|
| 傳輸格式 | `cargo test -p feditor elevated_proto` |
| helper（沒提升權限的情況，驗證資料怎麼走） | `cargo test -p feditor elevated_host` |
| 畫面端經由 helper 連線跑 shell、結束與清理 | `cargo test -p feditor elevated_terminal_tests` |
| 工作階段略過管理員終端機 | `cargo test -p feditor administrator_terminals` |
| 真的以管理員身分執行 | 手動：`--instance test` 開新建置，按住 Ctrl 點「新增終端機」，在裡面輸入 `net session`（管理員顯示「清單是空的」，一般權限是「存取被拒」） |

自動測試裡的 helper 是同一個程序的另一條執行緒，沒有提升權限；UAC 與管理員權限只能手動驗證。

## 7. 日後可以做

- 用 `SIO_AF_UNIX_GETPEERPID` 驗證連上來的程序，補上「同一使用者冒充 helper」的缺口。
- 讓管理員終端機裡的 `feditor` 指令自動轉給管理員版的 FEditor 實例。
- 改成由 helper 代為讀寫檔案，讓一般權限的編輯器也能存管理員才能寫的檔案（工程量大，目前沒有計畫）。
