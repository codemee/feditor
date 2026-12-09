//! Linux：偵測系統是淺色還是深色。
//!
//! winit 0.30 在 Linux 上查不到系統配色（`system_theme()` 永遠是 `None`），egui 於是退回
//! `fallback_theme`（預設深色），「跟隨系統」就一直是深色。這裡自己問桌面環境，再把結果設成 egui 的 `fallback_theme`：
//! 1. XDG Desktop Portal 的 `org.freedesktop.appearance color-scheme`（GNOME、KDE 等都有；`1` 是深色）；
//! 2. `gsettings` 的 `org.gnome.desktop.interface color-scheme`（`prefer-dark` 是深色）；
//! 3. GTK 主題名稱以 `dark` 結尾（例如 `Yaru-dark`）。
//!
//! 背景執行緒每隔幾秒問一次（用 `gdbus`／`gsettings` 指令，沒有的話就查不到），有變化就請視窗重繪。

use eframe::egui::{self, Theme};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// 0：還不知道；1：淺色；2：深色。
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// portal 回傳的文字（`(<<uint32 1>>,)`）→ 是不是深色。`0`（沒有偏好）與 `2`（淺色）都算淺色。
fn parse_portal(text: &str) -> Option<bool> {
    let digits: String = text
        .rsplit("uint32")
        .next()?
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    match digits.as_str() {
        "1" => Some(true),
        "0" | "2" => Some(false),
        _ => None,
    }
}

/// `gsettings get … color-scheme` 的輸出（`'prefer-dark'`）→ 是不是深色。
fn parse_color_scheme(text: &str) -> Option<bool> {
    let value = text.trim().trim_matches('\'');
    match value {
        "prefer-dark" => Some(true),
        "default" | "prefer-light" => Some(false),
        _ => None,
    }
}

/// GTK 主題名稱 → 是不是深色（名稱以 `dark` 結尾，不分大小寫）。
fn parse_gtk_theme(text: &str) -> Option<bool> {
    let name = text.trim().trim_matches('\'').to_lowercase();
    if name.is_empty() {
        None
    } else {
        Some(name.ends_with("dark"))
    }
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 問桌面環境現在是不是深色；都查不到回傳 `None`。
fn detect() -> Option<bool> {
    run(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.Settings.Read",
            "org.freedesktop.appearance",
            "color-scheme",
        ],
    )
    .and_then(|t| parse_portal(&t))
    .or_else(|| {
        run(
            "gsettings",
            &["get", "org.gnome.desktop.interface", "color-scheme"],
        )
        .and_then(|t| parse_color_scheme(&t))
    })
    .or_else(|| {
        run(
            "gsettings",
            &["get", "org.gnome.desktop.interface", "gtk-theme"],
        )
        .and_then(|t| parse_gtk_theme(&t))
    })
}

fn store(dark: Option<bool>) -> bool {
    let new = match dark {
        Some(true) => 2,
        Some(false) => 1,
        None => return false,
    };
    CURRENT.swap(new, Ordering::SeqCst) != new
}

/// 啟動時呼叫一次：先同步查一次（第一個畫面就是對的配色），再開背景執行緒追蹤變化。
pub fn start(ctx: &egui::Context) {
    store(detect());
    apply(ctx);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(2));
            if store(detect()) {
                ctx.request_repaint();
            }
        }
    });
}

/// 把偵測到的結果設成 egui 的 `fallback_theme`（「跟隨系統」查不到時用的那個）。每個畫面呼叫，沒變就什麼也不做。
pub fn apply(ctx: &egui::Context) {
    let theme = match CURRENT.load(Ordering::SeqCst) {
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => return,
    };
    if ctx.options(|o| o.fallback_theme) != theme {
        ctx.options_mut(|o| o.fallback_theme = theme);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_color_scheme_one_is_dark_zero_and_two_are_light() {
        assert_eq!(parse_portal("(<<uint32 1>>,)\n"), Some(true));
        assert_eq!(parse_portal("(<<uint32 0>>,)\n"), Some(false));
        assert_eq!(parse_portal("(<<uint32 2>>,)\n"), Some(false));
        assert_eq!(parse_portal("(<<uint32 7>>,)"), None);
        assert_eq!(parse_portal(""), None);
    }

    #[test]
    fn gsettings_color_scheme_and_gtk_theme_names() {
        assert_eq!(parse_color_scheme("'prefer-dark'\n"), Some(true));
        assert_eq!(parse_color_scheme("'default'\n"), Some(false));
        assert_eq!(parse_color_scheme("'prefer-light'"), Some(false));
        assert_eq!(parse_color_scheme("'weird'"), None);
        assert_eq!(parse_gtk_theme("'Yaru-dark'\n"), Some(true));
        assert_eq!(parse_gtk_theme("'Yaru'\n"), Some(false));
        assert_eq!(parse_gtk_theme("''"), None);
    }

    #[test]
    fn a_change_is_reported_once_and_unknown_keeps_the_old_value() {
        CURRENT.store(0, Ordering::SeqCst);
        assert!(store(Some(true)));
        assert!(!store(Some(true)), "沒變不重繪");
        assert!(!store(None), "查不到就維持原值");
        assert_eq!(CURRENT.load(Ordering::SeqCst), 2);
        assert!(store(Some(false)));
    }
}
