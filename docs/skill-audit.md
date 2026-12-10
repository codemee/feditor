# 內建 Skill 內容檢查（2026-12-10）

範圍：[feditor-terminal](../skills/feditor-terminal/SKILL.md)、[feditor-extend](../skills/feditor-extend/SKILL.md)，以及 extend 的四份參考文件、七個範例與執行檔內嵌清單。以目前 CLI、JavaScript 引擎、安裝流程及設定實作為依據；沒有更動編輯器功能或安裝任何使用者 Skill。

## 已確認並補正的內容

| 項目 | 原本的問題 | 修正與依據 |
|---|---|---|
| 語法檔何時生效 | 入口文件說安裝後立即生效，語法參考文件卻一律要求重啟 | 統一為 `feditor install syntax` 立即重新載入；手動複製檔案才於下次啟動載入。核對 `ui/src/main.rs` 的安裝流程及 `ui/src/syntax.rs` |
| 預覽 `info` 物件 | 寫成未儲存檔案時欄位是空字串 | 欄位缺少時是 `undefined`，有路徑但無副檔名也可能沒有 `ext`；加入空值處理範例。核對 `script-js/src/lib.rs::JsEngine::convert` |
| UI 能力 | 兩份 Skill 直接假設助理不能操作視窗 | 改為區分 CLI 沒有對應功能，以及環境是否提供且允許使用 UI 工具；不憑空聲稱安裝後已驗證 |
| 執行個體路由 | `--instance` 被描述成只供測試，也漏了環境變數優先順序 | 補上明確參數、`FEDITOR_INSTANCE`、舊的 `FEDITOR_PORT`、`default`，以及發現／傳送／回覆都應使用同一個執行個體。核對 `ui/src/single_instance.rs::instance` |
| 終端機識別編號 | 「永不重用」沒有說明有效範圍 | 限定於同一個執行中的 FEditor 行程；重啟／還原後重新查詢。核對 `ui/src/terminal_pane.rs` 的 `NEXT_UID` 與 `TerminalPane::new` |
| 傳送成功的含義 | 缺少輸入接受與命令完成的區分 | 說明成功碼只代表接受輸入，CLI 不提供 scrollback 或目標命令退出碼；結果需另行觀察，逾時不要盲目重送。核對 `send_input_delayed`／`write_chunks` 與 `ui/src/cli.rs` 子命令 |
| 貼上與輸入來源 | 把 `--paste` 一律描述成括號貼上；等待時間缺少上限與安靜等待；漏掉檔案／stdin 尾端換行處理 | 補上目標未啟用括號貼上時的 LF 行為、8 秒長度等待上限與後續安靜等待，以及移除一個尾端 LF／CRLF。核對 `ui/src/terminal.rs::send_chunks`、`auto_delay`、`wait_for_settle` 與 `SendArgs::resolve_inputs` |
| 安裝檢查的範圍 | 容易將 JavaScript 安裝成功當作完整驗證 | 明確區分檔頭／快捷鍵檢查與腳本執行／回傳值驗證；補上檔名 64 字元上限與保留名稱規則。核對 `ui/src/ext_install.rs::validate`／`safe_stem` |
| 預覽結果格式與限制 | 缺少同步 JSON 可序列化回傳值、表格儲存格轉換及容量限制 | 補上非 Promise、非 undefined；表格每列需為陣列，5000 列上限與 5 MiB 輸入限制。核對 `JsEngine::convert`、`ui/src/preview.rs::plugin_result`／`render` |
| 內建預覽與工作流程 | 沒明說 LaTeX／Mermaid／DOT 已內建；第 6 步誤放在移除說明下 | 補上既有 Markdown 能力並修正步驟位置；避免為已有功能另寫外掛 |

本地與區網終端機來訊都不會擴大使用者授權；Skill 的 UI 能力修正也不代表自動獲得配對或其他操作的許可。

## 一併核對而無需修改的部分

- 巨集 API、Unicode code-point 索引、單次 undo／失敗回滾、5 秒及 64 MiB 限制，與目前引擎一致。
- 語法設定鍵、配色的 41 個角色、內建配色清單與參考文件一致。
- 七個隨附範例與專案 `examples/` 內容一致，所有 Skill 資源都有列入 `ui/src/agent_skill.rs`，沒有發現漏打包。
- 版本保留目前程式的 0.25.0；Skill 安裝狀態會比較完整內容，不只比較版本字串。

## 驗證與套用

- Skill Creator 驗證器：兩份 Skill 均通過，使用 Python UTF-8 模式執行。
- 內建 Skill 測試：13 項通過，包含 CLI 顯示、版本、相對連結、範例、安裝／更新／移除及保留使用者檔案。
- JavaScript 引擎測試：18 項通過，涵蓋巨集 API、預覽轉換、索引、時間與記憶體限制。
- 額外資源檢查：15 個相對連結都在各自 Skill 內有效；所有資源均已內嵌，程式碼圍欄完整。

Skill 內容以 `include_str!` 編入 FEditor，需要使用重新建置的程式才能透過 `feditor skill show` 取得新版。已安裝到 Claude Code／Codex 的副本不會因修改專案檔案自動更新；請在新建置程式的「設定 → Skill」按「更新」，再讓助理重新載入 Skill 或開新對話。
