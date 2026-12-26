[English](mermaid-preview.en.md) | **繁體中文**

# Mermaid 與 DOT 圖表預覽

Markdown 預覽把 ` ```mermaid ` 程式碼區塊畫成圖表（` ```dot ` 的 Graphviz 圖見[最後一節](#dotgraphviz圖)）。單獨的圖表檔也能預覽，見[圖表檔](#圖表檔)。其他程式碼區塊不受影響。

## 使用

| 動作 | 結果 |
|---|---|
| 在 Markdown 寫 ` ```mermaid ` 區塊 | 預覽窗格顯示圖表，改文字即時更新 |
| 滑鼠移到圖上 | 圖的右上角出現兩顆按鈕：**複製**（兩張疊起來的紙）、**另存**（箭頭落進托盤）；按一下展開各自的清單。右邊放得下就貼在圖的右上角外側，圖和窗格一樣寬時放在右上角的正上方 |
| 複製 → 複製 Mermaid 原始碼 | 複製區塊裡的 Mermaid 文字 |
| 複製 → 複製文字 | 只複製圖裡的文字標籤，一個標籤一行 |
| 複製 → 複製圖片 | 複製點陣圖（2 倍取樣），可貼到其他程式 |
| 複製 → 複製 SVG | 複製 SVG 原文 |
| 另存 → 另存為 SVG／PNG | 跳出存檔交談窗，存成檔案（PNG 是 2 倍取樣；內容和畫面上的深淺色一致） |
| 對圖按右鍵 | 同一份清單（複製與另存放在一起），不用找按鈕也行 |
| 語法錯誤 | 顯示原文，下面用紅字說明原因 |

- 已確認可用：流程圖（flowchart）、循序圖（sequence）、圓餅圖（pie）、狀態圖（state）。
- 圖用**編輯區字型**繪製，寬度也用同一個字型量測，字不會壓到線或超出框。編輯區字型沒有的中文字，Windows 用微軟正黑體補，macOS 與 Linux 用系統上的繁體中文字型補；Linux 沒有裝中文字型時會顯示成方框（Ubuntu 可以裝 `fonts-noto-cjk`）。
- 圖的寬度跟著預覽窗格，縮放時重新取樣成實際顯示的像素，不會被放大而變糊。
- **跟著深色／淺色主題**：深色用 Mermaid 的深色配色，背景和預覽窗格的底色一樣（圖融在窗格裡）；切換主題會自動重畫。圓餅圖在深色下改用較亮的一組顏色。
- 轉換和取樣在**背景執行緒**做，不會卡住畫面；還沒畫好時顯示「正在繪圖…」，換大小、換主題時先用舊圖頂著。
- 「複製圖片」「複製 SVG」複製的是畫面上的樣子（深色主題就是深色底）。

## 圖表檔

直接開啟圖表檔再打開預覽，整個檔案就畫成一張圖，不用包在 Markdown 裡：

| 副檔名 | 內容 |
|---|---|
| `.mmd` | Mermaid |
| `.dot`、`.gv` | DOT（Graphviz） |

- 上表的操作全部適用，畫不出來時一樣顯示原文與原因。
- `.mmd` 開頭用 `---` 包起來的 front matter：`title` 顯示成圖上方的標題，其他設定（`config` 等）不套用。複製的 Mermaid 原始碼不含 front matter。
- 圖表檔的預覽不和編輯區同步捲動。

## 技術細節

```mermaid
flowchart TD
    A["Mermaid 文字"] --> B["merman<br/>（純 Rust，用編輯區字型量測文字）"]
    B --> C["SVG"]
    C --> D["resvg<br/>（字型資料庫只有編輯區字型與 CJK 後備字型）"]
    D --> E["依顯示像素取樣的圖 → egui 貼圖"]
```

- egui 不能畫真正的向量圖，所以「向量」是指**每次依實際顯示大小重新取樣**；SVG 本身有快取。
- 關掉 `htmlLabels`：預設的 HTML 標籤（`foreignObject`）resvg 畫不出來。
- 邊上標籤的背景改成不透明（顏色用預覽窗格的底色），線才不會穿過文字。
- 拿掉 SVG 裡的 `data-look="neo"`：Mermaid 新外觀的框線是漸層，深色時右邊會消失；拿掉後用一般的實線框。
- 工作交給一條背景執行緒（`mermaid`），轉 SVG、解析、取樣都在那裡；畫面只收結果、建貼圖。縮放時同一張圖只畫最新的大小。
- 字型改變時（設定的編輯區字型）會重新轉換。
- 程式在 `egui-kit` 的 `crates/markdown/src/mermaid.rs`；相依套件 merman、resvg 會讓執行檔變大、編譯變久。

## DOT（Graphviz）圖

` ```dot `（也認 ` ```graphviz `、` ```gv `）程式碼區塊會畫成圖，不用另外安裝 Graphviz。操作、複製與另存按鈕（複製 DOT 原始碼、文字、圖片、SVG；另存為 SVG、PNG）、右鍵選單、背景繪製、深色／淺色主題都和 Mermaid 一樣。

```dot
digraph G {
  rankdir=LR;
  a [label="開始"];
  b [shape=box, style=filled, fillcolor=lightblue, label="處理"];
  a -> b [label="傳送"];
  b -> c [style=dashed];
}
```

畫出來的樣子（GitHub 不會畫 DOT，只看得到上面的原始碼，所以附上 FEditor 預覽畫出的圖）：

![上面這段 DOT 在 FEditor 預覽裡畫出的圖](images/dot-example.svg)

- 用純 Rust 的 [layout-rs](https://github.com/nadavrot/layout) 排版，所以**支援的語法比 Graphviz 少**：常用的節點、邊、`rankdir`、`shape`、`style`、`label`、顏色都可以；`subgraph cluster`（群組框）等進階功能不會畫出來。語法錯誤時顯示原文與原因。
- 圖的大小**跟著預覽字級**（字級 14 時是原始大小，Ctrl＋／－ 時圖一起縮放，範圍約 0.57～3.4 倍）；放不下預覽窗格時縮小。Mermaid 圖也一樣，且同樣不會放大到超過窗格寬度。
- 深色主題：線與字改成淺色；你自己指定的淺色填色（例如 `lightblue`）會和背景色各取一半混合變暗，淺色字才看得清楚。
- 程式在 `egui-kit` 的 `crates/markdown/src/mermaid.rs`（`dot_to_svg`）：DOT 轉成 SVG 之後，走和 Mermaid 同一條路（背景執行緒、resvg、貼圖）；圖的來源文字前面帶一個記號（`DOT_PREFIX`）來區分兩種圖。