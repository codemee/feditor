# 預覽測試檔

每種可以預覽的檔案類型各一個，內容都有中文和英文。用 FEditor 打開檔案，按 **Ctrl+Shift+P** 開啟預覽，對照下表。

共通的檢查：中文和英文都看得到，沒有方框或空白；切換深色、淺色主題後仍看得清楚；改幾個字，預覽會跟著更新。

## 內建的預覽

| 檔案 | 應該看到 |
|---|---|
| [markdown.md](markdown.md) | 標題、清單、表格、程式碼、數學式、Mermaid 圖、DOT 圖，以及一大一小兩張 SVG 圖片 |
| [table.csv](table.csv) | 4 欄 5 列的表格；「備註」欄有逗號、引號和換行的內容仍在同一格 |
| [table.tsv](table.tsv) | 4 欄 4 列的表格 |
| [tree.json](tree.json) | 可以摺疊的樹，含巢狀物件、陣列、布林與 null |
| [tree.toml](tree.toml) | 可以摺疊的樹，含區段、陣列與日期 |
| [tree.yaml](tree.yaml) | 可以摺疊的樹，含清單與多行文字 |
| [text.svg](text.svg) | 七行文字和一個藍色按鈕；`monospace` 那行的英文等寬（Windows、macOS 通常沒有等寬的中文字型，這行會變成一般寬度） |
| [diagram.mmd](diagram.mmd) | Mermaid 流程圖，節點和連線都有文字 |
| [diagram.dot](diagram.dot)、[diagram.gv](diagram.gv) | DOT 圖，節點和連線都有文字 |

## 範例外掛的預覽

先在設定面板的「範例」頁套用範例，或用 `feditor install preview 檔案` 安裝 [`examples/previews/`](../../previews/) 裡的外掛。

| 檔案 | 外掛 | 應該看到 |
|---|---|---|
| [records.jsonl](records.jsonl) | `jsonl-table.js` | 表格；最後一行不是 JSON，整行放在「其他內容」欄 |
| [settings.ini](settings.ini) | `ini-tree.js` | 「一般」「network」兩個區段的樹，沒有註解 |
| [server.log](server.log) | `log-table.js` | 「時間、等級、訊息」表格；最後一行格式不符，整行放在「訊息」欄 |
| [tasks.todo](tasks.todo) | `todo-markdown.js` | 兩個標題和待辦清單，其中兩項已勾選 |

公式與圖表縮放時的畫面問題，用 [preview-rendering-regression.md](../preview-rendering-regression.md) 測。
