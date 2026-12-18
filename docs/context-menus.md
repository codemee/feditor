# 右鍵功能表：設計與實作

[English](context-menus.en.md)

使用者看的項目清單在 [README 的右鍵功能表一節](../README.md#右鍵功能表)；這篇講各處怎麼接上去、有哪些特殊處理、設定檔格式。

## 1. 共同做法

- 選單項目不直接改狀態，而是回傳 `Action`（`ui/src/main.rs`），由 `App::handle` 統一處理，和工具列、快捷鍵走同一條路。新增的 `Action` 有：`EditorCut/Copy/Paste`、`EditorCommand`、`EditorTransform`、`UnwrapWith`、`FindInSelection`、`FindText`、`OpenWebLink`、`AddCustomWrap`／`UpdateCustomWrap`／`RemoveCustomWrap`、`CloseTabs`、`CopyTabPath`、`RevealTab`、`OpenTerminalAtTab`、`OpenTextInTab`、`CopyText`、`RevealPath`、`ExcludeHitFile`。
- 選單項目的文字都走 `t("中文")`，英文放 `core/src/i18n/en.rs`；`every_translatable_string_in_the_source_has_an_english_entry` 測試會掃原始碼，漏掉英文對照就失敗。
- 一般元件用 egui 的 `Response::context_menu`；下面兩處不是（見 §4、§6）。

## 2. 編輯區（`ui/src/editor_menu.rs`）

| 檔案 | 內容 |
|---|---|
| `editor/transform.rs` | 純文字轉換：`change_case`、`sort_lines`、`dedupe_lines`、`reverse_lines`，以及找外層包覆的 `find_wrapper`（可指定一對前後文字取代內建清單）。有單元測試 |
| `editor/multi.rs` | `transform_selections`、`unwrap_selections`、`replace_selections`：對每個選取範圍（含多重游標）套用，整批算一步復原 |
| `editor/lineops.rs` | `transform_lines`：作用在選取涵蓋的整行 |
| `editor_menu.rs` | 選單本身、`MenuInfo`（當下的緩衝區、游標、巨集、語言、搜尋範圍狀態、自訂包覆清單） |

- 在選取範圍外按右鍵，游標會先移到按下的位置（有多重游標或正在組字時不移）。
- 「用文字包住」與「移除外層的包覆」都有輸入前後文字的子選單。子選單裡有輸入框，所以用 `SubMenuButton` 加 `CloseOnClickOutside`，由項目自己 `ui.close()`；否則點輸入框就會把整個選單關掉。
- 按「修改」要立刻聚焦輸入框：`Memory::request_focus` 要重試幾個畫面（`focus_prefix = 3`），第一個畫面輸入框還沒建立。
- 選單關閉後編輯狀態要清掉：`CustomText::expire(pass)` 在每次畫窗格時檢查上一次畫選單的 pass，沒接上就清空。
- 選單寬度取 `ui.min_rect().width()`，不用 `available_width()`（後者會撐到預留的最大寬度）。

### 自訂包覆項目的設定檔格式

```
wrap_custom = 前|後
```

- 一行一個，最多 30 個（`MAX_CUSTOM_WRAPS`），前後都空的、重複的會略過。
- 跳脫：`\\` 反斜線、`\n` 換行、`\r`、`\t`、`\p` 直線 `|`、`\s` 空格（讓前後的空白能保留）。

## 3. 分頁（`ui/src/pane_ops.rs`）

- 選單掛在 `tab_widget` 的回應上；拖曳分頁時不開。
- 「關閉其他／左側／右側／全部」由 `CloseKeep { Only, UpTo, From, Nothing }` 決定要留哪些。實際關閉走佇列 `App.closing_tabs`：從最大的索引往前關，遇到沒存檔或執行中的終端機就開確認視窗並停下來，使用者回答後（`Then::CloseTab`、`Then::CloseRunningTerminal`）接著關下一個；按取消就清掉佇列。
- 「在檔案管理員中顯示」：Windows `explorer /select,`、macOS `open -R`、Linux `xdg-open` 開所在資料夾。

## 4. 終端機（`ui/src/terminal_pane.rs`）

- 程式要求滑鼠回報時，右鍵事件要編碼送給程式，所以 FEditor 不開選單。判斷沿用既有的 `mouse_goes_to_program`；按住 Shift 時 `report` 為假，選單才會開，與 Shift 繞過滑鼠回報選取文字是同一個規則。
- Windows Terminal 的行為不同（右鍵直接複製或貼上，不開選單），這裡沒有照做。
- `draw_body` 回傳 `Option<Action>`，由 `pane_ops` 轉交給 `App`。
- 「在編輯器開啟」用 `path_from_selection`：去掉前後空白與引號，相對路徑以終端機目前的資料夾為準，檔案不存在就不顯示；認得結尾的 `:行`、`:行:欄`（只開檔案，不跳行）。
- 「貼上」送出 `ViewportCommand::RequestPaste`，剪貼簿內容由 eframe 讀好，下一個畫面以 `Event::Paste` 回來，所以要先讓終端機取得焦點。
- 終端機的 `term` 還借著 `pane` 時不能呼叫整個 pane 的方法（借用衝突），所以開搜尋列直接設 `pane.search`。

## 5. 搜尋結果（`ui/src/main.rs` 的 `result_menu`）

- 檔案表格與命中表格共用 `result_menu(ui, folder, index, line, action)`；`line` 為真是命中表格。
- 單擊那一列本來就是開啟，所以選單沒有「開啟」。
- 搜尋範圍是目前文件（`text_scope`）時結果沒有檔案路徑：檔案表格不開選單，命中表格只有「複製這一行的文字」。
- 「從結果中排除」呼叫 `FolderSearch::exclude_path`：移除該檔案的所有命中，選取的那一筆在別的檔案時依內容（路徑、行、範圍）重新找回編號。它只改畫面上的結果，不動檔案，重新搜尋會再出現。

## 6. Markdown 預覽（`ui/src/preview_pane.rs` 的 `preview_menu`）

- 預覽內容不是單一元件：連結要能點、文字要能選，在整片內容上疊一個吃右鍵的元件會搶走這些互動。所以改成自己看右鍵事件（`button_clicked(Secondary)` 且在內容範圍內），把按下的位置存進 `ctx.data`，再用 `egui::Popup::new(...).open_memory(...)` 開在那個位置。
- 判斷區塊：`y = 指標y − 內容頂端 + 捲動位置`，丟給 `scroll_sync::block_at_offset(lines, tops, total_lines, y)`，得到該區塊在原文的行範圍；這份對照表就是同步捲動用的那一份（`Rendered::Markdown` 的第二個欄位與預覽回報的區塊頂端）。外掛轉出來的 Markdown 沒有這份對照，不開選單。
- 圖表、公式有自己的 `context_menu`；已經有別的彈出視窗開著時不再開（`Popup::is_any_open`），避免同時開兩個。
- 沒有做「複製選取的文字」：egui 沒有公開讀取標籤選取內容的介面，用偽造複製事件會和編輯器、終端機的複製互相干擾。選取後用 Ctrl+C 複製。
- 沒有做「在編輯器中定位」：同步捲動開著時，編輯器本來就會跟著預覽捲動。

## 7. 沒做的

- 分頁選單的「重新載入」與「在另一側分割開啟」。
- 狀態列、工具列、設定面板沒有右鍵功能表。
