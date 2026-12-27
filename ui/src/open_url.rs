//! 用系統的方式開網址（Windows）。
//!
//! egui 的 `ctx.open_url`（終端機裡 Ctrl＋點網址、預設的超連結、預覽裡的連結…）在 Windows 上交給 `webbrowser` 套件，
//! 它用 `AssocQueryStringW("http")` 查預設瀏覽器的命令列再自己啟動；有些機器上這個查詢會失敗
//! （`ERROR_NO_ASSOCIATION`，例如預設瀏覽器是 Dia 這類商店版應用程式，或預設應用程式的登記被改過），
//! 失敗只寫進記錄，畫面上完全沒有反應。`ShellExecute` 是 Windows 自己決定怎麼開，PowerShell 的 `Start-Process`、
//! 檔案總管都走這條，這些情況都開得出來。
//!
//! 作法：每個畫面結束時把 egui 這個畫面要開的 `http`、`https`、`mailto` 網址取走，改用 `ShellExecute` 開；
//! 別種網址（`file:`、`ms-msdt:` 之類）不攔，維持原本的處理，不把任意協定直接交給系統。其他平台完全不動。

use eframe::egui;

/// 這個網址要不要由我們自己開：只有網頁與郵件連結。
pub fn shell_openable(url: &str) -> bool {
    let head = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    head.starts_with("http://") || head.starts_with("https://") || head.starts_with("mailto:")
}

/// 取走這個畫面裡 egui 要開的網頁與郵件連結，一個一個交給 `open`；其他指令原封不動留給 egui／eframe。
pub fn take_urls(ctx: &egui::Context, mut open: impl FnMut(&str)) {
    ctx.output_mut(|o| {
        o.commands.retain(|c| match c {
            egui::OutputCommand::OpenUrl(u) if shell_openable(&u.url) => {
                open(&u.url);
                false
            }
            _ => true,
        });
    });
}

/// 取走這個畫面裡要開的 `ssh:` 連結，由 FEditor 自己問過再連線：瀏覽器開不了這種連結。
/// 格式不對的也取走（之後會說明原因），不交給瀏覽器。
pub fn take_ssh_urls(ctx: &egui::Context) -> Vec<String> {
    let mut urls = Vec::new();
    ctx.output_mut(|o| {
        o.commands.retain(|c| match c {
            egui::OutputCommand::OpenUrl(u) if is_ssh(&u.url) => {
                urls.push(u.url.trim().to_owned());
                false
            }
            _ => true,
        });
    });
    urls
}

fn is_ssh(url: &str) -> bool {
    url.trim_start()
        .get(..4)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("ssh:"))
}

/// 用 `ShellExecute` 開網址；回傳有沒有成功交給系統（大於 32 才算）。
#[cfg(windows)]
pub fn shell_open(url: &str) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let (verb, target) = (wide("open"), wide(url));
    // SAFETY: 參數都是以 0 結尾的 UTF-16 字串，其餘是空指標
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    result as usize > 32
}

/// 離開 `App::ui`（不論從哪裡 return）時，把這個畫面要開的網址改用系統的方式開。Windows 以外什麼也不做。
pub struct OpenUrlGuard(pub egui::Context);

impl Drop for OpenUrlGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        take_urls(&self.0, |url| {
            if !shell_open(url) {
                eprintln!("無法開啟網址：{url}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_links_are_taken_over() {
        for ok in ["https://a.b", "HTTP://a.b/x", "mailto:x@y.z"] {
            assert!(shell_openable(ok), "{ok}");
        }
        for bad in [
            "file:///C:/Windows/notepad.exe",
            "ms-msdt:/id",
            "javascript:alert(1)",
            "ftp://a.b",
            "C:\\Windows\\notepad.exe",
            "",
            "é",
        ] {
            assert!(!shell_openable(bad), "{bad}");
        }
    }

    #[test]
    fn take_urls_removes_only_the_links_it_opens_and_keeps_every_other_command() {
        let ctx = egui::Context::default();
        ctx.output_mut(|o| {
            o.commands
                .push(egui::OutputCommand::OpenUrl(egui::OpenUrl::new_tab(
                    "https://example.com/a",
                )));
            o.commands
                .push(egui::OutputCommand::OpenUrl(egui::OpenUrl::new_tab(
                    "file:///C:/x",
                )));
            o.commands
                .push(egui::OutputCommand::CopyText("hi".to_owned()));
            o.commands
                .push(egui::OutputCommand::OpenUrl(egui::OpenUrl::new_tab(
                    "mailto:a@b.c",
                )));
        });
        let mut opened = Vec::new();
        take_urls(&ctx, |u| opened.push(u.to_owned()));
        assert_eq!(opened, ["https://example.com/a", "mailto:a@b.c"]);
        let left: Vec<String> = ctx.output(|o| {
            o.commands
                .iter()
                .map(|c| match c {
                    egui::OutputCommand::OpenUrl(u) => format!("open {}", u.url),
                    egui::OutputCommand::CopyText(t) => format!("copy {t}"),
                    _ => "other".to_owned(),
                })
                .collect()
        });
        assert_eq!(left, ["open file:///C:/x", "copy hi"]);
    }
}
