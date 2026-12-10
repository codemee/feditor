# LaTeX、Mermaid、DOT 預覽回歸測試

用途：測試預覽縮放後的隨機色塊、行內公式對齊、圖表文字與邊線，以及拖曳視窗邊緣時的畫面穩定度。本文沒有刻意放入錯誤語法。

## 操作與判定

1. 按 **Ctrl+Shift+P** 開啟預覽，先等圖表完成繪製。
2. 點選預覽窗格，按 **Ctrl＋／Ctrl－** 反覆放大、縮小；至少來回 10 次。每次停下後等圖表重新繪製完成。
3. 拖曳左右窗格分隔線，讓預覽變窄、變寬；上下捲動到頁底再回來，重複 3 次。
4. 拖曳視窗四邊、四角，測試最大化、還原及 Snap。有開預覽和沒開預覽都測。
5. 分別切換深色、淺色主題，再重複縮放及捲動。

通過條件：公式透明區沒有隨機青／藍／灰色塊或黑框，字形不缺角；圖表文字不被線穿過、不超出框線；縮放停止後清晰，沒有持續抖動。公式或圖表下方若出現紅色錯誤訊息，也請記錄。

## 1. 快速混合測試

行內公式：質能關係 $E=mc^2$、分數 $\frac{a+b}{c+d}$、根號 $\sqrt{x^2+y^2}$。這段中文前後應維持同一條基線，不互相遮住。

$$
\sum_{n=1}^{\infty}\frac{1}{n^2}=\frac{\pi^2}{6}
$$

```mermaid
flowchart LR
    A[Markdown 文字] --> B[公式與圖表]
    B --> C[預覽貼圖]
    C --> D[DirectComposition]
```

```dot
digraph QuickCheck {
    rankdir=LR;
    source [label="來源", shape=box];
    preview [label="預覽", shape=box, style=filled, fillcolor=lightblue];
    screen [label="畫面", shape=ellipse];
    source -> preview [label="繪製"];
    preview -> screen [label="呈現"];
}
```

## 2. 分數、根號與上下限

高低落差與公式周圍的空白，用來觀察縮放後是否出現矩形色塊。縮放後捲離本節，再捲回來比較。

$$
x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}
$$

$$
\int_0^{\infty}e^{-x^2}\,dx=\frac{\sqrt{\pi}}{2}
$$

$$
\frac{1}{1+\frac{1}{2+\frac{1}{3+\frac{1}{4}}}}
$$

$$
\sqrt{1+\sqrt{2+\sqrt{3+\sqrt{4}}}}
$$

$$
\sum_{i=1}^{n}\sum_{j=1}^{m}\frac{a_{i,j}^{2}}{1+\sqrt{i+j}}
$$

## 3. 矩陣與較高的公式

括號、矩陣列間與較高公式周圍不應出現亂色。這些公式也用來檢查上下緣是否被裁切。

$$
\begin{pmatrix}
1 & 0 & 0 & 0 \\
0 & 1 & 0 & 0 \\
0 & 0 & 1 & 0 \\
0 & 0 & 0 & 1
\end{pmatrix}
$$

$$
\begin{pmatrix}
\frac{1}{2} & \sqrt{2} \\
\sum_{k=1}^{n}k & \int_0^1 x^2\,dx
\end{pmatrix}
$$

### 標題裡的公式 $\alpha^2+\beta^2=\gamma^2$

> 引用裡的公式 $\frac{x^2+y^2}{1+z^2}$，應隨引用文字排版，不壓到相鄰行。

## 4. 多張小公式與行內對齊

以下公式使用不同內容，方便在反覆縮放、重建貼圖與捲動後觀察。表格文字與公式不應互相覆蓋。

| 編號 | 公式 | 觀察重點 |
|---|---|---|
| 01 | $x_1^2+y_1^2$ | 上下標 |
| 02 | $\frac{1}{2}$ | 細橫線 |
| 03 | $\frac{2}{3}$ | 小分數 |
| 04 | $\frac{3}{5}$ | 小分數 |
| 05 | $\sqrt{2}$ | 根號轉角 |
| 06 | $\sqrt[3]{8}$ | 根號左上標 |
| 07 | $\alpha+\beta+\gamma$ | 希臘字母 |
| 08 | $\Gamma+\Delta+\Omega$ | 大寫字母 |
| 09 | $a_{i,j}+b_{j,i}$ | 斜體與下伸部 |
| 10 | $\sum_{k=1}^{8}k$ | 行內上下限 |
| 11 | $\int_0^1 x\,dx$ | 積分符號 |
| 12 | $\frac{\sqrt{5}+1}{2}$ | 分數與根號組合 |
| 13 | $p(x)=x^3-2x+1$ | 長短字形 |
| 14 | $f_n=\frac{n^2+1}{n+2}$ | 上下標與分數 |
| 15 | $\sqrt{a^2+b^2+c^2}$ | 較寬根號 |
| 16 | $\frac{1}{1+x^2}$ | 透明空白區 |

同一段混合：$x$、$g$、$H$、$x^2$、$x_i$、$\frac{a}{b}$、$\sqrt{x}$，接著是正常中文與 English gyp。公式較高時可以增加整段行高，但不應切斷公式或蓋住下一行。

## 5. 寬公式與水平空間

縮窄預覽窗格，觀察寬公式是否能正常左右捲動；再放寬窗格，確認沒有留下過期畫面。

$$
S=\frac{a_1}{b_1}+\frac{a_2}{b_2}+\frac{a_3}{b_3}+\frac{a_4}{b_4}+\frac{a_5}{b_5}+\frac{a_6}{b_6}+\frac{a_7}{b_7}+\frac{a_8}{b_8}+\frac{a_9}{b_9}+\frac{a_{10}}{b_{10}}+\frac{a_{11}}{b_{11}}+\frac{a_{12}}{b_{12}}
$$

## 6. Mermaid 分支流程與邊上標籤

檢查「是／否／重新繪製」的文字底色：線不應從文字中間透出。深色主題下，框線四邊都應可見。

```mermaid
flowchart TD
    A[開啟測試文件] --> B{啟用預覽？}
    B -->|是| C[公式與圖表轉成 SVG]
    B -->|否| D[只測編輯區縮放]
    C --> E[依顯示大小建立貼圖]
    E --> F[顯示預覽]
    F -->|重新繪製| E
    F --> G{有色塊或抖動？}
    G -->|有| H[記錄模式與操作步驟]
    G -->|沒有| I[繼續其他測試]
    D --> I
```

## 7. Mermaid 循序圖

細線、虛線、箭頭與訊息文字都應可辨識。改變預覽寬度後，等待背景繪製完成再判斷。

```mermaid
sequenceDiagram
    participant U as 使用者
    participant E as 編輯器
    participant R as 繪圖工作
    participant P as 預覽窗格
    U->>E: 修改公式
    E->>R: 請求重新繪製
    R-->>P: 回傳圖表貼圖
    P-->>U: 顯示新畫面
    U->>P: 放大與縮小
    P->>R: 依新大小重新取樣
    R-->>P: 更新貼圖
```

## 8. Mermaid 圓餅圖

這張圖刻意包含彩色區塊；圓餅以外、文字以外突然出現的矩形色塊才是異常。深淺主題的配色可以不同。

```mermaid
pie title 測試項目分配
    "LaTeX 公式" : 45
    "Mermaid 圖表" : 30
    "DOT 圖表" : 25
```

## 9. DOT 分支、虛線與填色

只使用目前 layout-rs 支援的常見語法，不使用 cluster 群組框。觀察中文是否留在節點內，邊上標籤是否清楚，淺色填色在深色主題下是否仍可讀。

```dot
digraph Regression {
    rankdir=TB;
    start [label="開始", shape=ellipse];
    parse [label="解析 Markdown", shape=box, style=filled, fillcolor=lightblue];
    formula [label="LaTeX 公式", shape=box, style=filled, fillcolor=lightyellow];
    mermaid [label="Mermaid 圖表", shape=box, style=filled, fillcolor=lightgreen];
    dot [label="DOT 圖表", shape=box, style=filled, fillcolor=lightblue];
    image [label="預覽貼圖", shape=box];
    end [label="檢查畫面", shape=ellipse];
    start -> parse;
    parse -> formula [label="數學"];
    parse -> mermaid [label="流程"];
    parse -> dot [label="有向圖"];
    formula -> image;
    mermaid -> image;
    dot -> image;
    image -> end;
    end -> image [label="縮放後重畫", style=dashed];
}
```

## 10. 測試結果紀錄

請記錄實際測到的項目；沒有測的保留「待測」。單張靜態畫面正常不代表反覆縮放也正常。

| 項目 | 結果／重現步驟 |
|---|---|
| 後端與呈現方式（Visual／Hwnd／Gl） | 待填 |
| GPU／驅動／螢幕縮放比例 | 待填 |
| 淺色主題：公式反覆縮放 | 待測 |
| 深色主題：公式反覆縮放 | 待測 |
| 矩陣、寬公式、行內與表格公式 | 待測 |
| Mermaid 流程、循序、圓餅 | 待測 |
| DOT 中文、填色、虛線 | 待測 |
| 捲到底再回來、窗格分隔線拖曳 | 待測 |
| 四邊／四角縮放、最大化／還原／Snap | 待測 |

參考：[公式色塊排錯](../../docs/troubleshooting-math-color-blocks.md)、[視窗縮放排錯](../../docs/troubleshooting-resize-jitter.md)、[數學式預覽](../../docs/math-preview.md)、[Mermaid 與 DOT 預覽](../../docs/mermaid-preview.md)。
