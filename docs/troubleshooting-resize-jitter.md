[English](troubleshooting-resize-jitter.en.md) | **繁體中文**

# 排錯紀錄：拖曳視窗邊緣時畫面抖動

> 以下分析是在 eframe／egui 0.37 上做的。0.31.0 起改用 0.38，這些結論尚未在新版重新驗證。

> `experiment/dx12-resize` 已完成兩輪使用者對照：移除回移套件、改回官方 wgpu-hal 30.0.1 後，仍是 **DX12／Visual 不抖、DX12／Hwnd 會抖**。分支採用 DirectComposition，無須 OpenGL 或 RESTART 回移修正；見 [DX12 縮放實驗](dx12-resize-experiment.md)。下方 OpenGL 流程記錄原本的 workaround。

> 這是一份技術紀錄，給之後遇到類似問題的人看：怎麼發現、怎麼縮小範圍、怎麼解決。使用說明見 [README](../README.md)。

## 現象

| 項目 | 內容 |
|---|---|
| 觸發 | 拖曳視窗**下緣**調整高度 |
| 範圍 | 整個編輯區（有開預覽時，預覽窗格一樣） |
| 停止 | 滑鼠一停就定位，不再抖 |
| 條件 | 不分文件、沒開預覽也會抖 |
| 版本 | 已發布的 0.15.0 同樣會抖，不是新改動造成的 |

## 先排除：是不是我們自己的版面在動

先懷疑的是同步捲動與預覽把編輯區推來推去（這在同一輪確實有修：見 CHANGELOG 的 0.17.0）。但記錄 1677 個畫格後發現：**編輯區每一幀的版面數值都一樣**。

- 結論：程式算出來的畫面是穩定的，抖的是「畫面送到視窗」這一段。
- 使用者的描述也吻合：「像拖曳邊緣時，每一行的位置在變」——舊畫面被拉伸，再換成新畫面。

## 實驗與結果

| 試過的做法 | 結果 |
|---|---|
| 呈現模式改 `AutoNoVsync`（不等垂直同步） | 變好，但還在抖 |
| 最多排一幀（`desired_maximum_frame_latency = 1`） | 差不多 |
| 處理 `WM_NCCALCSIZE`、調整大小時多重畫 | 差不多 |
| 呈現模式 `Mailbox` | 一樣抖 |
| 後端 **Vulkan** | 這台機器一開就當掉（0xC0000005） |
| 後端 **DX12**（原本的預設） | 抖 |
| 後端 **OpenGL**（`WGPU_BACKEND=gl`） | **完全不抖** |

## 當時的判斷（尚未完成肇因驗證）

- 當時觀察到 Windows／DX12 拖曳縮放時，畫面像是舊畫面被拉伸，再換成新畫面；版面紀錄與換後端實驗支持問題在呈現路徑，但沒有直接量到交換鏈與 DWM 的時序。
- OpenGL 在當時測試的機器上沒有這個現象。這不能推論成 DX12 必然會抖，或 OpenGL 在所有機器上都不會抖。

## 目前的 workaround

`ui/src/main.rs` 的 `wgpu_options()`：

```mermaid
flowchart TD
    A{"沒設 WGPU_BACKEND？"}
    A -- 是 --> B{"向 OpenGL 要得到顯示卡？"}
    B -- 要得到 --> C["用 OpenGL"]
    B -- 要不到 --> D["退回 DX12<br/>（這台機器的 Vulkan 會崩潰）"]
    A -- 否 --> E["照使用者設的<br/>（dx12 / vulkan / gl）"]
```

- 呈現模式同時改成 `AutoNoVsync`、最多排一幀。egui 只在有變化時才重畫，所以不會多耗電。
- 想改回 DX12 或指定其他後端：啟動前設環境變數 `WGPU_BACKEND`（`dx12`、`vulkan`、`gl`）。
- 只在 Windows 生效；macOS、Linux 不變。

## 踩到的坑

- 一開始 `main()` 開頭就先把 `WGPU_BACKEND` 設成 `dx12`（為了躲 Vulkan 當機），結果後面「沒設環境變數才選 OpenGL」的判斷永遠不成立。現在改成：選後端的邏輯集中在 `wgpu_options()`，OpenGL 不行才設成 `dx12`。
- 判斷哪一種後端在跑，最快的是在建立視窗時印出 `adapter.get_info()`。
- 更換後端會影響貼圖行為，改完後要再確認公式、圖表有沒有色塊，見 [排錯紀錄：公式色塊](troubleshooting-math-color-blocks.md)。

## 2026-12-10：追查上游與退出 workaround 的條件

**原始碼調查階段找到與症狀吻合的上游機制與修正。** 當時只核對程式碼、提交歷史與上游資料，尚未完成 GUI 對照；後續使用者測試已將差異縮小至 Hwnd／Visual 呈現路徑，詳見本文開頭連結的實驗紀錄。

### 已核對的版本與實作

`Cargo.lock` 鎖定 eframe／egui-wgpu 0.37.0、wgpu／wgpu-hal 30.0.1、winit 0.30.13。核對的是本機 Cargo registry 中這些版本的原始碼。

| 環節 | 原始碼證據 | 意義 |
|---|---|---|
| winit 0.30.13 | `src/platform_impl/windows/event_loop.rs` 從 `WM_SIZE` 發出 `Resized` | 收到事件後立即畫，仍可能晚於 Windows 提交新視窗矩形的時機 |
| eframe 0.37.0 | `src/native/wgpu_integration.rs::on_window_event` 在有效的 `Resized` 中設 `repaint_asap`，後續要求重畫時回傳 `RepaintNow` | 已有同步重畫路徑；不能把原因簡化成「eframe 忘了要求重畫」 |
| wgpu-hal 30.0.1 | `src/dx12/mod.rs` 使用 `DXGI_SCALING_STRETCH`；`Queue::present` 沒有 `DXGI_PRESENT_RESTART` | 舊尺寸畫格未被明確丟棄，與上游修正針對的路徑吻合 |
| wgpu-types 30.0.1 | `src/backend.rs` 的 `Dx12SwapchainKind` 預設為 `DxgiFromHwnd` | 「測過 DX12」還不足以代表測過 DirectComposition 呈現路徑 |

### 上游已釐清的兩個環節

1. **舊尺寸畫格仍在呈現佇列裡。** [wgpu #10548](https://github.com/gfx-rs/wgpu/pull/10548) 已於 2026-11-14 合併：交換鏈建立／縮放後，第一次呈現以 `DXGI_PRESENT_RESTART` 清除舊畫格。[wgpu 31.0.0 發布說明](https://github.com/gfx-rs/wgpu/releases/tag/v31.0.0) 已列入這項修正；本專案的 30.0.1 沒有。這也解釋為什麼只改 vsync、Mailbox 或最大延遲不一定有效。旗標語意見 [Microsoft DXGI_PRESENT](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/dxgi-present)。
2. **重畫發生得太晚。** [winit #4740](https://github.com/rust-windowing/winit/pull/4740) 提議在 `WM_NCCALCSIZE` 內同步送出縮放事件，在新視窗矩形提交前完成畫面更新；2026-12-10 經 GitHub 連線工具查詢仍為 open。上游實驗搭配 DirectComposition 呈現；不能只升級 wgpu 就保證所有方向的拖曳都平順。

FEditor 另有整合點：`ui/src/win_frame.rs::frame_proc` 自行處理 `WM_NCCALCSIZE` 並直接返回，不會將這條訊息交給 winit 的原視窗程序。**即使未來納入 winit 的提早縮放事件修正，也必須檢查這個攔截是否擋住修正。** 直接把原程序補呼叫一次也不夠，因為原程序對無框視窗的尺寸計算可能覆寫自繪邊框；需要共同設計尺寸計算與事件交付。

### 建議的驗證順序

1. 建立最小 eframe 視窗，對照原生標題列與 FEditor 自繪標題列，記錄 GPU／驅動、DPI、實際後端與呈現模式。先固定 DX12，避免同時改變多個因素。
2. 比較現行 wgpu 30.0.1 與包含 #10548 的版本；eframe 0.37 的 egui-wgpu 依賴 `wgpu = "30.0"`，單獨加一個 wgpu 31 相依套件不會替換它的呈現路徑。應使用相容的 eframe 升級，或在隔離實驗中回移上游修正。
3. 再比較 `WGPU_DX12_PRESENTATION_SYSTEM=Hwnd`／`Visual`，最後驗證提早縮放事件。測試右／下邊、左／上邊及四角；左／上會同時改變原點，不能只測下緣。
4. 記錄 `WM_NCCALCSIZE → WM_SIZE → configure → present` 的時間與尺寸，搭配慢速錄影或呈現追蹤。以「相同 DX12 下修正前抖、修正後穩定」建立因果證據，再移除預設 OpenGL。
5. 回歸最大化、還原、Snap、多螢幕／DPI、工作列自動隱藏，以及公式／圖表。`maximized_area()` 底部減 1 像素是為 OpenGL 全螢幕症狀加的例外，可在通過驗證後單獨評估移除；最大化使用工作區的基本行為應保留。

原始碼調查時先保留 OpenGL 作為暫時相容措施；後續實驗分支已改用 DX12／Visual。不要再把其他症狀一併歸因於它：Vulkan 的 `0xC0000005` 缺少 faulting module／堆疊，尚不能定位；公式色塊在 DX12 也有紀錄，不能當成 OpenGL 新造成的問題。最大化收到 `WM_DISPLAYCHANGE` 也只代表相關事件，尚不足以單獨證明驅動為何還原視窗。
