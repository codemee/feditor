//! Linux 桌面整合：在應用程式選單加入 FEditor（`.desktop` 項目與圖示），並替執行檔設定檔案管理員裡的圖示。
//!
//! 執行檔（ELF）不能內嵌圖示，所以 Linux 上的圖示要靠 `.desktop` 與 `hicolor` 圖示目錄提供。
//! 這個 `.desktop` 與「預設開啟」（`file_assoc`）共用同一個檔案：兩邊的內容相同（能開所有類別的 MIME 類型），
//! 但只有兩邊都不需要了才會刪除（見 `want_desktop`／`want_assoc`）。
//! `.desktop` 的 `Exec` 寫的是**目前執行檔的位置**，程式搬了位置，下次啟動會自動更新（見 `App::sync_desktop_entry`），
//! 所以使用者可以把 FEditor 放在任何地方。
//! `.desktop` 裡有固定的標記，更新或移除時只動帶標記的檔案，不會碰到使用者自己的同名檔案。

use feditor_core::i18n::t;
use feditor_core::tf;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::process::{Command, Stdio};

/// `.desktop` 檔名與圖示名稱（不含副檔名）。
const NAME: &str = "feditor";

/// 放在 `.desktop` 裡的標記：靠它認出這個檔案是 FEditor 建立的。
const MARKER: &str = "X-FEditor-Managed=true";

/// 「加入應用程式選單」目前是不是開著。
static DESKTOP_WANTED: AtomicBool = AtomicBool::new(false);
/// 「預設開啟」目前是不是有選任何類別。
static ASSOC_WANTED: AtomicBool = AtomicBool::new(false);

/// 「預設開啟」告訴這個模組它還要不要用 `.desktop`。
pub fn want_assoc(on: bool) {
    ASSOC_WANTED.store(on, Ordering::SeqCst);
}

/// 內建的圖示（256 像素，所以放在 `256x256` 圖示目錄；放錯尺寸的目錄，桌面會照目錄的尺寸縮放而變糊）。
const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// 這個系統支援嗎：只有 Linux。
pub fn supported() -> bool {
    cfg!(target_os = "linux")
}

/// `$XDG_DATA_HOME`，沒設定就是 `~/.local/share`。
pub fn data_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join(".local").join("share"))
}

fn desktop_path(data: &Path) -> PathBuf {
    data.join("applications").join(format!("{NAME}.desktop"))
}

fn icon_path(data: &Path) -> PathBuf {
    data.join("icons/hicolor/256x256/apps")
        .join(format!("{NAME}.png"))
}

/// 0.27.0 以前把 256 像素的圖示放在 `512x512`，選單裡的圖示因此只讀進一半大小而變糊；安裝與移除時都清掉它。
fn legacy_icon_path(data: &Path) -> PathBuf {
    data.join("icons/hicolor/512x512/apps")
        .join(format!("{NAME}.png"))
}

/// 刪掉檔案，本來就沒有也算成功。
fn remove_if_exists(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}：{e}", path.display())),
    }
}

/// 把路徑寫成 `.desktop` 的 `Exec` 參數：用雙引號包起來，`"` `` ` `` `$` `\` 依規格跳脫（含 key-value 那一層的反斜線加倍），`%` 寫成 `%%`。
pub(crate) fn exec_quote(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `.desktop` 的內容。`exe` 是目前執行檔的位置。
pub fn desktop_text(exe: &Path) -> Result<String, String> {
    let exe = exe.to_string_lossy();
    if exe.contains(['\n', '\r']) {
        return Err(tf!("執行檔路徑含有換行，無法寫進 .desktop：{}", exe));
    }
    let mimes: String = crate::file_assoc::all_mime_types()
        .iter()
        .map(|m| format!("{m};"))
        .collect();
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=FEditor\n\
         GenericName=Text Editor\n\
         Comment=Fast text editor\n\
         Exec={exec} %F\n\
         Icon={NAME}\n\
         Terminal=false\n\
         Categories=Utility;TextEditor;Development;\n\
         MimeType={mimes}\n\
         StartupWMClass={NAME}\n\
         {MARKER}\n",
        exec = exec_quote(&exe)
    ))
}

/// 這個檔案是不是 FEditor 建立的 `.desktop`（舊版「預設開啟」寫的沒有標記，但有 `Name=FEditor`，也算）。
fn is_ours(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .is_ok_and(|text| text.lines().any(|l| l == MARKER || l == "Name=FEditor"))
}

/// 呼叫 `gio set`／`gio set -t unset` 設定或清掉執行檔的自訂圖示；沒有 `gio` 或失敗就算了（只影響檔案管理員裡的圖示）。
fn set_file_icon(exe: &Path, icon: Option<&Path>) {
    let mut cmd = Command::new("gio");
    cmd.arg("set");
    match icon {
        Some(icon) => {
            cmd.arg(exe)
                .arg("metadata::custom-icon")
                .arg(format!("file://{}", icon.display()));
        }
        None => {
            cmd.args(["-t", "unset"])
                .arg(exe)
                .arg("metadata::custom-icon");
        }
    }
    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// 在 `data` 裡建立（或更新）`.desktop` 與圖示。已經有同名的、不是 FEditor 建立的 `.desktop` 就不動它，回傳錯誤。
pub fn install(data: &Path, exe: &Path) -> Result<(), String> {
    let desktop = desktop_path(data);
    if desktop.symlink_metadata().is_ok() && !is_ours(&desktop) {
        return Err(tf!(
            "{} 已經存在，而且不是 FEditor 建立的，所以沒有動它",
            desktop.display()
        ));
    }
    let text = desktop_text(exe)?;
    let icon = icon_path(data);
    for (path, bytes) in [(&icon, ICON_PNG), (&desktop, text.as_bytes())] {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}：{e}", dir.display()))?;
        }
        std::fs::write(path, bytes).map_err(|e| format!("{}：{e}", path.display()))?;
    }
    remove_if_exists(&legacy_icon_path(data))
}

/// 移除 `data` 裡 FEditor 建立的 `.desktop` 與圖示。不是 FEditor 建立的 `.desktop` 不動（回傳 `false`）。
pub fn remove(data: &Path) -> Result<bool, String> {
    let desktop = desktop_path(data);
    if !is_ours(&desktop) {
        return Ok(false);
    }
    for path in [desktop, icon_path(data), legacy_icon_path(data)] {
        remove_if_exists(&path)?;
    }
    Ok(true)
}

/// 「預設開啟」不需要 `.desktop` 了：「加入應用程式選單」還開著就留著，否則移除。
pub fn release(data: &Path) -> Result<(), String> {
    if !DESKTOP_WANTED.load(Ordering::SeqCst) {
        remove(data)?;
    }
    Ok(())
}

/// 真正去加入（`on`）或移除桌面整合。
pub fn apply(on: bool) -> Result<(), String> {
    let data = data_home().ok_or_else(|| t("找不到使用者的家目錄").to_owned())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    DESKTOP_WANTED.store(on, Ordering::SeqCst);
    if on {
        install(&data, &exe)?;
        set_file_icon(&exe, Some(&icon_path(&data)));
    } else {
        // 「預設開啟」還在用的話，檔案與圖示留著
        if !ASSOC_WANTED.load(Ordering::SeqCst) {
            remove(&data)?;
        }
        set_file_icon(&exe, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_follows_the_exe_and_quotes_odd_characters() {
        let text = desktop_text(Path::new("/opt/my tools/feditor")).unwrap();
        assert!(text.contains("Exec=\"/opt/my tools/feditor\" %F\n"), "{text}");
        assert!(text.contains("MimeType=text/x-python;") && text.contains("text/plain;"));
        assert!(text.contains("Icon=feditor\n") && text.contains("StartupWMClass=feditor\n"));
        assert!(text.lines().any(|l| l == MARKER));
        assert_eq!(exec_quote("/a$b`c\"d"), "\"/a\\\\$b\\\\`c\\\\\"d\"");
        assert_eq!(exec_quote("/a\\b"), "\"/a\\\\\\\\b\"");
        assert_eq!(exec_quote("/100%/feditor"), "\"/100%%/feditor\"");
        assert!(desktop_text(Path::new("/a\nb")).is_err());
    }

    #[test]
    fn a_legacy_file_from_file_assoc_counts_as_ours_and_release_waits_for_both_users() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = desktop_path(dir.path());
        std::fs::create_dir_all(desktop.parent().unwrap()).unwrap();
        std::fs::write(&desktop, "[Desktop Entry]\nType=Application\nName=FEditor\nExec=/old %F\n").unwrap();
        install(dir.path(), Path::new("/new/feditor")).unwrap();
        assert!(std::fs::read_to_string(&desktop).unwrap().contains("/new/feditor"));
        DESKTOP_WANTED.store(true, Ordering::SeqCst);
        release(dir.path()).unwrap();
        assert!(desktop.exists(), "選單整合還開著：預設開啟不再需要時也要留著");
        DESKTOP_WANTED.store(false, Ordering::SeqCst);
        release(dir.path()).unwrap();
        assert!(!desktop.exists());
    }

    #[test]
    fn install_writes_desktop_and_icon_updates_the_path_and_remove_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path(), Path::new("/old/feditor")).unwrap();
        let desktop = desktop_path(dir.path());
        assert!(std::fs::read_to_string(&desktop).unwrap().contains("/old/feditor"));
        assert_eq!(std::fs::read(icon_path(dir.path())).unwrap(), ICON_PNG);
        // 程式搬了位置：再裝一次就更新成新路徑
        install(dir.path(), Path::new("/new/feditor")).unwrap();
        let text = std::fs::read_to_string(&desktop).unwrap();
        assert!(text.contains("/new/feditor") && !text.contains("/old/feditor"));
        assert_eq!(remove(dir.path()), Ok(true));
        assert!(!desktop.exists() && !icon_path(dir.path()).exists());
        assert_eq!(remove(dir.path()), Ok(false), "已經沒有了");
    }

    #[test]
    fn the_icon_goes_in_the_directory_of_its_real_size_and_the_old_512_copy_is_cleaned_up() {
        // 圖示放在哪個尺寸的目錄，就要真的是那個尺寸，否則桌面會縮放成模糊的圖示
        let (w, h) = (
            u32::from_be_bytes(ICON_PNG[16..20].try_into().unwrap()),
            u32::from_be_bytes(ICON_PNG[20..24].try_into().unwrap()),
        );
        let dir = tempfile::tempdir().unwrap();
        let icon = icon_path(dir.path());
        // 逐段比對路徑（Windows 的分隔符號是 `\`，不能比對字串）
        let size_dir = icon.parent().and_then(Path::parent).and_then(Path::file_name);
        assert_eq!(size_dir, Some(std::ffi::OsStr::new(&format!("{w}x{h}"))), "{}", icon.display());
        // 舊版留下的 512x512 圖示：安裝時清掉
        let legacy = legacy_icon_path(dir.path());
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, ICON_PNG).unwrap();
        install(dir.path(), Path::new("/x/feditor")).unwrap();
        assert!(icon.exists() && !legacy.exists());
        // 移除時也清掉
        std::fs::write(&legacy, ICON_PNG).unwrap();
        assert_eq!(remove(dir.path()), Ok(true));
        assert!(!icon.exists() && !legacy.exists());
    }

    #[test]
    fn a_desktop_file_that_is_not_ours_is_never_overwritten_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = desktop_path(dir.path());
        std::fs::create_dir_all(desktop.parent().unwrap()).unwrap();
        std::fs::write(&desktop, "[Desktop Entry]\nName=使用者自己的\n").unwrap();
        let err = install(dir.path(), Path::new("/x/feditor")).unwrap_err();
        assert!(err.contains("不是 FEditor 建立的"), "{err}");
        assert_eq!(remove(dir.path()), Ok(false));
        assert!(std::fs::read_to_string(&desktop).unwrap().contains("使用者自己的"));
    }
}
