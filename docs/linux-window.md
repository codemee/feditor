[English](linux-window.en.md) | **繁體中文**

[← 回到 README](../README.md)

# Linux：圓角視窗與視窗按鈕

GNOME 在 Wayland 上不替程式畫視窗外框，GTK 程式的按鈕、圓角與陰影是 GTK 自己畫的。FEditor 不用 GTK，所以照同樣的外觀自繪。

![Linux 的視窗](images/linux-window.png)

| 部分 | 做法 | 程式 |
|---|---|---|
| 圓角 | 視窗設為透明，底色畫成半徑 12 點的圓角矩形；最大化與全螢幕時是方角 | `window_chrome::window_background` |
| 陰影 | Wayland 在主視窗底下放一個子表面，四周各多出 28 點；X11 沒有陰影 | `window_shadow.rs` |
| 按鈕圖示 | 圖示主題的 `window-*-symbolic`，沒有時自己畫 | `system_buttons.rs` |
| 按鈕位置 | GNOME 的 `button-layout` 設定；其他桌面固定在右邊 | `system_buttons.rs` |
| 縮放 | 視窗四周 5 點寬、四角 10×10 的隱形區域，按下去送 `BeginResize` 給視窗管理員 | `window_chrome::resize_edges` |

工具列的版面、拖曳視窗與「更多」清單和 Windows 相同，見[自繪標題列與 Windows 11 貼齊版面](windows-titlebar.md)。開關是 `ui/src/window_chrome.rs` 的 `ROUNDED`，只有 Linux 是 `true`。

## 改畫面時要注意

- 貼著視窗邊緣的面板不能自己鋪底色，否則會蓋掉圓角；外框要經過 `window_chrome::panel_frame`。
- 對話框的遮罩也由 `modal.rs` 自己畫成圓角，egui 內建的遮罩是方的。
- 狀態列和 macOS 一樣左右內縮（`window_chrome::bottom_corner_inset`），避免兩端的內容被圓角截掉：Linux 多縮 8 點，連同原有的 4 點剛好是圓角的半徑；佔滿螢幕時不縮。視窗很窄時，超出的內容會裁切，不會畫到圓角外面。
- 陰影的子表面和主視窗共用 winit 的 Wayland 連線，視窗關閉之前要先收掉（`App::on_exit`）。

## 按鈕的位置與圖示

`button-layout` 的格式是 `左邊:右邊`，例如 `close,minimize:` 會把關閉與最小化放在左邊。設定裡沒有列出的按鈕不會顯示，不認得的名稱略過。

按鈕位置與圖示主題在第一次用到時讀取，改變後重新開啟 FEditor 才會更新。

查詢時優先用 `/usr/bin/gsettings`：Homebrew 等另外安裝的 `gsettings` 讀不到系統的設定，只會回傳預設值。

## 已知限制

- X11 沒有陰影。
- winit 不提供「貼齊半邊螢幕」的狀態，這時仍是圓角。
