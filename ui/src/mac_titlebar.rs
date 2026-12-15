//! macOS：讓紅黃綠按鈕和工具列垂直置中對齊，並回報是否處於全螢幕。
//!
//! 內容延伸到標題列之後，系統仍把按鈕放在 28pt 高的標題列中央，工具列比較高，按鈕看起來偏上。
//! 系統重排（改視窗標題、縮放、進出全螢幕）時會把手動移動過的按鈕放回去，搶不贏。
//! 所以改用系統自己的做法：掛一條空的 `NSToolbar`（`unifiedCompact` 樣式），標題列會跟著加高，
//! 紅黃綠按鈕由系統垂直置中，不需要手動調整任何 frame。

use std::sync::atomic::{AtomicBool, Ordering};

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSToolbar, NSView, NSWindow, NSWindowStyleMask, NSWindowToolbarStyle};
use objc2_foundation::NSString;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// 已經掛上工具列。
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// 非全螢幕時掛著空的工具列（第一次呼叫時掛上，離開全螢幕後重新掛上），回傳目前是否為全螢幕。
pub fn sync(handle: &impl HasWindowHandle) -> bool {
    let Some(window) = window_of(handle) else {
        return false;
    };
    let fullscreen = window.styleMask().contains(NSWindowStyleMask::FullScreen);
    let installed = INSTALLED.load(Ordering::Relaxed);
    if fullscreen && installed {
        // 全螢幕時系統會把這條工具列當成自動隱藏的覆蓋層，滑鼠靠近上緣就滑出來，
        // 蓋住我們自繪的工具列、讓按鈕按不到；沒有紅黃綠按鈕要對齊，所以先拿掉
        window.setToolbar(None);
        INSTALLED.store(false, Ordering::Relaxed);
    } else if !fullscreen && !installed {
        install(&window);
        INSTALLED.store(true, Ordering::Relaxed);
    }
    fullscreen
}

fn install(window: &NSWindow) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let toolbar = NSToolbar::initWithIdentifier(
        mtm.alloc::<NSToolbar>(),
        &NSString::from_str("feditor.titlebar"),
    );
    toolbar.setShowsBaselineSeparator(false);
    window.setToolbar(Some(&toolbar));
    window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
}

fn window_of(handle: &impl HasWindowHandle) -> Option<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(h) = handle.window_handle().ok()?.as_raw() else {
        return None;
    };
    let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
    view.window()
}
