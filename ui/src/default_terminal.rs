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
//!   與 Unix 執行檔的「Shell」角色設成 FEditor（iTerm2 的「Make iTerm2 Default Term」也是這樣做），
//!   `ssh://` 網址也一起接手（見 `ssh_url.rs`）。
//! - **Linux**：裝一個宣告自己是終端機的 `feditor-terminal.desktop`（執行 `feditor --open-terminal`），再把它排進
//!   `xdg-terminal-exec` 的 `xdg-terminals.list` 最前面；KDE 用自己的設定（`kdeglobals`），所以另外寫。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 這個系統支不支援。
pub fn supported() -> bool {
    cfg!(any(
        all(windows, target_arch = "x86_64"),
        target_os = "macos",
        target_os = "linux"
    ))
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

/// 從 macOS 送來「要開啟的檔案」裡挑出要在終端機執行的，其餘留在 `paths`。
/// 命令列的參數 macOS 會再送一次，那些是要編輯的：比對 `cli_paths` 認出來，認過的就拿掉，
/// 之後在 Finder 雙按同一個檔案才會照常處理。`enabled` 是 FEditor 是不是預設終端機；不是也要認命令列的參數。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn take_runnable(
    paths: &mut Vec<PathBuf>,
    cli_paths: &mut Vec<PathBuf>,
    enabled: bool,
) -> Vec<PathBuf> {
    let same = |a: &Path, b: &Path| {
        a == b
            || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
    };
    let mut runnable = Vec::new();
    paths.retain(|path| {
        // 命令列的 `檔案:行:欄` 在 `cli_paths` 裡已經拆開了
        let file = crate::cli::parse_target(path).path;
        if let Some(i) = cli_paths.iter().position(|c| same(c, &file)) {
            cli_paths.remove(i);
            return true;
        }
        let run = enabled && runs_in_terminal(path);
        if run {
            runnable.push(path.clone());
        }
        !run
    });
    runnable
}

/// 把每個類型的處理程式換成 `mine`（`on`），或換回 `backup` 記的（沒有記就用 `fallback`）。
/// 中途失敗就把已經換掉的換回去，不留下「換了一半」的狀態；`backup` 只在全部成功時更新。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn switch_handlers(
    on: bool,
    types: &[&str],
    mine: &str,
    fallback: &str,
    backup: &mut BTreeMap<String, String>,
    get: impl Fn(&str) -> Option<String>,
    mut set: impl FnMut(&str, &str) -> Result<(), String>,
) -> Result<(), String> {
    let mut updated = backup.clone();
    let mut changed: Vec<(&str, String)> = Vec::new();
    for &uti in types {
        let current = get(uti).filter(|h| !h.is_empty());
        let is_mine = current
            .as_deref()
            .is_some_and(|h| h.eq_ignore_ascii_case(mine));
        // 取消時就算已經不是我們（使用者自己換掉了，不動它），備份也用不到了
        let saved = if on { None } else { updated.remove(uti) };
        if on == is_mine {
            continue;
        }
        let previous = current.unwrap_or_else(|| fallback.to_owned());
        let target = if on {
            updated.insert(uti.to_owned(), previous.clone());
            mine.to_owned()
        } else {
            saved
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| fallback.to_owned())
        };
        if let Err(e) = set(uti, &target) {
            for (uti, previous) in changed {
                let _ = set(uti, &previous);
            }
            return Err(e);
        }
        changed.push((uti, previous));
    }
    *backup = updated;
    Ok(())
}

/// 已經是預設終端機、但當初設定的版本還沒有接手 `kind`（備份裡沒有它）：補上，只做一次。
/// 原本交給系統的終端機（或沒有指定）才換成我們的；使用者自己選了別的程式就不動，只記下來。
/// 回傳備份有沒有更新。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn adopt_new_type(
    kind: &str,
    mine: &str,
    system: &str,
    backup: &mut BTreeMap<String, String>,
    get: impl Fn(&str) -> Option<String>,
    mut set: impl FnMut(&str, &str) -> Result<(), String>,
) -> Result<bool, String> {
    if backup.contains_key(kind) {
        return Ok(false);
    }
    let current = get(kind)
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| system.to_owned());
    if current.eq_ignore_ascii_case(system) {
        set(kind, mine)?;
    }
    // 沒有備份卻已經是我們：不知道原本是誰，取消時還原成系統的終端機
    let previous = if current.eq_ignore_ascii_case(mine) {
        system.to_owned()
    } else {
        current
    };
    backup.insert(kind.to_owned(), previous);
    Ok(true)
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
        let result = write_registration(keys, console, exe);
        if result.is_err() {
            let _ = unregister(keys); // 不要留下寫了一半的登記
        }
        result
    }

    fn write_registration(keys: &Keys, console: &str, exe: &str) -> Result<(), String> {
        let fail = |e: String| tf!("無法設定預設終端機：{}", e);
        register_class(keys, exe)?;
        let old_terminal = get(keys.startup, "", TERMINAL);
        if !same(old_terminal.as_deref(), keys.clsid) {
            // 記住原本的（本來沒設就是空字串）
            let old_console = get(keys.startup, "", CONSOLE).unwrap_or_default();
            set(keys.backup, "", CONSOLE, &old_console).map_err(fail)?;
            set(keys.backup, "", TERMINAL, &old_terminal.unwrap_or_default()).map_err(fail)?;
        }
        // 先寫 `TERMINAL`：`unregister` 看它是不是我們的來決定要不要還原，後面失敗時才還原得了
        set(keys.startup, "", TERMINAL, keys.clsid).map_err(fail)?;
        set(keys.startup, "", CONSOLE, console).map_err(fail)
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

        /// 寫到最後一步才失敗：前面寫的都要還原，不能留下一個接不了手的預設終端機。
        #[test]
        fn a_registration_that_fails_halfway_leaves_nothing_behind() {
            const HALF: Keys = Keys {
                clsid: "{9B7C2F5E-1D0A-4C53-8E57-5D1E0F3A7C12}",
                startup: r"Software\FEditorDefaultTerminalHalf\Startup",
                backup: r"Software\FEditorDefaultTerminalHalf\Backup",
            };
            delete_tree(r"Software\FEditorDefaultTerminalHalf", "").unwrap();
            set(HALF.startup, "", CONSOLE, "{A}").unwrap();
            set(HALF.startup, "", TERMINAL, "{B}").unwrap();
            // 登錄檔的值沒辦法只讓最後一個寫失敗，所以重現那個當下：`TERMINAL` 已經換成我們的，`CONSOLE` 還沒
            register_class(&HALF, "feditor.exe").unwrap();
            set(HALF.backup, "", CONSOLE, "{A}").unwrap();
            set(HALF.backup, "", TERMINAL, "{B}").unwrap();
            set(HALF.startup, "", TERMINAL, HALF.clsid).unwrap();
            unregister(&HALF).unwrap();
            assert_eq!(get(HALF.startup, "", CONSOLE).as_deref(), Some("{A}"));
            assert_eq!(get(HALF.startup, "", TERMINAL).as_deref(), Some("{B}"));
            assert_eq!(get(CLASSES, &format!(r"CLSID\{}", HALF.clsid), ""), None);
            delete_tree(r"Software\FEditorDefaultTerminalHalf", "").unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use crate::file_assoc::imp::{
        BUNDLE_ID, handler_for, read_backup, set_handler_for, set_url_handler, url_handler,
        write_backup,
    };
    use feditor_core::tf;
    use std::path::PathBuf;

    /// `kLSRolesShell`：「執行這個檔案」的角色，和「編輯」「檢視」分開。
    const ROLE_SHELL: u32 = 8;
    /// Unix 執行檔，以及 Terminal.app 定義的 `.command`／`.tool`。
    const FILES: [&str; 2] = ["public.unix-executable", "com.apple.terminal.shell-script"];
    /// `ssh://` 網址；結尾的冒號用來和上面的檔案類型區分（也這樣記在備份檔）。
    const SSH: &str = "ssh:";
    const ALL: [&str; 3] = [FILES[0], FILES[1], SSH];
    /// 沒有備份可以還原時（例如備份檔被刪了）用系統的終端機。
    const TERMINAL_APP: &str = "com.apple.Terminal";

    fn get(kind: &str) -> Option<String> {
        match kind.strip_suffix(':') {
            Some(scheme) => url_handler(scheme),
            None => handler_for(kind, ROLE_SHELL),
        }
    }

    fn set(kind: &str, target: &str) -> Result<(), String> {
        match kind.strip_suffix(':') {
            Some(scheme) => set_url_handler(scheme, target),
            None => set_handler_for(kind, ROLE_SHELL, target),
        }
        .map_err(|code| tf!("無法設定預設終端機：{}", format!("{kind} (OSStatus {code})")))
    }

    fn backup_file() -> Result<PathBuf, String> {
        crate::settings::Settings::default_path()
            .and_then(|p| p.parent().map(|d| d.join("default-terminal-backup.txt")))
            .ok_or_else(|| tf!("無法設定預設終端機：{}", "HOME"))
    }

    /// 只看檔案類型：`ssh://` 可以單獨指定給別的程式，不影響這個開關。
    pub fn is_default() -> bool {
        FILES
            .iter()
            .any(|uti| get(uti).is_some_and(|h| h.eq_ignore_ascii_case(BUNDLE_ID)))
    }

    /// 登記的是 App 的識別碼，不是路徑，搬了位置系統自己找得到；只需要補上舊版沒有接手的 `ssh://`。
    pub fn refresh() -> Result<(), String> {
        if !is_default() {
            return Ok(());
        }
        let file = backup_file()?;
        let mut backup = read_backup(&file);
        if super::adopt_new_type(SSH, BUNDLE_ID, TERMINAL_APP, &mut backup, get, set)? {
            write_backup(&file, &backup)?;
        }
        Ok(())
    }

    pub fn apply(on: bool) -> Result<(), String> {
        let file = backup_file()?;
        let mut backup = read_backup(&file);
        super::switch_handlers(on, &ALL, BUNDLE_ID, TERMINAL_APP, &mut backup, get, set)?;
        write_backup(&file, &backup)
    }
}

#[cfg(target_os = "linux")]
#[path = "default_terminal_linux.rs"]
mod imp;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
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

    #[test]
    fn files_named_on_the_command_line_are_edited_once_and_finder_ones_are_run() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "echo hi\n").unwrap();
            path
        };
        let (a, b, text) = (file("a.command"), file("b.command"), file("n.txt"));
        let missing = |name: &str| dir.path().join(name);

        // 命令列的 `feditor a.command:3 新檔案` 會再送一次：都是編輯，只有 Finder 雙按的 b 要執行
        let mut cli = vec![missing("new1"), a.clone()];
        let with_line = PathBuf::from(format!("{}:3", a.display()));
        let mut paths = vec![missing("new2"), with_line.clone(), b.clone(), text.clone()];
        assert_eq!(take_runnable(&mut paths, &mut cli, true), [b.clone()]);
        assert_eq!(paths, [missing("new2"), with_line, text]);
        assert_eq!(cli, [missing("new1")], "兩個都不存在的檔案不能當成同一個");

        // 命令列的只算一次：之後在 Finder 雙按同一個檔案就是執行
        let mut paths = vec![a.clone()];
        assert_eq!(take_runnable(&mut paths, &mut cli, true), [a.clone()]);
        assert!(paths.is_empty());

        // 不是預設終端機：全部是編輯，但命令列的照樣要認掉，免得之後開啟設定時弄錯
        let mut cli = vec![a.clone()];
        let mut paths = vec![a.clone(), b.clone()];
        assert!(take_runnable(&mut paths, &mut cli, false).is_empty());
        assert_eq!(paths, [a, b]);
        assert!(cli.is_empty());
    }

    /// 假的 Launch Services：`refuse` 這個類型一律拒絕。
    fn switch(
        on: bool,
        system: &std::cell::RefCell<BTreeMap<String, String>>,
        backup: &mut BTreeMap<String, String>,
        refuse: &str,
    ) -> Result<(), String> {
        switch_handlers(
            on,
            &["exe", "script"],
            "me",
            "terminal",
            backup,
            |uti| system.borrow().get(uti).cloned(),
            |uti, target| {
                if uti == refuse {
                    return Err("refused".to_owned());
                }
                system.borrow_mut().insert(uti.to_owned(), target.to_owned());
                Ok(())
            },
        )
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn handlers_are_switched_together_and_put_back_when_one_is_refused() {
        let before = map(&[("exe", "iterm"), ("script", "other")]);
        let system = std::cell::RefCell::new(before.clone());
        let mut backup = BTreeMap::new();

        // 第二個被拒絕：第一個要換回來，也不留備份
        assert!(switch(true, &system, &mut backup, "script").is_err());
        assert_eq!(*system.borrow(), before);
        assert!(backup.is_empty());

        switch(true, &system, &mut backup, "").unwrap();
        assert_eq!(*system.borrow(), map(&[("exe", "me"), ("script", "me")]));
        assert_eq!(backup, before);

        // 取消到一半被拒絕：維持開著，備份還在，可以再試
        assert!(switch(false, &system, &mut backup, "script").is_err());
        assert_eq!(*system.borrow(), map(&[("exe", "me"), ("script", "me")]));
        assert_eq!(backup, before);

        switch(false, &system, &mut backup, "").unwrap();
        assert_eq!(*system.borrow(), before);
        assert!(backup.is_empty());
    }

    #[test]
    fn a_handler_the_user_picked_later_is_kept_and_a_missing_backup_means_the_system_terminal() {
        let system = std::cell::RefCell::new(map(&[("exe", "picked"), ("script", "ME")]));
        let mut backup = map(&[("exe", "old")]);
        switch(false, &system, &mut backup, "").unwrap();
        assert_eq!(*system.borrow(), map(&[("exe", "picked"), ("script", "terminal")]));
        assert!(backup.is_empty(), "用不到的備份不留著");
    }

    #[test]
    fn a_type_added_in_a_later_version_is_taken_over_once_unless_the_user_chose_another_app() {
        let adopt = |system: &std::cell::RefCell<BTreeMap<String, String>>,
                     backup: &mut BTreeMap<String, String>| {
            adopt_new_type(
                "ssh:",
                "me",
                "terminal",
                backup,
                |kind| system.borrow().get(kind).cloned(),
                |kind, target| {
                    system.borrow_mut().insert(kind.to_owned(), target.to_owned());
                    Ok(())
                },
            )
            .unwrap()
        };
        let ssh = |system: &std::cell::RefCell<BTreeMap<String, String>>| {
            system.borrow().get("ssh:").cloned()
        };

        // 系統的終端機，或根本沒有指定：接手
        for before in [map(&[("ssh:", "Terminal")]), map(&[])] {
            let system = std::cell::RefCell::new(before);
            let mut backup = map(&[("exe", "old")]);
            assert!(adopt(&system, &mut backup));
            assert_eq!(ssh(&system).as_deref(), Some("me"));
            assert!(backup.contains_key("exe") && backup.contains_key("ssh:"));
            // 使用者之後改回系統的終端機：下次啟動不能再搶
            system.borrow_mut().insert("ssh:".to_owned(), "terminal".to_owned());
            assert!(!adopt(&system, &mut backup));
            assert_eq!(ssh(&system).as_deref(), Some("terminal"));
        }

        // 使用者選了別的程式：不動
        let system = std::cell::RefCell::new(map(&[("ssh:", "iterm")]));
        let mut backup = BTreeMap::new();
        assert!(adopt(&system, &mut backup));
        assert_eq!(ssh(&system).as_deref(), Some("iterm"));
        assert_eq!(backup, map(&[("ssh:", "iterm")]));

        // 已經是我們、又沒有備份：取消時要有得還原，不能還原成自己
        let system = std::cell::RefCell::new(map(&[("ssh:", "ME")]));
        let mut backup = BTreeMap::new();
        assert!(adopt(&system, &mut backup));
        assert_eq!(backup, map(&[("ssh:", "terminal")]));
    }

    /// 只有打開開關才能接手 `ssh://`：排名不是 `None` 的話，macOS 會在 FEditor 啟動過之後自己把它換過來。
    #[test]
    fn the_app_bundle_does_not_volunteer_for_ssh_links() {
        let plist = include_str!("../../packaging/macos/Info.plist");
        let urls = plist.split("<key>CFBundleURLTypes</key>").nth(1).unwrap();
        let urls = urls.split("<key>CFBundleDocumentTypes</key>").next().unwrap();
        let rank = urls.split("<key>LSHandlerRank</key>").nth(1).unwrap();
        assert!(rank.trim_start().starts_with("<string>None</string>"));
        assert!(urls.contains("<string>ssh</string>"));
    }
}
