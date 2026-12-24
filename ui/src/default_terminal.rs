//! 讓 FEditor 當作業系統的「預設終端機」（和設定裡的「預設終端機」＝新終端機要執行哪個 shell 不同）。
//!
//! 有沒有開著以**系統的登記為準**，不記在 FEditor 的設定檔：使用者之後在系統設定改成別的終端機，
//! 我們不會在下次啟動時又搶回來。
//!
//! - **Windows**：在檔案總管雙按 `.bat`、從「執行」打 `cmd` 等，程式需要主控台視窗時，系統的 `conhost.exe`
//!   會看 `HKCU\Console\%%Startup` 登記的兩個 COM 類別：`DelegationConsole`（接手主控台的 OpenConsole.exe）與
//!   `DelegationTerminal`（負責畫面的終端機）。後者登記成 FEditor，前者沿用 Windows Terminal 附的那一個
//!   （COM 傳遞控制代碼要用的介面轉接元件也是它登記的，所以需要裝著 Windows Terminal）。
//!   接手的部分在 `handoff.rs`。任何一步失敗，`conhost.exe` 都會退回自己開傳統的主控台視窗。
//! - **macOS**：系統沒有「預設終端機」的設定，實際上就是「雙按可執行的檔案用哪個 App 執行」：把 `.command`／`.tool`
//!   與 Unix 執行檔的「Shell」角色設成 FEditor（iTerm2 的「Make iTerm2 Default Term」也是這樣做）。
//! - **Linux** 還不支援：各桌面環境的設定不同（`xdg-terminal-exec` 的 `xdg-terminals.list`、KDE 的 `TerminalApplication`…），
//!   而且要先有「開終端機執行指定的程式」的命令列用法。

use std::path::Path;

/// 這個系統支不支援。
pub fn supported() -> bool {
    cfg!(any(all(windows, target_arch = "x86_64"), target_os = "macos"))
}

/// 系統現在的預設終端機是不是 FEditor。
pub fn is_default() -> bool {
    imp::is_default()
}

/// 設成預設終端機（`true`），或還原成原本的（`false`）。
pub fn apply(on: bool) -> Result<(), String> {
    imp::apply(on)
}

/// 啟動時呼叫：已經是預設終端機時，把登記的執行檔位置更新成目前的（程式搬了位置也會跟上）。
pub fn refresh() -> Result<(), String> {
    imp::refresh()
}

/// 雙按這個檔案的意思是不是「在終端機執行」（macOS）：`.command`、`.tool`，或沒有副檔名而且有執行權限的檔案。
/// `.sh` 之類的不算：雙按它們平常就是開來編輯。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn runs_in_terminal(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    match path.extension() {
        Some(ext) => ["command", "tool"].iter().any(|e| ext.eq_ignore_ascii_case(e)),
        None => is_executable(&meta),
    }
}

#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(windows)]
mod imp {
    use crate::file_assoc::imp::{delete_tree, delete_value, get, set};
    use feditor_core::i18n::t;
    use feditor_core::tf;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };

    const CLASSES: &str = r"Software\Classes";
    const CONSOLE: &str = "DelegationConsole";
    const TERMINAL: &str = "DelegationTerminal";

    /// 寫到登錄檔的哪裡（測試用另一組，才不會動到使用者真正的設定）。
    struct Keys {
        /// FEditor 的終端機 COM 類別，含大括號。
        clsid: &'static str,
        /// 系統讀預設終端機的機碼。
        startup: &'static str,
        /// 記住原本的預設終端機，取消時還原。
        backup: &'static str,
    }

    const KEYS: Keys = Keys {
        clsid: crate::handoff::CLSID_TEXT,
        startup: r"Console\%%Startup",
        backup: r"Software\FEditorDefaultTerminal",
    };

    /// Windows Terminal 各版本（正式、Preview、Canary）的 OpenConsole.exe 登記的類別。
    const CONSOLES: [&str; 3] = [
        "{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}",
        "{06EC847C-C0A5-46B8-92CB-7C92F6E35CD5}",
        "{A854D02A-F2FE-44A5-BB24-D03F4CF830D4}",
    ];

    fn class_key_exists(path: &str) -> bool {
        let path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let mut key = std::ptr::null_mut();
        // SAFETY: 以 0 結尾的 UTF-16 字串與有效的輸出指標；開成功就關掉
        unsafe {
            let ok = RegOpenKeyExW(HKEY_CLASSES_ROOT, path.as_ptr(), 0, KEY_READ, &mut key)
                == ERROR_SUCCESS;
            if ok {
                RegCloseKey(key);
            }
            ok
        }
    }

    /// 這個 COM 類別有沒有登記（套件版的登記在 `PackagedCom`，一般程式的在 `CLSID`）。
    fn has_class(clsid: &str) -> bool {
        class_key_exists(&format!(r"PackagedCom\ClassIndex\{clsid}"))
            || class_key_exists(&format!(r"CLSID\{clsid}"))
    }

    fn has_interface(iid: &str) -> bool {
        class_key_exists(&format!(r"PackagedCom\InterfaceIndex\{iid}"))
            || class_key_exists(&format!(r"Interface\{iid}\ProxyStubClsid32"))
    }

    fn same(a: Option<&str>, b: &str) -> bool {
        a.is_some_and(|a| a.eq_ignore_ascii_case(b))
    }

    pub fn is_default() -> bool {
        same(get(KEYS.startup, "", TERMINAL).as_deref(), KEYS.clsid)
    }

    pub fn apply(on: bool) -> Result<(), String> {
        if !on {
            return unregister(&KEYS);
        }
        // 接手主控台的 OpenConsole 與介面轉接元件都來自 Windows Terminal；太舊的版本用的是另一種交接介面
        let console = CONSOLES.into_iter().find(|c| has_class(c));
        let Some(console) = console.filter(|_| has_interface(crate::handoff::IID_TEXT)) else {
            return Err(t("需要先安裝新版的 Windows Terminal（系統用它附的元件把主控台程式交給 FEditor）。請從 Microsoft Store 安裝或更新，再試一次。").to_owned());
        };
        register(&KEYS, console, &exe()?)
    }

    pub fn refresh() -> Result<(), String> {
        if is_default() {
            register_class(&KEYS, &exe()?)
        } else {
            Ok(())
        }
    }

    fn exe() -> Result<String, String> {
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .map_err(|e| e.to_string())
    }

    /// 登記 COM 類別：系統要把程式交過來、FEditor 又沒在執行時，COM 用這一行把它開起來。
    fn register_class(keys: &Keys, exe: &str) -> Result<(), String> {
        let class = format!(r"CLSID\{}", keys.clsid);
        set(CLASSES, &class, "", "FEditor")
            .and_then(|()| {
                set(
                    CLASSES,
                    &format!(r"{class}\LocalServer32"),
                    "",
                    &format!("\"{exe}\" {}", crate::handoff::FLAG),
                )
            })
            .map_err(|e| tf!("無法設定預設終端機：{}", e))
    }

    fn register(keys: &Keys, console: &str, exe: &str) -> Result<(), String> {
        let fail = |e: String| tf!("無法設定預設終端機：{}", e);
        register_class(keys, exe)?;
        let old_terminal = get(keys.startup, "", TERMINAL);
        if !same(old_terminal.as_deref(), keys.clsid) {
            // 記住原本的（本來沒設就是空字串）
            let old_console = get(keys.startup, "", CONSOLE).unwrap_or_default();
            set(keys.backup, "", CONSOLE, &old_console).map_err(fail)?;
            set(keys.backup, "", TERMINAL, &old_terminal.unwrap_or_default()).map_err(fail)?;
        }
        set(keys.startup, "", CONSOLE, console).map_err(fail)?;
        set(keys.startup, "", TERMINAL, keys.clsid).map_err(fail)
    }

    fn unregister(keys: &Keys) -> Result<(), String> {
        let fail = |e: String| tf!("無法設定預設終端機：{}", e);
        // 使用者已經在系統設定改成別的：那是他選的，不動
        if same(get(keys.startup, "", TERMINAL).as_deref(), keys.clsid) {
            for name in [CONSOLE, TERMINAL] {
                match get(keys.backup, "", name).filter(|v| !v.is_empty()) {
                    Some(old) => set(keys.startup, "", name, &old),
                    None => delete_value(keys.startup, "", name), // 本來沒設：「讓 Windows 決定」
                }
                .map_err(fail)?;
            }
        }
        delete_tree(keys.backup, "").map_err(fail)?;
        delete_tree(CLASSES, &format!(r"CLSID\{}", keys.clsid)).map_err(fail)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const TEST: Keys = Keys {
            clsid: "{9B7C2F5E-1D0A-4C53-8E57-5D1E0F3A7C11}",
            startup: r"Software\FEditorDefaultTerminalTest\Startup",
            backup: r"Software\FEditorDefaultTerminalTest\Backup",
        };

        fn startup() -> (Option<String>, Option<String>) {
            (get(TEST.startup, "", CONSOLE), get(TEST.startup, "", TERMINAL))
        }

        /// 真的寫進登錄檔再還原（另一組位置，不影響真正的預設終端機）。
        #[test]
        fn turning_it_off_puts_back_whatever_was_there_before() {
            let exe = r"C:\Apps\FEditor\feditor.exe";
            let command = || {
                get(
                    CLASSES,
                    &format!(r"CLSID\{}\LocalServer32", TEST.clsid),
                    "",
                )
            };
            let mine = (Some(CONSOLES[0].to_owned()), Some(TEST.clsid.to_owned()));
            delete_tree(r"Software\FEditorDefaultTerminalTest", "").unwrap();

            // 本來沒設：取消後也要沒有
            register(&TEST, CONSOLES[0], exe).unwrap();
            assert_eq!(startup(), mine);
            assert_eq!(
                command().as_deref(),
                Some(r#""C:\Apps\FEditor\feditor.exe" --default-terminal-host"#)
            );
            unregister(&TEST).unwrap();
            assert_eq!(startup(), (None, None));
            assert_eq!(command(), None);

            // 本來是別的終端機：重複登記不會把備份蓋成自己，取消後還原
            let other = (Some("{A}".to_owned()), Some("{B}".to_owned()));
            set(TEST.startup, "", CONSOLE, "{A}").unwrap();
            set(TEST.startup, "", TERMINAL, "{B}").unwrap();
            register(&TEST, CONSOLES[0], exe).unwrap();
            register(&TEST, CONSOLES[0], exe).unwrap();
            assert_eq!(startup(), mine);
            unregister(&TEST).unwrap();
            assert_eq!(startup(), other);

            // 開著的時候使用者自己在系統設定換成別的：取消時不能動他選的
            register(&TEST, CONSOLES[0], exe).unwrap();
            set(TEST.startup, "", TERMINAL, "{C}").unwrap();
            unregister(&TEST).unwrap();
            assert_eq!(startup().1.as_deref(), Some("{C}"));

            delete_tree(r"Software\FEditorDefaultTerminalTest", "").unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use crate::file_assoc::imp::{BUNDLE_ID, handler_for, read_backup, set_handler_for, write_backup};
    use feditor_core::tf;

    /// `kLSRolesShell`：「執行這個檔案」的角色，和「編輯」「檢視」分開。
    const ROLE_SHELL: u32 = 8;
    /// Unix 執行檔，以及 Terminal.app 定義的 `.command`／`.tool`。
    const TYPES: [&str; 2] = ["public.unix-executable", "com.apple.terminal.shell-script"];
    /// 沒有備份可以還原時（例如備份檔被刪了）用系統的終端機。
    const TERMINAL_APP: &str = "com.apple.Terminal";

    fn is_mine(uti: &str) -> bool {
        handler_for(uti, ROLE_SHELL).is_some_and(|h| h.eq_ignore_ascii_case(BUNDLE_ID))
    }

    pub fn is_default() -> bool {
        TYPES.iter().any(|uti| is_mine(uti))
    }

    pub fn refresh() -> Result<(), String> {
        Ok(()) // 登記的是 App 的識別碼，不是路徑：搬了位置系統自己找得到
    }

    pub fn apply(on: bool) -> Result<(), String> {
        let file = crate::settings::Settings::default_path()
            .and_then(|p| p.parent().map(|d| d.join("default-terminal-backup.txt")))
            .ok_or_else(|| tf!("無法設定預設終端機：{}", "HOME"))?;
        let mut backup = read_backup(&file);
        for uti in TYPES {
            if on == is_mine(uti) {
                continue;
            }
            let target = if on {
                backup.insert(
                    uti.to_owned(),
                    handler_for(uti, ROLE_SHELL).unwrap_or_default(),
                );
                BUNDLE_ID.to_owned()
            } else {
                backup
                    .remove(uti)
                    .filter(|h| !h.is_empty())
                    .unwrap_or_else(|| TERMINAL_APP.to_owned())
            };
            set_handler_for(uti, ROLE_SHELL, &target).map_err(|code| {
                tf!("無法設定預設終端機：{}", format!("{uti} (OSStatus {code})"))
            })?;
        }
        write_backup(&file, &backup)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn is_default() -> bool {
        false
    }

    pub fn refresh() -> Result<(), String> {
        Ok(())
    }

    pub fn apply(_: bool) -> Result<(), String> {
        Err("unsupported".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_command_files_and_bare_executables_are_run_everything_else_is_edited() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, executable: bool| {
            let path = dir.path().join(name);
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if executable { 0o755 } else { 0o644 };
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            }
            let _ = executable;
            path
        };
        assert!(runs_in_terminal(&file("build.command", true)));
        assert!(runs_in_terminal(&file("Setup.TOOL", true)));
        assert_eq!(runs_in_terminal(&file("gradlew", true)), cfg!(unix));
        assert!(!runs_in_terminal(&file("Makefile", false)));
        assert!(!runs_in_terminal(&file("run.sh", true)), ".sh 雙按是編輯");
        assert!(!runs_in_terminal(&file("a.txt", true)));
        assert!(!runs_in_terminal(dir.path()), "資料夾不能執行");
        assert!(!runs_in_terminal(&dir.path().join("missing.command")));
    }
}
