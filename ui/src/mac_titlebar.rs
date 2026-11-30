//! macOS：讓紅黃綠按鈕和工具列垂直置中對齊，並回報是否處於全螢幕。
//!
//! 內容延伸到標題列之後，系統仍把按鈕放在 28pt 高的標題列中央；工具列比較高，
//! 所以把放按鈕的標題列容器拉高到和工具列一樣，按鈕就跟著置中。
//! 系統在縮放、全螢幕切換時會把容器還原，所以每個畫面都檢查一次，不一樣才設。

use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowButton, NSWindowStyleMask};
use objc2_foundation::NSRect;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// 往上微調的點數。
const NUDGE_UP: f64 = 0.0;

/// 把標題列容器高度設成 `bar_height`，回傳目前是否為全螢幕。
pub fn sync(handle: &impl HasWindowHandle, bar_height: f32) -> bool {
    let Some(window) = window_of(handle) else {
        return false;
    };
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return true;
    }
    let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else {
        return false;
    };
    // 關閉鈕 → NSTitlebarView → NSTitlebarContainerView
    let Some(container) = (unsafe { close.superview().and_then(|v| v.superview()) }) else {
        return false;
    };
    let Some(content) = window.contentView() else {
        return false;
    };
    let h = bar_height as f64;
    // 需要時可往上微調（工具列改成往下挪 3pt 去對齊按鈕，所以目前不用）
    let top = content.frame().size.height + NUDGE_UP;
    let want = NSRect::new(
        objc2_foundation::NSPoint::new(0.0, top - h),
        objc2_foundation::NSSize::new(container.frame().size.width, h),
    );
    let have = container.frame();
    if (have.size.height - h).abs() > 0.5 || (have.origin.y - (top - h)).abs() > 0.5 {
        container.setFrame(want);
    }
    false
}

fn window_of(handle: &impl HasWindowHandle) -> Option<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(h) = handle.window_handle().ok()?.as_raw() else {
        return None;
    };
    let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
    view.window()
}
