[English](voice-input.en.md) | **繁體中文**

# 語音輸入（技術說明）

Claude 的 Quick Write 這類語音輸入工具，會透過 Windows 的輔助功能（UI Automation）找到游標所在的輸入框，再把辨識的文字打進去。找不到輸入框時，文字只會留在剪貼簿，要自己按 `Ctrl+V` 貼上。

## FEditor 的做法

| 位置 | 做法 |
| --- | --- |
| 搜尋框、取代框、設定面板、對話框 | egui 內建的 `TextEdit` 本來就會回報輔助功能資訊，不用另外處理 |
| 編輯區（`ui/src/editor/view.rs`） | 自繪，所以另外回報「多行文字輸入框」，並處理 `ReplaceSelectedText`：在游標處插入文字，等同打字 |
| 終端機（`ui/src/terminal_pane.rs`） | 自繪，同樣回報並處理 `ReplaceSelectedText`，把文字送給 shell |

## 注意事項

- 送進終端機的文字會濾掉換行等控制字元，語音輸入的內容不會自己執行指令，要不要送出由使用者按 Enter 決定。
- 不回報整份文字內容，大檔案不會因此變慢。
- Windows Terminal 等其他自繪的終端機，Quick Write 不一定能用，那是對方程式的限制。
