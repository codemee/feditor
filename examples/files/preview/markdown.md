# Markdown 預覽 Markdown preview

一般文字、**粗體 bold**、*斜體 italic*、~~刪除線~~、`行內程式碼 inline code` 和[連結](https://github.com/codemee/feditor)。

> 引用：The quick brown fox，敏捷的棕色狐狸。

- 項目一
  - 巢狀項目 nested
- [x] 已完成 done
- [ ] 未完成 to do

1. 第一步
2. 第二步

| 名稱 | Name | 數量 |
|:---|:---:|---:|
| 蘋果 | Apple | 12 |
| 香蕉 | Banana | 3 |

```rust
// 註解：印出問候
fn main() {
    println!("你好，world");
}
```

## 數學式

行內 $E = mc^2$，獨立一行：

$$
\text{速度 speed} = \frac{\text{距離}}{t}
$$

## Mermaid

```mermaid
flowchart LR
  A[讀取設定 Read] -->|成功 OK| B[顯示預覽 Preview]
```

## DOT

```dot
digraph { rankdir=LR; a [label="開始 Start"]; b [label="結束 End"]; a -> b [label="連線"]; }
```

## SVG 圖片

![含有文字的 SVG](text.svg)

指定寬度的 `<img>`：

<img src="text.svg" alt="縮小的 SVG" width="200">
