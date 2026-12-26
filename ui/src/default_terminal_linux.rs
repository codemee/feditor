//! Linux 的「系統的預設終端機」：登記、還原、查詢（見 `default_terminal.rs` 與 `docs/default-terminal.md`）。

use crate::desktop_entry::{data_home, exec_quote};
use feditor_core::i18n::t;
use feditor_core::tf;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 和編輯器的 `feditor.desktop` 分開：沒有參數時要開終端機，不是編輯器；也只有設成預設時才存在，
/// 不然 `xdg-terminal-exec` 沒有指定預設終端機的時候會自己挑到它。
const ENTRY: &str = "feditor-terminal.desktop";
const LIST: &str = "xdg-terminals.list";
const KDE_GROUP: &str = "[General]";
const KDE_COMMAND: &str = "TerminalApplication";
const KDE_SERVICE: &str = "TerminalService";

/// 要寫的位置與目前的桌面（測試用暫存資料夾，才不會動到使用者真正的設定）。
struct System {
    /// `$XDG_CONFIG_HOME`。
    config: PathBuf,
    /// `$XDG_DATA_HOME`。
    data: PathBuf,
    /// KDE 原本的設定記在這裡，取消時還原。
    backup: PathBuf,
    /// `$XDG_CURRENT_DESKTOP`，小寫，優先的在前（`ubuntu:GNOME` → `ubuntu`、`gnome`）。
    desktops: Vec<String>,
    /// 有沒有 `xdg-terminal-exec`。
    has_launcher: bool,
}

fn fail(path: &Path, e: std::io::Error) -> String {
    tf!("無法設定預設終端機：{}", format!("{}: {e}", path.display()))
}

/// 沒有這個檔案是空字串；讀不到（權限、不是 UTF-8）是錯誤，不能當成空的再寫回去。
fn read(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        result => result.map_err(|e| fail(path, e)),
    }
}

/// 內容有變才寫；空的就刪掉檔案。
fn write(path: &Path, text: &str) -> Result<(), String> {
    if read(path)? == text {
        return Ok(());
    }
    if text.is_empty() {
        return std::fs::remove_file(path).map_err(|e| fail(path, e));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(dir, e))?;
    }
    std::fs::write(path, text).map_err(|e| fail(path, e))
}

/// `xdg-terminals.list` 拿掉 FEditor 那一行；`first` 時再放到最前面。其他行原樣保留。
fn edit_list(text: &str, first: bool) -> String {
    let head = first.then_some(ENTRY);
    head.into_iter()
        .chain(text.lines().filter(|l| l.trim() != ENTRY))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// 清單裡第一個指名的終端機（`#` 是註解，`+`、`-`、`/` 開頭的是指示，不是選擇）。
fn first_entry(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(['#', '+', '-', '/']))
}

/// INI 檔 `group` 這一段的範圍：（標題的行號, 下一段的行號）。
fn group_range(lines: &[&str], group: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| l.trim() == group)?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |n| start + 1 + n);
    Some((start, end))
}

fn is_key(line: &str, key: &str) -> bool {
    line.split_once('=').is_some_and(|(k, _)| k.trim() == key)
}

fn ini_get(text: &str, group: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let (start, end) = group_range(&lines, group)?;
    let line = lines[start + 1..end].iter().find(|l| is_key(l, key))?;
    line.split_once('=').map(|(_, v)| v.trim().to_owned())
}

/// 設定（`None` 是拿掉）`group` 裡的 `key`，其他內容不動。
fn ini_set(text: &str, group: &str, key: &str, value: Option<&str>) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    let new = value.map(|v| format!("{key}={v}"));
    if let Some((start, end)) = group_range(&lines, group) {
        let at = (start + 1..end).find(|&i| is_key(lines[i], key));
        let range = at.map_or(start + 1..start + 1, |i| i..i + 1);
        lines.splice(range, new.as_deref());
    } else if let Some(new) = &new {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push("");
        }
        lines.extend([group, new]);
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

impl System {
    fn current() -> Result<Self, String> {
        let missing = || t("找不到使用者的家目錄").to_owned();
        let data = data_home().ok_or_else(missing)?;
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
            .ok_or_else(missing)?;
        let backup = crate::settings::Settings::default_path()
            .and_then(|p| p.parent().map(|d| d.join("default-terminal-backup.txt")))
            .ok_or_else(missing)?;
        Ok(Self {
            config,
            data,
            backup,
            desktops: std::env::var("XDG_CURRENT_DESKTOP")
                .unwrap_or_default()
                .split(':')
                .filter(|d| !d.is_empty())
                .map(str::to_lowercase)
                .collect(),
            has_launcher: crate::terminal::exists_in_path("xdg-terminal-exec"),
        })
    }

    fn is_kde(&self) -> bool {
        self.desktops.iter().any(|d| d == "kde")
    }

    fn entry(&self) -> PathBuf {
        self.data.join("applications").join(ENTRY)
    }

    /// 舊版 `xdg-terminal-exec`（Ubuntu 24.04 的是 2023 年版）只在這裡找，不看 `applications`；新版不看這裡。
    fn old_entry(&self) -> PathBuf {
        self.data.join("xdg-terminals").join(ENTRY)
    }

    fn kdeglobals(&self) -> PathBuf {
        self.config.join("kdeglobals")
    }

    /// 這個桌面會看的清單，優先的在前：各桌面自己的，最後是通用的。
    fn lists(&self) -> Vec<PathBuf> {
        self.desktops
            .iter()
            .map(|d| self.config.join(format!("{d}-{LIST}")))
            .chain([self.config.join(LIST)])
            .collect()
    }

    /// 使用者的設定資料夾裡所有的清單，包括別的桌面的。
    fn all_lists(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.config)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n == LIST || n.ends_with(&format!("-{LIST}")))
            })
            .collect()
    }

    fn kde_is_mine(&self) -> bool {
        read(&self.kdeglobals())
            .is_ok_and(|text| ini_get(&text, KDE_GROUP, KDE_SERVICE).as_deref() == Some(ENTRY))
    }

    fn is_default(&self) -> bool {
        if !self.entry().exists() {
            return false;
        }
        if self.is_kde() {
            return self.kde_is_mine();
        }
        self.lists()
            .iter()
            .find_map(|p| first_entry(&read(p).ok()?).map(|e| e == ENTRY))
            .unwrap_or(false)
    }

    /// `.desktop` 裡與 `kdeglobals` 裡要執行的指令（兩種檔案的跳脫規則相同）。
    fn command(exe: &Path) -> Result<String, String> {
        let exe = exe.to_string_lossy();
        if exe.contains(['\n', '\r']) {
            return Err(tf!("執行檔路徑含有換行，無法寫進 .desktop：{}", exe));
        }
        Ok(format!("{} --open-terminal", exec_quote(&exe)))
    }

    /// 寫（或更新成 `exe` 目前位置的）`.desktop`。`TryExec` 讓 FEditor 被刪掉之後，桌面自動改用下一個終端機。
    fn write_entry(&self, exe: &Path) -> Result<(), String> {
        let text = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=FEditor\n\
             GenericName=Terminal\n\
             Exec={command}\n\
             TryExec={path}\n\
             Icon=utilities-terminal\n\
             Terminal=false\n\
             NoDisplay=true\n\
             Categories=System;TerminalEmulator;\n\
             X-TerminalArgExec=-e\n\
             X-TerminalArgDir=--cwd=\n\
             X-FEditor-Managed=true\n",
            command = Self::command(exe)?,
            path = exe.to_string_lossy().replace('\\', "\\\\"),
        );
        write(&self.old_entry(), &text)?;
        write(&self.entry(), &text)
    }

    fn write_kde(&self, exe: &Path) -> Result<(), String> {
        let path = self.kdeglobals();
        let mut text = read(&path)?;
        if !self.kde_is_mine() {
            let old: String = [KDE_COMMAND, KDE_SERVICE]
                .iter()
                .filter_map(|k| Some(format!("{k}\t{}\n", ini_get(&text, KDE_GROUP, k)?)))
                .collect();
            write(&self.backup, &old)?;
        }
        text = ini_set(&text, KDE_GROUP, KDE_COMMAND, Some(&Self::command(exe)?));
        text = ini_set(&text, KDE_GROUP, KDE_SERVICE, Some(ENTRY));
        write(&path, &text)
    }

    fn register(&self, exe: &Path) -> Result<(), String> {
        if !self.is_kde() && !self.has_launcher {
            return Err(t("這個桌面要先安裝 xdg-terminal-exec，才能指定預設終端機。請用系統的套件管理員安裝，再試一次。").to_owned());
        }
        let write_all = || {
            self.write_entry(exe)?;
            for path in self.lists() {
                // 通用的一定要有；桌面自己的清單會蓋過它，所以已經有的也要改
                if path.ends_with(LIST) || path.exists() {
                    write(&path, &edit_list(&read(&path)?, true))?;
                }
            }
            if self.is_kde() { self.write_kde(exe) } else { Ok(()) }
        };
        let result = write_all();
        if result.is_err() {
            let _ = self.unregister(); // 不要留下寫了一半的登記
        }
        result
    }

    /// 只拿掉自己的：使用者之後改選的別的終端機不動。有一項失敗，其他的照樣還原，最後回報第一個錯誤。
    fn unregister(&self) -> Result<(), String> {
        let lists = self
            .all_lists()
            .into_iter()
            .map(|path| write(&path, &edit_list(&read(&path)?, false)));
        let mut results: Vec<Result<(), String>> = lists.collect();
        let kde = if self.kde_is_mine() { self.restore_kde() } else { Ok(()) };
        if kde.is_ok() {
            results.push(write(&self.backup, "")); // 還原失敗時留著，可以再試
        }
        results.extend([kde, write(&self.old_entry(), ""), write(&self.entry(), "")]);
        results.into_iter().collect()
    }

    fn restore_kde(&self) -> Result<(), String> {
        let old = read(&self.backup)?;
        let old: BTreeMap<&str, &str> = old.lines().filter_map(|l| l.split_once('\t')).collect();
        let path = self.kdeglobals();
        let mut text = read(&path)?;
        for key in [KDE_COMMAND, KDE_SERVICE] {
            text = ini_set(&text, KDE_GROUP, key, old.get(key).copied());
        }
        write(&path, &text)
    }

    fn refresh(&self, exe: &Path) -> Result<(), String> {
        if self.is_default() {
            self.write_entry(exe)?;
        }
        if self.kde_is_mine() {
            self.write_kde(exe)?;
        }
        Ok(())
    }
}

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

pub fn is_default() -> bool {
    System::current().is_ok_and(|s| s.is_default())
}

pub fn apply(on: bool) -> Result<(), String> {
    let system = System::current()?;
    if on {
        system.register(&exe()?)
    } else {
        system.unregister()
    }
}

pub fn refresh() -> Result<(), String> {
    System::current()?.refresh(&exe()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(dir: &Path, desktops: &[&str]) -> System {
        let config = dir.join("config");
        std::fs::create_dir_all(&config).unwrap();
        System {
            config,
            data: dir.join("data"),
            backup: dir.join("feditor/backup.txt"),
            desktops: desktops.iter().map(|d| (*d).to_owned()).collect(),
            has_launcher: true,
        }
    }

    /// `dir` 底下所有的檔案與內容。
    fn files(dir: &Path) -> BTreeMap<PathBuf, String> {
        let mut out = BTreeMap::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(files(&path));
            } else {
                out.insert(path.clone(), std::fs::read_to_string(&path).unwrap());
            }
        }
        out
    }

    #[test]
    fn the_desktop_entry_is_a_terminal_and_follows_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let s = system(dir.path(), &["gnome"]);
        s.register(Path::new("/opt/my apps/feditor")).unwrap();
        assert!(s.is_default());
        let text = std::fs::read_to_string(s.entry()).unwrap();
        for line in [
            "Exec=\"/opt/my apps/feditor\" --open-terminal",
            "TryExec=/opt/my apps/feditor",
            "Categories=System;TerminalEmulator;",
            "X-TerminalArgExec=-e",
            "X-TerminalArgDir=--cwd=",
        ] {
            assert!(text.lines().any(|l| l == line), "{line}\n{text}");
        }
        s.refresh(Path::new("/new/feditor")).unwrap();
        let text = std::fs::read_to_string(s.entry()).unwrap();
        assert!(text.contains("\"/new/feditor\"") && !text.contains("/opt/"));
        let old = dir.path().join("data/xdg-terminals/feditor-terminal.desktop");
        assert_eq!(std::fs::read_to_string(old).unwrap(), text, "舊版 xdg-terminal-exec 找的位置");
        s.unregister().unwrap();
        assert!(!s.is_default() && files(dir.path()).is_empty());
        s.refresh(Path::new("/new/feditor")).unwrap();
        assert!(files(dir.path()).is_empty(), "沒開著就什麼都不寫");
    }

    #[test]
    fn lists_put_feditor_first_and_come_back_exactly_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let s = system(dir.path(), &["ubuntu", "gnome"]);
        // 桌面自己的清單優先，只改通用的不會生效
        let ubuntu = s.config.join("ubuntu-xdg-terminals.list");
        let other = s.config.join("sway-xdg-terminals.list");
        std::fs::write(&ubuntu, "# 我的\n-xterm.desktop\nkitty.desktop\n").unwrap();
        std::fs::write(&other, "foot.desktop\n").unwrap();
        let before = files(dir.path());
        s.register(Path::new("/x/feditor")).unwrap();
        s.register(Path::new("/x/feditor")).unwrap();
        assert!(s.is_default());
        assert_eq!(
            std::fs::read_to_string(&ubuntu).unwrap(),
            "feditor-terminal.desktop\n# 我的\n-xterm.desktop\nkitty.desktop\n"
        );
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "foot.desktop\n");
        s.unregister().unwrap();
        assert_eq!(files(dir.path()), before);

        // 使用者之後改選別的：不算預設，啟動時不搶回來，取消時留著他選的
        s.register(Path::new("/x/feditor")).unwrap();
        std::fs::write(&ubuntu, "ptyxis.desktop\nfeditor-terminal.desktop\n").unwrap();
        assert!(!s.is_default());
        s.refresh(Path::new("/y/feditor")).unwrap();
        assert_eq!(
            std::fs::read_to_string(&ubuntu).unwrap(),
            "ptyxis.desktop\nfeditor-terminal.desktop\n"
        );
        s.unregister().unwrap();
        assert_eq!(std::fs::read_to_string(&ubuntu).unwrap(), "ptyxis.desktop\n");
    }

    #[test]
    fn kde_uses_its_own_setting_and_gets_the_old_one_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = system(dir.path(), &["kde"]);
        s.has_launcher = false; // KDE 不需要它
        for before in [
            "[Colors]\nx=1\n\n[General]\nTerminalApplication=kitty\nTerminalService=kitty.desktop\nfont=A\n\n[KDE]\ny=2\n",
            "[General]\nfont=A\n\n[KDE]\nTerminalService=not this one\n",
        ] {
            std::fs::write(s.kdeglobals(), before).unwrap();
            s.register(Path::new("/my apps/feditor")).unwrap();
            s.register(Path::new("/new/feditor")).unwrap();
            assert!(s.is_default());
            let text = std::fs::read_to_string(s.kdeglobals()).unwrap();
            assert_eq!(ini_get(&text, KDE_GROUP, KDE_SERVICE).as_deref(), Some(ENTRY));
            assert_eq!(
                ini_get(&text, KDE_GROUP, KDE_COMMAND).as_deref(),
                Some("\"/new/feditor\" --open-terminal")
            );
            assert_eq!(ini_get(&text, KDE_GROUP, "font").as_deref(), Some("A"));
            s.unregister().unwrap();
            assert!(!s.is_default());
            let text = std::fs::read_to_string(s.kdeglobals()).unwrap();
            for key in [KDE_COMMAND, KDE_SERVICE, "font"] {
                assert_eq!(ini_get(&text, KDE_GROUP, key), ini_get(before, KDE_GROUP, key));
            }
            assert_eq!(files(dir.path()).len(), 1, "只剩 kdeglobals");
        }
        // 開著的時候使用者在系統設定改選別的：取消時不動
        s.register(Path::new("/x/feditor")).unwrap();
        std::fs::write(s.kdeglobals(), "[General]\nTerminalService=foot.desktop\n").unwrap();
        assert!(!s.is_default());
        s.unregister().unwrap();
        assert_eq!(
            std::fs::read_to_string(s.kdeglobals()).unwrap(),
            "[General]\nTerminalService=foot.desktop\n"
        );
    }

    #[test]
    fn a_desktop_that_cannot_choose_a_terminal_or_a_failed_write_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = system(dir.path(), &["sway"]);
        s.has_launcher = false;
        assert!(s.register(Path::new("/x/feditor")).unwrap_err().contains("xdg-terminal-exec"));
        assert!(files(dir.path()).is_empty());
        // 清單寫不進去（是資料夾）：先寫好的 .desktop 要拿掉
        s.has_launcher = true;
        std::fs::create_dir(s.config.join("sway-xdg-terminals.list")).unwrap();
        assert!(s.register(Path::new("/x/feditor")).is_err());
        assert!(!s.is_default());
        assert!(files(dir.path()).is_empty(), "{:?}", files(dir.path()));
    }

    #[test]
    fn ini_values_can_be_added_to_a_file_without_the_group() {
        assert_eq!(ini_set("", KDE_GROUP, "a", Some("1")), "[General]\na=1\n");
        assert_eq!(ini_set("[X]\nb=2\n", KDE_GROUP, "a", Some("1")), "[X]\nb=2\n\n[General]\na=1\n");
        assert_eq!(ini_set("[X]\nb=2\n", KDE_GROUP, "a", None), "[X]\nb=2\n");
    }
}
