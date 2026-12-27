# 系統的預設終端機：設計與實作

[English](default-terminal.en.md)

設定面板「終端機」的「系統終端機 → 設為系統的預設終端機」讓從 FEditor 以外啟動的終端機程式在 FEditor 的分頁裡執行。怎麼用見 [README](../README.md)，這裡說明做法與限制。支援 Windows（x64）、macOS 與 Linux。

| 檔案 | 內容 |
|---|---|
| `ui/src/default_terminal.rs` | 向系統登記、還原、查詢（Windows 的登錄檔、macOS 的 Launch Services） |
| `ui/src/default_terminal_linux.rs` | 同上，Linux 的 `.desktop`、`xdg-terminals.list` 與 `kdeglobals` |
| `ui/src/handoff.rs` | Windows：接收系統交過來的程式（COM 伺服器） |
| `ui/src/remote_pty.rs` 的 `RemotePty::from_handoff` | Windows：把收到的管道包成終端機用的偽終端機 |
| `ui/src/macos_open.rs`、`ui/src/ssh_url.rs` | macOS：接收檔案與 `ssh://` 網址；檢查網址 |
| `ui/src/terminal_pane.rs` 的 `adopt_program`、`run_file_in_terminal`、`connect_ssh`、`run_from_command_line` | 開成分頁 |

**有沒有開著以系統的登記為準**，不記在 `settings.conf`：使用者之後在系統設定改用別的終端機，FEditor 下次啟動不會搶回來。

## 1. Windows

### 1.1 流程

程式需要主控台時，系統的 `conhost.exe` 先查 `HKCU\Console\%%Startup`，再一路把工作交出去：

```mermaid
sequenceDiagram
    participant C as conhost.exe（系統）
    participant O as OpenConsole.exe（Windows Terminal 附的）
    participant F as FEditor
    C->>O: IConsoleHandoff（DelegationConsole 登記的類別）
    O->>F: ITerminalHandoff3（DelegationTerminal 登記的類別）
    F-->>O: 兩條管道的另一頭（輸入、輸出）
    F->>O: signal 管道：看得見、視窗大小
    O->>F: 程式的輸出（VT 序列）
```

程式這時已經在執行，FEditor 只是把畫面接過來。關掉分頁時 `signal` 管道跟著關閉，OpenConsole 就會像關掉主控台視窗那樣結束裡面的程式。

任何一步失敗（FEditor 被刪了、Windows Terminal 移除了、版本不合），`conhost.exe` 都會退回自己開傳統的主控台視窗，不會讓程式打不開。FEditor 收下程式之後就不會再退回了：這時關掉分頁或 FEditor，程式也跟著結束。

打開開關時，寫登錄檔的途中失敗，或寫好了但 FEditor 沒辦法開始接收，都會還原成原本的設定並說明原因。

### 1.2 寫了哪些登錄值（都在目前使用者底下）

| 位置（`HKCU`） | 內容 |
|---|---|
| `Software\Classes\CLSID\{D1935937-…}\LocalServer32` | FEditor 沒在執行時，COM 用這一行啟動它（`--default-terminal-host`）。每次啟動更新成目前的位置 |
| `Console\%%Startup` 的 `DelegationTerminal` | FEditor 的類別 |
| `Console\%%Startup` 的 `DelegationConsole` | Windows Terminal 的 OpenConsole 類別 |
| `Software\FEditorDefaultTerminal` | 原本的兩個值，取消時還原後刪掉 |

### 1.3 為什麼需要 Windows Terminal

- FEditor 已經內嵌 `OpenConsole.exe`（見[實作細節](internals.md)的「隨附 ConPTY」），但它登記用的類別編號和 Windows Terminal 正式版相同，自己再登記一次會和使用者的 Windows Terminal 互相干擾。
- 跨程序傳遞控制代碼還需要介面轉接元件 `OpenConsoleProxy.dll`，NuGet 的 ConPTY 套件沒有附。

這兩樣 Windows Terminal 都會登記，Windows 11 又內建它，所以直接沿用。設定時會檢查有沒有，以及是不是支援 `ITerminalHandoff3` 的版本。

### 1.4 限制

| 限制 | 原因 |
|---|---|
| 以系統管理員身分執行的程式仍用原本的主控台視窗 | 提升權限的程序不採用使用者自己登記的 COM 類別 |
| Windows「設定」的預設終端機清單不列出 FEditor | 那份清單只收套件（MSIX）格式的程式 |
| 沒有 `FEDITOR_TERMINAL` 等環境變數、不知道目前資料夾 | 程式不是 FEditor 啟動的。shell 自己回報資料夾時仍然會顯示 |
| 不記進工作階段 | 重開 FEditor 時不該自己把那個程式再執行一次 |
| 不是 shell 的程式（例如 `python.exe`），關分頁會先確認 | 程式本身就是「正在執行的程式」 |

## 2. macOS

### 2.1 執行檔案

macOS 沒有「預設終端機」這個設定。能設定的是「執行這個檔案」由哪個 App 負責：用 Launch Services 把下面兩種類型的 **Shell 角色**設成 FEditor，和「編輯」的角色分開，所以不影響其他檔案。

| 類型 | 檔案 |
|---|---|
| `com.apple.terminal.shell-script` | `.command`、`.tool` |
| `public.unix-executable` | 沒有副檔名、有執行權限的檔案 |

原本的處理程式記在設定資料夾的 `default-terminal-backup.txt`，取消時還原（沒有記錄就還原成系統的「終端機」）。這兩種類型和下面的 `ssh://` 有一個設定失敗時，其他的也會換回去。

**為什麼執行前要問**：Finder 的「雙按」和「打開方式 → FEditor」送來的事件完全一樣，而 FEditor 本來是編輯器，想看內容的人不該因此把程式跑起來。命令列的 `feditor 檔案` 一律是編輯。

詢問框的「一律執行，不再詢問」或設定面板取消「執行前先詢問」（`settings.conf` 的 `default_terminal_ask = false`）之後就直接執行；這時要編輯這類檔案，改用「開啟檔案」或 `feditor 檔案`。

指名要開「終端機」App 的程式（`open -a Terminal`）不受影響。

### 2.2 `ssh://` 網址

`Info.plist` 宣告支援 `ssh`，但排名（`LSHandlerRank`）是 `None`：不然沒有打開開關，macOS 也會在 FEditor 啟動過之後把 `ssh://` 換給它。開關打開時用 Launch Services 把它的處理程式設成 FEditor，備份與還原和檔案類型一起做。舊版設定的預設終端機沒有接手 `ssh://`，升級後第一次啟動會補上，只補一次，而且只在原本是系統的「終端機」（或沒有指定）時才換；你選了別的程式就不動。

點連結之後先列出主機、使用者與連接埠，按「連線」才開終端機分頁，在 shell 裡執行 `ssh -p 連接埠 -- 使用者@主機`。在 shell 裡執行，連不上時才看得到原因。Markdown 預覽裡的 `ssh://` 連結走同一套流程與檢查，三個平台都一樣，也不需要打開這個開關。

網頁也能送出這種連結，預覽的文件也可能是別人寫的，所以把內容當成不可信的輸入：

| 做法 | 防什麼 |
|---|---|
| 每次都問，不受「執行前先詢問」影響 | 點了連結就連到不認識的主機 |
| 主機只收英數字與 `.`、`_`、`-`（或 IPv6 位址），使用者多收 `+`、`@`；有其他字元就整個不接受 | shell 指令注入，包括 `~/.ssh/config` 的 `ProxyCommand %h` 這類設定（CVE-2023-51385） |
| 不能以 `-` 開頭 | 被 ssh 當成選項，例如 `-oProxyCommand=…` |
| 只用使用者、主機、連接埠；密碼與路徑忽略 | 其他部分夾帶內容 |

### 2.3 Finder 的「在 FEditor 終端機開啟」

不屬於這個開關，由設定面板「介面」頁的「加入右鍵選單」控制（`ui/src/shell_integration.rs`）。它是 `~/Library/Services/FEditor-Terminal.workflow`，對選到的每個資料夾執行 `feditor --open-terminal --cwd=資料夾`。

## 3. Linux

### 3.1 流程

桌面不會把執行中的程式交過來，而是執行「預設終端機」的指令，把程式接在 `-e` 後面，所以 FEditor 要先有這種用法：

```text
feditor --open-terminal [--cwd=資料夾] [-e 程式 參數…]
```

已經有 FEditor 在執行就交給它開分頁，沒有就由這個行程開視窗。參數一個一個原樣傳過去，不經過 shell；只有整個命令寫成一個字串（`-e "vim a.txt"`）又找不到叫這個名字的程式時，才和 xterm 一樣交給 `/bin/sh`。程式結束，分頁就關掉。傳輸格式見[命令列與單一執行個體的通訊](cli-ipc.md)。

### 3.2 寫了哪些檔案（都在目前使用者底下）

| 位置 | 內容 |
|---|---|
| `~/.local/share/applications/feditor-terminal.desktop` | 宣告自己是終端機（`TerminalEmulator`、`X-TerminalArgExec=-e`）。每次啟動更新成目前的位置；`TryExec` 讓 FEditor 被刪掉之後，`xdg-terminal-exec` 自動改用下一個終端機 |
| `~/.local/share/xdg-terminals/feditor-terminal.desktop` | 內容同上。舊版 `xdg-terminal-exec`（Ubuntu 24.04 套件庫的是 2023 年版）只在這裡找 |
| `~/.config/xdg-terminals.list` | 把上面那個檔案排在第一行，原本的留在後面 |
| `~/.config/<桌面>-xdg-terminals.list` | 同上，已經有這個檔案才改（它會蓋過通用的那份） |
| `~/.config/kdeglobals` 的 `[General]` | 只有在 KDE 才寫：`TerminalApplication`、`TerminalService` |
| 設定資料夾的 `default-terminal-backup.txt` | KDE 原本的兩個值，取消時還原後刪掉 |

`feditor-terminal.desktop` 和編輯器的 `feditor.desktop` 分開，而且只有開著時才存在：`xdg-terminal-exec` 在使用者沒有指定終端機時會自己挑一個，不該因為裝了 FEditor 就挑到它。

取消時只拿掉自己寫的。使用者之後改選別的終端機，FEditor 就不再是第一個，啟動時不會搶回來，取消時也不動他選的。

### 3.3 各桌面的差異

| 桌面 | 情形 |
|---|---|
| 有 `xdg-terminal-exec` 的桌面（Ubuntu 25.04 起內建） | Ctrl+Alt+T（Ubuntu）與 `Terminal=true` 的程式都用 FEditor。這是[提案中的規格](https://github.com/Vladimir-csp/xdg-terminal-exec) |
| 沒有 `xdg-terminal-exec` 的桌面 | 沒有共同的設定可以寫，勾選時會請你先安裝 |
| Ubuntu 24.10 以前的 Ctrl+Alt+T | 看系統的 `x-terminal-emulator`，要系統管理員才能改，所以 FEditor 不自動改。指令在下面 |
| KDE | 用它自己的「預設應用程式」設定。Ctrl+Alt+T 是 Konsole 自己登記的快捷鍵，要在系統設定的「快捷鍵」裡改 |

FEditor 以 `x-terminal-emulator` 這個名字啟動時就是開終端機，所以可以直接登記：

```bash
sudo update-alternatives --install /usr/bin/x-terminal-emulator x-terminal-emulator /路徑/feditor 60
sudo update-alternatives --set x-terminal-emulator /路徑/feditor
# 還原
sudo update-alternatives --remove x-terminal-emulator /路徑/feditor
```

### 3.4 限制

- 指名要開某個終端機的程式（例如檔案管理員自己的「在終端機開啟」）不受影響。
- 交給已經開著的 FEditor 時，程式用的是那個 FEditor 的環境變數，不是呼叫端的；資料夾則是呼叫端的。
- 用 `-e` 執行的程式不記進工作階段；`--open-terminal` 開的是一般的終端機，會記。
