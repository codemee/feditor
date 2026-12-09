[English](agent-resume.en.md) | **繁體中文**

# AI Agent 復原

關閉 FEditor 時，終端機裡還在跑的 AI Agent（Claude Code、Codex…）會被記住；下次開啟時，在還原的終端機裡自動執行「接續上次對話」的命令。

## 運作方式

```text
關閉（或平常存工作階段時）          下次開啟
┌───────────────────────────┐      ┌──────────────────────────────┐
│ 每個終端機：               │      │ 還原終端機（同資料夾、同 shell）│
│  shell 底下有哪些行程？     │      │        ↓                      │
│  命令列符合對應表嗎？       │ ───▶ │ session.conf 有 agent = 代號？ │
│  是 → session.conf 記代號   │      │        ↓                      │
└───────────────────────────┘      │ 送出對應表裡的復原命令          │
                                   └──────────────────────────────┘
```

| 項目 | 說明 |
|---|---|
| 開關 | 設定面板「終端機」頁 → 「AI Agent → 重開時接續對話」，預設開啟（`settings.conf` 的 `agent_resume`） |
| 內建的 Agent | `claude`（`claude --continue`）、`codex`（`codex resume --last`）、`gemini`（`gemini --resume`，**尚未實機驗證**） |
| 對應表 | 設定資料夾的 `agents.conf`；設定面板的「對應表…」按鈕會開啟它（沒有就先建立範本） |
| 接續的是什麼 | 該資料夾**最近一次**的對話；同一個資料夾開了兩個 Agent 的終端機，兩個都會接續最近那一次 |
| 不會還原的 | 畫面上先前的輸出、進行到一半的工具執行 |

## 對應表格式

`agents.conf` 一行一筆，欄位用 Tab 隔開，`#` 開頭是註解：

```text
# 代號<Tab>程式名稱<Tab>復原命令
claude<Tab>claude|claude-code<Tab>claude --continue
mytool<Tab>mytool|my-tool<Tab>mytool --last
```

- **代號**：記進 `session.conf` 的名字；和內建的相同就取代內建的。
- **程式名稱**：用 `|` 隔開多個，不分大小寫。
- **復原命令**：原樣送進 shell 並按 Enter；**留空就是停用**那個內建的 Agent。
- 修改後**要重新啟動 FEditor** 才會生效。

## 怎麼認出 Agent

從終端機的 shell 往下找所有子行程（最多 8 層），逐一比對：

| 行程 | 比對什麼 | 例子 |
|---|---|---|
| 一般程式 | 程式檔名（去掉 `.exe`、`.cmd`…），要整個名字相同 | `claude.exe` ✔、`claudette.exe` ✘ |
| `node`、`bun`、`deno`、`python`、`npx`… | 它執行的那支程式：`node_modules` 底下的套件名稱（含 `@範圍/`），沒有就是檔案自己的名字 | `node …\@openai\codex\bin\codex.js` ✔、`python C:\專案\claude\a.py` ✘ |

命令列的取得方式：

| 平台 | 方式 |
|---|---|
| Windows | `NtQueryInformationProcess`（`ProcessCommandLineInformation`），只讀得到自己的程序；讀不到就退回程式檔名 |
| macOS、Linux | `ps -A -o pid=,ppid=,args=` |

## 工作階段檔

終端機的 `terminal =` 行後面，如果有 Agent，多一行獨立的 `agent = 代號`：

```text
terminal = 0<Tab>1<Tab><Tab>C:\專案\tubetran<Tab>
agent = claude
```

獨立一行是為了相容：舊版 FEditor 不認得 `agent` 這個鍵，會直接略過，不會影響 shell 欄。

## 實作要點

- 偵測在 `ui/src/agent_resume.rs`，`Terminal::running_agent` 呼叫它，每次存工作階段時掃一次。
- 剛還原、送過復原命令的終端機，30 秒內即使還偵測不到 Agent（它還在啟動、或終端機分頁還沒顯示出來），也先當作它在跑，免得這時存檔把記錄漏掉。
- 還原時對應表裡找不到那個代號（使用者刪了、停用了）就略過，不報錯。
- 對應表只在第一次用到時讀檔，之後沿用。
- 復原命令只來自內建或使用者自己寫的 `agents.conf`，不會重播原本的命令列。

## 已知限制

- 同一個資料夾有多個 Agent，無法區分各自的對話（第一版只做「最近一次」，不記 session id）。
- 強制結束或當機時，只能還原到最近一次存工作階段時的狀態。
- WSL 這類在別的環境執行的 Agent，Windows 看不到它的行程，偵測不到。
