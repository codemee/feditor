[English](preview-plugins.en.md) | **繁體中文**

[← 回到 README](../README.md)

# 預覽外掛

預覽窗格內建支援 Markdown、CSV／TSV、JSON／TOML／YAML、SVG，以及 Mermaid（`.mmd`）與 DOT（`.dot`、`.gv`）圖表檔。其他檔案類型可以用 JavaScript 外掛預覽。

- **預覽外掛**：想預覽別的檔案類型，可以自己寫 JavaScript 外掛，放進設定資料夾的 `previews` 資料夾（Windows `%APPDATA%\feditor\previews\`；設定面板「預覽」群組的「預覽資料夾」按鈕可以直接開啟），一個 `*.js` 檔一個外掛，**打開設定面板時會重新讀取**。範例在 `examples/previews/`（記錄檔表格、JSON Lines 表格、INI 樹、待辦清單）。外掛跑在和巨集同樣的沙盒裡（有時間與記憶體上限，不能讀寫檔案或連網路，也拿不到 `editor`），所以裝別人寫的外掛是安全的。
  - 檔頭用 `//` 註解宣告：`@name` 名稱（可省略，預設用檔名）、`@extensions` 要處理的副檔名（逗號分隔，不分大小寫，必填）、`@output` 呈現方式（必填）。
  - 外掛要定義全域函式 `preview(text, info)`：`text` 是檔案全文，`info` 是 `{ path, name, ext }`（沒存過檔時是空的）。回傳值依 `@output` 而定：

    | `@output` | 回傳 | 顯示成 |
    |---|---|---|
    | `markdown` | Markdown 字串 | 同內建的 Markdown 預覽 |
    | `table` | `{ header: [...], rows: [[...], ...] }` | 表格 |
    | `tree` | 任何 JSON 值（物件、陣列…） | 可摺疊的樹 |
    | `svg` | SVG 字串 | 圖形 |
    | `text` | 字串 | 等寬文字 |

  - 同一個副檔名有外掛時，外掛優先於內建的預覽（所以也可以換掉內建的 Markdown 預覽）。外掛有錯（沒定義 `preview`、丟出例外、逾時、回傳格式不對…）會在預覽窗格裡顯示原因；檔頭有問題的外掛會略過，原因放進輸出面板。
  - 使用者在狀態列的「語言」指定了檔案類型時，以那個類型為準：外掛的 `@extensions` 裡有屬於那個類型的副檔名就會用到它，所以還沒存檔的文件也能用外掛預覽（這時 `info` 是空的）。
  - 目前外掛只能選上面這幾種呈現方式，也不支援呼叫外部程式。

## 範例：把 JSON Lines 顯示成表格

JSON Lines（`.jsonl`、`.ndjson`）每行是一筆 JSON，常見於記錄檔與 AI 資料。FEditor 沒有內建它的預覽，範例外掛 [`examples/previews/jsonl-table.js`](../examples/previews/jsonl-table.js) 會把它轉成表格。下載這個檔案，用下面的指令安裝（或直接放進 `previews` 資料夾）：

```
feditor install preview jsonl-table.js
```

例如這個檔案：

```json
{"time": "12:00:01", "level": "INFO", "msg": "伺服器啟動"}
{"time": "12:00:05", "level": "ERROR", "msg": "連線中斷", "retry": 3}
```

會顯示成：

| 行 | time | level | msg | retry |
|---|---|---|---|---|
| 1 | 12:00:01 | INFO | 伺服器啟動 | |
| 2 | 12:00:05 | ERROR | 連線中斷 | 3 |

- 欄位取所有資料的聯集，依第一次出現的順序排列；陣列與物件顯示成 JSON 文字。
- 不是物件或格式錯誤的行不會讓整份預覽失敗，而是整行放在最後的「其他內容」欄。
- 最多顯示 5000 列。

想改成別的樣子（只留幾個欄位、改欄位名稱、把時間格式化），直接改 `preview` 函式就好。
