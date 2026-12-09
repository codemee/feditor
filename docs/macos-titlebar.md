[English](macos-titlebar.en.md) | **繁體中文**

[← 回到 README](../README.md)

# macOS：工具列兼任標題列

macOS 版讓**主工具列和系統標題列合而為一**，風格和 VSCode 一樣：左上角保留系統原生的紅黃綠按鈕，工具列從按鈕右邊開始排，空白處可以拖曳視窗。這份文件寫成可以照著做的配方，其他以 eframe（egui）寫的應用程式要有一致的外觀，照這裡的步驟就能複製。

和 [Windows 版](windows-titlebar.md)的差別：macOS **不拿掉**系統標題列，只把它變透明、讓內容延伸到它底下，所以視窗按鈕、邊緣縮放、全螢幕、雙按標題列的行為都還是系統原生的，不用自己處理。

| 平台 | 標題列 | 視窗按鈕 | 邊緣縮放 |
|---|---|---|---|
| macOS | 系統標題列透明，工具列疊在上面（本文件） | 系統原生紅黃綠 | 系統處理 |
| Windows | 自繪（見 [windows-titlebar.md](windows-titlebar.md)） | 自繪 | 自己攔 `WM_NCHITTEST` |
| Linux | 自繪（見 [windows-titlebar.md](windows-titlebar.md)） | — | 自己處理 |

## 整體做法

1. 建立視窗時開啟三個 macOS 專用選項，讓內容延伸到標題列底下、標題列沒有自己的底色、不畫標題文字。
2. 工具列最上方不留內縮，並在左邊空出紅黃綠按鈕的位置。
3. 用 `objc2-app-kit` 給視窗掛一條空的 `NSToolbar`（`unifiedCompact` 樣式），讓系統自己把按鈕垂直置中。
4. 偵測原生全螢幕，進入全螢幕時收回左邊的空位。

## 步驟一：視窗選項

eframe 0.37（winit 0.30）的 `ViewportBuilder` 已經有這些選項，不需要自己呼叫 AppKit：

```rust
egui::ViewportBuilder::default()
    .with_fullsize_content_view(true) // 內容延伸到標題列底下
    .with_titlebar_shown(false)       // 標題列透明（名稱雖然是 shown，實際意思是不畫標題列底色）
    .with_title_shown(false)          // 不畫標題文字
```

- 視窗標題（Dock、Mission Control、視窗選單看到的）照常設定，只是不畫在視窗裡。
- 沒有用到 `with_titlebar_buttons_shown`：預設就顯示紅黃綠按鈕。
- `with_titlebar_transparent` **不存在**；透明標題列是 `with_titlebar_shown(false)`。
- 這三個選項只在 macOS 有作用，其他平台會被忽略，但本專案仍用 `window_chrome::MAC` 包起來，讓意圖明確。

## 步驟二：工具列版面

`ui/src/window_chrome.rs` 把「工具列兼任標題列」和「自繪視窗按鈕」拆成兩個概念：

| 常數 | 意義 | Windows | macOS |
|---|---|---|---|
| `CUSTOM` | 自繪視窗按鈕、拿掉系統標題列 | 是 | 否 |
| `MAC` | macOS | 否 | 是 |
| `EXTENDED` | 工具列兼任標題列（內容延伸到最上緣） | 是 | 是 |

數值：

| 項目 | 值 | 說明 |
|---|---|---|
| `MAC_LEFT_WIDTH` | 78 點 | 工具列左邊留給紅黃綠按鈕的寬度，實測夠用 |
| `BAR_HEIGHT` | 按鈕高 + 4（38 點） | 工具列內容高度 |
| `MAC_TOP_PAD` | 1 點 | 工具列上方內縮。系統把紅黃綠按鈕放在離視窗上緣約 20pt 的中線上，工具列按鈕的中線是「內縮 + `BAR_HEIGHT` / 2（19）」，所以內縮 1 才會對齊 |
| `MIN_WINDOW_WIDTH` | 480 + 78 | 最小寬度要把左邊的空位算進去 |

工具列面板（`egui::Panel::top`）的處理：

- 上方內縮設成 `MAC_TOP_PAD`（Windows 是 0），其他邊保持預設。
- 工具列最前面先 `ui.add_space(left_inset)`，之後才畫第一個按鈕。`left_inset()` 在全螢幕時回傳 0。
- 整條工具列登記拖曳區（`window_chrome::drag_area`），**要在其他按鈕之前登記**，按鈕疊在上面，點到按鈕才不會變成拖曳視窗。拖曳區要從內縮的最左邊開始，連同左邊的空位一起涵蓋，空位也能拖曳視窗。
- macOS 不畫應用程式圖示（Dock 已經有），那一塊位置直接給紅黃綠按鈕。

## 步驟三：紅黃綠按鈕和工具列垂直對齊

內容延伸到標題列之後，系統仍把紅黃綠按鈕放在原本 28 點高的標題列中央，工具列比較高，按鈕看起來偏上。**做法是給視窗掛一條空的 `NSToolbar`，樣式用 `unifiedCompact`**：系統會把標題列加高，並自己把按鈕垂直置中，之後怎麼重排都由系統負責。

`ui/src/mac_titlebar.rs` 的 `sync(handle)` 只做兩件事：

1. 第一次呼叫時建立 `NSToolbar`（`NSToolbar::initWithIdentifier`，沒有任何項目）、`setShowsBaselineSeparator(false)`、`window.setToolbar(...)`、`window.setToolbarStyle(.UnifiedCompact)`。
2. 每次回傳目前是否為全螢幕（見步驟四）。

依賴：`objc2-app-kit`（`NSWindow`、`NSView`、`NSToolbar`、`NSToolbarItem` 等，只在 macOS 目標加入）。`NSToolbar` 只能在主執行緒建立，要用 `MainThreadMarker::alloc`。呼叫位置是 `App::ui` 的最前面。

`unifiedCompact` 的標題列，按鈕中線離視窗上緣約 20pt。這個數字是系統決定的，不能改，所以**對齊的調法是改工具列這一邊**：`MAC_TOP_PAD` 讓工具列按鈕的中線也落在 20pt（內縮 + 工具列高的一半）。工具列的高度不同的話，要重新算，例如工具列高 36 就得內縮 2。

### 走過的死路：手動移動按鈕

一開始的直覺做法是用 `standardWindowButton(...)` 取得三顆按鈕，往上兩層是標題列容器，直接設 frame 把按鈕調到想要的位置。**這條路行不通**，不要重複：

- 系統在改視窗標題、縮放、進出全螢幕時會重新排版，把按鈕放回預設位置。終端機程式一直更新標籤文字，視窗標題就一直變，按鈕跟著一直被重排，肉眼看得到跳動。
- 重排時是照**當下容器的高度**算位置，所以拉高或平移容器都沒用：換了容器的大小，系統重排後的絕對位置還是一樣。
- 監聽按鈕與容器的 `NSViewFrameDidChangeNotification`、一被改掉就立刻改回來：重排是依序把紅、黃、綠各設一次，我們在中途修正時，後面的按鈕又被系統設回去，結果紅、黃不會跳、綠色會跳。
- 再用 `DispatchQueue::main().exec_async` 排一次補修：畫面更新夾在中間，仍然看得到跳動。

改用系統自己的 `NSToolbar` 之後，這些問題整個消失。

## 步驟四：全螢幕

進入原生全螢幕（綠色按鈕）時，紅黃綠按鈕會消失，工具列左邊的空位也要收回。

- **不要**讀 egui 的 `viewport().fullscreen`：macOS 原生全螢幕不一定更新這個旗標，實測左邊的空位不會消失。
- 改成直接查 `NSWindow.styleMask` 是否含 `FullScreen`（`mac_titlebar::sync` 的回傳值）。
- 結果用 `window_chrome::set_fullscreen` 存進 egui 的暫存資料；狀態有變就 `request_repaint()`，下一個畫面 `left_inset()` 就會回傳 0。

## 移植到其他 eframe 應用程式

1. 抄 `ui/src/mac_titlebar.rs`（約 50 行）和 `Cargo.toml` 裡 macOS 專用的 `objc2`、`objc2-app-kit`、`objc2-foundation` 依賴。
2. 照步驟一設定 `ViewportBuilder`。
3. 工具列面板上方內縮設 1、最前面空 78 點（全螢幕時 0）、整條登記拖曳區。
4. 在每個畫面的開頭呼叫 `mac_titlebar::sync(frame)`（第一次會掛上空的工具列），把回傳的全螢幕狀態存起來給步驟四使用。
5. 實測對齊，調 `MAC_TOP_PAD`。

要在多個應用程式有一致的外觀，建議這幾個值全部照抄：78 點左邊空位、1 點上方內縮、工具列內容高 38 點、按鈕 34 點高。

## 已知限制

- 紅黃綠按鈕的位置完全由系統決定（水平和垂直都是），這裡只能調工具列去配合它。
- 雙按空白處用 `Maximized(!目前狀態)`，沒有照「系統設定 → 桌面與 Dock → 按兩下視窗的標題列」的選項（縮放、最小化、無動作）。
- 標題列的高度（按鈕中線在約 20pt）由系統的 `unifiedCompact` 樣式決定，之後 macOS 改了這個數字，要重新調 `MAC_TOP_PAD`。
