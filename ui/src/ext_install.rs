//! `feditor install 種類 檔案`：把巨集、預覽外掛、語法檔、配色檔、專案命令規則放進設定資料夾裡固定的那個子資料夾。
//!
//! 語法檔裝好之後由呼叫端立刻重新載入自訂語言（`syntax::load_user_languages`），不用重開程式。
//!
//! 這個模組只負責「檢查」和「寫檔」，不碰畫面、也不問使用者；問的是呼叫端（主程式彈確認對話框）。
//!
//! 安全：
//! - 檔名只用一段單純的名稱（英數、中日韓文字、空白、`-`、`_`、`.`），副檔名由種類決定；
//!   路徑分隔、`..`、磁碟機代號、Windows 保留名稱（`CON`、`NUL`…）、太長的名稱都拒絕，最後再比對一次解析出來的位置真的在目標資料夾裡。
//! - 內容用 FEditor 自己的解析器先檢查過（語法檔、配色檔、專案命令規則、預覽外掛的檔頭、巨集的 `@shortcut`），壞掉的不安裝；大小有上限。
//! - 目標已經是資料夾或連結（symlink）就不寫；寫的時候先寫暫存檔再改名，不會留下寫到一半的檔案。
//! - 只會動 `種類對應的資料夾/名稱.副檔名` 這一個檔案，不會動別的。

use feditor_core::i18n::t;
use feditor_core::tf;
use std::path::{Path, PathBuf};

/// 單一檔案內容的大小上限（位元組）。巨集與外掛都是小程式，語法檔與配色檔更小。
pub const MAX_BYTES: usize = 256 * 1024;

/// 名稱的長度上限（字元）。
const MAX_NAME_CHARS: usize = 64;

/// 可以安裝的東西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Macro,
    Preview,
    Syntax,
    Theme,
    /// 專案命令的規則檔。
    Project,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Macro,
        Kind::Preview,
        Kind::Syntax,
        Kind::Theme,
        Kind::Project,
    ];

    /// 在 [`Kind::ALL`] 裡的位置。
    pub fn index(self) -> usize {
        Kind::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }

    /// 命令列上的寫法。
    pub fn word(self) -> &'static str {
        match self {
            Kind::Macro => "macro",
            Kind::Preview => "preview",
            Kind::Syntax => "syntax",
            Kind::Theme => "theme",
            Kind::Project => "project",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL
            .into_iter()
            .find(|k| k.word().eq_ignore_ascii_case(text.trim()))
    }

    /// 檔案的副檔名。
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Macro | Kind::Preview => "js",
            Kind::Syntax | Kind::Theme => "conf",
            Kind::Project => "toml",
        }
    }

    /// 給使用者看的名稱。
    pub fn label(self) -> &'static str {
        match self {
            Kind::Macro => t("巨集"),
            Kind::Preview => t("預覽外掛"),
            Kind::Syntax => t("語法檔"),
            Kind::Theme => t("配色檔"),
            Kind::Project => t("專案命令規則"),
        }
    }

    /// 安裝到哪個資料夾（設定資料夾底下）；找不到設定資料夾時是 `None`。
    pub fn dir(self) -> Option<PathBuf> {
        match self {
            Kind::Macro => crate::macro_lib::macros_dir(),
            Kind::Preview => crate::preview::previews_dir(),
            Kind::Syntax => crate::syntax::syntax_dir(),
            Kind::Theme => crate::scheme::themes_dir(),
            Kind::Project => crate::project_rules::rules_dir(),
        }
    }

    /// 裝好之後使用者要做什麼才會生效（都不用重開 FEditor）。
    pub fn after_install(self) -> &'static str {
        match self {
            Kind::Macro => t("巨集已經出現在巨集面板"),
            Kind::Preview => t("外掛已經載入，不用重開 FEditor"),
            Kind::Syntax => t("已經重新載入，開著的檔案也會套用，不用重開 FEditor"),
            Kind::Theme => t("到設定面板的配色清單裡選它，不用重開 FEditor"),
            Kind::Project => t("規則已經載入，不用重開 FEditor"),
        }
    }

    /// 移除之後的狀況（都不用重開 FEditor）。
    pub fn after_remove(self) -> &'static str {
        match self {
            Kind::Macro => t("巨集已經從巨集面板消失"),
            Kind::Preview => t("外掛已經卸載，不用重開 FEditor"),
            Kind::Syntax => t("已經重新載入，開著的檔案會改回原本的上色，不用重開 FEditor"),
            Kind::Theme => t("配色已經從清單消失，正在用它的主題會退回預設配色，不用重開 FEditor"),
            Kind::Project => t("規則已經停用，不用重開 FEditor"),
        }
    }
}

/// 目標位置原本的狀況。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    /// 沒有這個檔案。
    None,
    /// 已經有，而且內容一樣。
    Same,
    /// 已經有，內容不同：安裝會覆蓋它。
    Different,
}

/// 檢查通過、可以安裝的一個檔案。
#[derive(Clone, Debug)]
pub struct Plan {
    pub kind: Kind,
    /// 要寫入的完整路徑。
    pub path: PathBuf,
    pub content: String,
    pub existing: Existing,
}

/// 把使用者給的名稱變成檔名的主檔名（不含副檔名）。結尾剛好是這個種類的副檔名就先去掉。
pub fn safe_stem(name: &str, kind: Kind) -> Result<String, String> {
    let mut stem = name.trim();
    let suffix = format!(".{}", kind.ext());
    if stem.len() > suffix.len() && stem.to_ascii_lowercase().ends_with(&suffix) {
        stem = stem[..stem.len() - suffix.len()].trim_end();
    }
    let bad = |why: &str| Err(tf!("名稱「{name}」不能用來當檔名：{why}", name = name, why = why));
    if stem.is_empty() {
        return bad(t("是空的"));
    }
    if stem.chars().count() > MAX_NAME_CHARS {
        return bad(&tf!("超過 {n} 個字元", n = MAX_NAME_CHARS));
    }
    if let Some(c) = stem
        .chars()
        .find(|c| !(c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')))
    {
        return bad(&tf!("不能有「{c}」（只能用文字、數字、空白、-、_、.）", c = c));
    }
    if stem.starts_with(['.', ' ']) || stem.ends_with(['.', ' ']) || stem.contains("..") {
        return bad(t("不能以點或空白開頭或結尾，也不能有連續的點"));
    }
    // Windows 的保留名稱（連同副檔名也一樣，例如 con.js）
    let first = stem.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((first.starts_with("COM") || first.starts_with("LPT"))
            && first.len() == 4
            && first.as_bytes()[3].is_ascii_digit());
    if reserved {
        return bad(t("是系統保留的名稱"));
    }
    Ok(stem.to_owned())
}

/// 檢查要安裝的內容，並決定寫到哪裡。`dir` 是目標資料夾（呼叫端用 [`Kind::dir`]，測試可以給暫存資料夾）。
pub fn plan(kind: Kind, name: &str, content: &str, dir: &Path) -> Result<Plan, String> {
    if content.len() > MAX_BYTES {
        return Err(tf!(
            "檔案太大（{} KB，上限 {} KB）",
            content.len().div_ceil(1024),
            MAX_BYTES / 1024
        ));
    }
    if content.trim().is_empty() {
        return Err(t("檔案是空的").to_owned());
    }
    if content.contains('\0') {
        return Err(t("檔案不是文字檔").to_owned());
    }
    let stem = safe_stem(name, kind)?;
    let file_name = format!("{stem}.{}", kind.ext());
    let path = dir.join(&file_name);
    // 多一道保險：解析出來的位置一定要直接在目標資料夾底下
    if path.parent() != Some(dir) || path.file_name().and_then(|n| n.to_str()) != Some(&file_name) {
        return Err(tf!("名稱「{name}」不能用來當檔名", name = name));
    }
    validate(kind, &file_name, content)?;
    let existing = match std::fs::symlink_metadata(&path) {
        Err(_) => Existing::None,
        Ok(meta) if meta.is_file() => match std::fs::read_to_string(&path) {
            Ok(old) if normalize(&old) == normalize(content) => Existing::Same,
            _ => Existing::Different,
        },
        Ok(_) => {
            return Err(tf!(
                "{} 已經存在，而且不是一般的檔案，沒有安裝",
                path.display()
            ));
        }
    };
    Ok(Plan {
        kind,
        path,
        content: content.to_owned(),
        existing,
    })
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// 用 FEditor 自己的解析器檢查內容。
fn validate(kind: Kind, file_name: &str, content: &str) -> Result<(), String> {
    match kind {
        Kind::Macro => {
            let (_, shortcut) = crate::macro_lib::parse_header(content);
            if let Some(s) = shortcut
                && crate::macro_lib::parse_shortcut(&s).is_none()
            {
                return Err(tf!(
                    "@shortcut 看不懂：「{s}」（要寫成 Ctrl+Alt+U 這種，至少一個 Ctrl 或 Alt，F1–F12 除外）",
                    s = s
                ));
            }
            Ok(())
        }
        Kind::Preview => crate::preview::parse_plugin(file_name, content).map(|_| ()),
        Kind::Syntax => crate::syntax::parse_language(content).map(|_| ()),
        Kind::Theme => {
            let custom = crate::scheme::themes_dir()
                .map(|d| crate::scheme::load_custom(&d).0)
                .unwrap_or_default();
            let find = |name: &str| {
                crate::scheme::builtins()
                    .into_iter()
                    .chain(custom.clone())
                    .find(|s| s.name == name)
            };
            crate::scheme::parse_scheme(content, find).map(|_| ())
        }
        Kind::Project => crate::project_rules::check(content),
    }
}

/// 對話框裡摘要用的幾行：巨集與外掛是檔頭的 `// @標記`，語法檔與配色檔是 `name`、`extensions`、`mode`、`base`，
/// 專案命令規則是它會執行的命令。
pub fn summary_lines(kind: Kind, content: &str) -> Vec<String> {
    if kind == Kind::Project {
        return crate::project_rules::summary(content);
    }
    let mut out = Vec::new();
    for raw in content.lines() {
        let line = raw.trim();
        match kind {
            Kind::Macro | Kind::Preview => {
                if line.is_empty() {
                    continue;
                }
                let Some(comment) = line.strip_prefix("//") else {
                    break;
                };
                if comment.trim_start().starts_with('@') {
                    out.push(comment.trim().to_owned());
                }
            }
            Kind::Syntax | Kind::Theme => {
                if let Some((key, _)) = line.split_once('=')
                    && matches!(key.trim(), "name" | "extensions" | "mode" | "base")
                {
                    out.push(line.to_owned());
                }
            }
            Kind::Project => {}
        }
    }
    out
}

/// 內容的前幾行（太長的行截短），給使用者在對話框裡看一眼。
pub fn preview_text(content: &str, max_lines: usize, max_cols: usize) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut out: Vec<String> = lines
        .iter()
        .take(max_lines)
        .map(|l| {
            if l.chars().count() > max_cols {
                format!("{}…", l.chars().take(max_cols).collect::<String>())
            } else {
                (*l).to_owned()
            }
        })
        .collect();
    if lines.len() > max_lines {
        out.push(tf!("…（還有 {n} 行）", n = lines.len() - max_lines));
    }
    out.join("\n")
}

/// 目標資料夾裡已安裝的檔案（主檔名，排序）。只算一般的檔案，副檔名要對。
pub fn list(kind: Kind, dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let path = e.path();
            let ext_ok = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case(kind.ext()));
            let stem = path.file_stem()?.to_str()?.to_owned();
            (ext_ok && !stem.starts_with('.')).then_some(stem)
        })
        .collect();
    names.sort();
    names
}

/// 檢查通過、可以移除的一個檔案。
#[derive(Clone, Debug)]
pub struct RemovePlan {
    pub kind: Kind,
    pub path: PathBuf,
    /// 檔案現在的內容（對話框摘要用；讀不到是空的）。
    pub content: String,
}

/// 決定要移除哪個檔案：名稱和安裝時一樣要是單純的名稱（用主檔名，不含副檔名），而且那個檔案要真的存在、是一般的檔案。
pub fn plan_remove(kind: Kind, name: &str, dir: &Path) -> Result<RemovePlan, String> {
    let stem = safe_stem(name, kind)?;
    let file_name = format!("{stem}.{}", kind.ext());
    let path = dir.join(&file_name);
    if path.parent() != Some(dir) || path.file_name().and_then(|n| n.to_str()) != Some(&file_name) {
        return Err(tf!("名稱「{name}」不能用來當檔名", name = name));
    }
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => {
            return Err(tf!("{} 不是一般的檔案，沒有移除", path.display()));
        }
        Err(_) => {
            let installed = list(kind, dir);
            let hint = if installed.is_empty() {
                t("目前一個都沒有").to_owned()
            } else {
                tf!("已安裝的：{}", installed.join("、"))
            };
            return Err(tf!(
                "沒有安裝這個{kind}：{name}（{hint}）",
                kind = kind.label(),
                name = stem,
                hint = hint
            ));
        }
    }
    let content = std::fs::read(&path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    Ok(RemovePlan { kind, path, content })
}

/// 刪掉檔案。只刪 [`plan_remove`] 決定的那一個，刪之前再確認一次它還是一般的檔案。
pub fn remove(plan: &RemovePlan) -> Result<PathBuf, String> {
    match std::fs::symlink_metadata(&plan.path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(tf!("{} 不是一般的檔案，沒有移除", plan.path.display())),
        Err(e) => return Err(format!("{}: {e}", plan.path.display())),
    }
    std::fs::remove_file(&plan.path).map_err(|e| format!("{}: {e}", plan.path.display()))?;
    Ok(plan.path.clone())
}

/// 寫入檔案（先寫暫存檔再改名）。回傳寫入的位置。
pub fn write(plan: &Plan) -> Result<PathBuf, String> {
    let dir = plan
        .path
        .parent()
        .ok_or_else(|| t("找不到目標資料夾").to_owned())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // 檢查之後到寫入之前目標被換成資料夾或連結：不寫
    if let Ok(meta) = std::fs::symlink_metadata(&plan.path)
        && !meta.is_file()
    {
        return Err(tf!(
            "{} 已經存在，而且不是一般的檔案，沒有安裝",
            plan.path.display()
        ));
    }
    let tmp = dir.join(".feditor-install.tmp");
    std::fs::write(&tmp, &plan.content).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &plan.path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", plan.path.display())
    })?;
    Ok(plan.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MACRO: &str = "// @name 加括號\n// @shortcut Alt+9\neditor.wrap(\"(\", \")\");\n";
    const PREVIEW: &str = "// @name 記錄檔\n// @extensions log\n// @output table\nfunction preview(t){return {header:[],rows:[]};}\n";
    const SYNTAX: &str = "name = Lua\nextensions = lua\nline_comment = --\nkeywords = end function\n";
    const PROJECT: &str = "[tools.go]\nversion_args = [\"version\"]\n\n[[project]]\nlanguages = [\"Go\"]\nmanifest = [\"go.mod\"]\ntool = \"go\"\n\n[[project.command]]\nargs = [\"test\", \"./...\"]\n";
    const THEME: &str = "name = Mine\nmode = dark\nbase = Tokyo Night\neditor_bg = #0D1117\n";

    #[test]
    fn kinds_have_fixed_words_and_extensions() {
        for (k, w, e) in [
            (Kind::Macro, "macro", "js"),
            (Kind::Preview, "preview", "js"),
            (Kind::Syntax, "syntax", "conf"),
            (Kind::Theme, "theme", "conf"),
            (Kind::Project, "project", "toml"),
        ] {
            assert_eq!((k.word(), k.ext()), (w, e));
            assert_eq!(Kind::parse(w), Some(k));
            assert_eq!(Kind::parse(&w.to_uppercase()), Some(k));
        }
        assert_eq!(Kind::parse("macros"), None);
        assert_eq!(Kind::parse(""), None);
    }

    #[test]
    fn stems_allow_plain_names_and_drop_the_matching_extension() {
        for ok in ["wrap", "加括號", "my macro", "a-b_c", "v1.2", "Dracula 2"] {
            assert_eq!(safe_stem(ok, Kind::Macro).as_deref(), Ok(ok), "{ok}");
        }
        assert_eq!(safe_stem("wrap.js", Kind::Macro).as_deref(), Ok("wrap"));
        assert_eq!(safe_stem("WRAP.JS", Kind::Preview).as_deref(), Ok("WRAP"));
        assert_eq!(safe_stem("  x  ", Kind::Theme).as_deref(), Ok("x"), "前後的空白先修剪掉");
        // 別種的副檔名不去掉（變成名稱的一部分：x.conf.js）
        assert_eq!(safe_stem("x.conf", Kind::Macro).as_deref(), Ok("x.conf"));
    }

    #[test]
    fn stems_reject_anything_that_could_leave_the_folder_or_confuse_the_system() {
        let long = "x".repeat(MAX_NAME_CHARS + 1);
        for bad in [
            "", "   ", ".", "..", "../x", "..\\x", "a/b", "a\\b", "/etc/passwd", "C:x", "C:\\x", "x:y",
            "a\0b", "a\nb", "a*b", "a?b", "a<b", "a|b", "a\"b", ".hidden", "trail.", "a..b",
            "con", "CON", "nul.txt", "Aux", "com1", "LPT9", "con.js", &long, "~", "x;rm", "x$y", "a%20b",
        ] {
            assert!(safe_stem(bad, Kind::Macro).is_err(), "{bad:?} 應該被拒絕");
        }
        // 長度剛好在上限內
        assert!(safe_stem(&"x".repeat(MAX_NAME_CHARS), Kind::Macro).is_ok());
        // com10 不是保留名稱；com 沒有數字也不是
        assert!(safe_stem("com10", Kind::Macro).is_ok());
        assert!(safe_stem("com", Kind::Macro).is_ok());
    }

    #[test]
    fn a_valid_file_is_planned_inside_the_target_folder_only() {
        let dir = tempfile::tempdir().unwrap();
        for (kind, name, content) in [
            (Kind::Macro, "wrap", MACRO),
            (Kind::Preview, "log.js", PREVIEW),
            (Kind::Syntax, "lua", SYNTAX),
            (Kind::Theme, "mine.conf", THEME),
            (Kind::Project, "go.toml", PROJECT),
        ] {
            let p = plan(kind, name, content, dir.path()).unwrap();
            assert_eq!(p.path.parent(), Some(dir.path()), "{kind:?}");
            assert_eq!(p.path.extension().unwrap(), kind.ext());
            assert_eq!(p.existing, Existing::None);
            assert_eq!(p.content, content);
        }
        assert_eq!(
            plan(Kind::Macro, "wrap.js", MACRO, dir.path()).unwrap().path,
            dir.path().join("wrap.js")
        );
        assert!(plan(Kind::Macro, "../evil", MACRO, dir.path()).is_err());
        assert!(plan(Kind::Macro, "sub/evil", MACRO, dir.path()).is_err());
    }

    #[test]
    fn broken_contents_are_rejected_with_the_parsers_reason() {
        let dir = tempfile::tempdir().unwrap();
        let reject = |kind, content: &str| plan(kind, "x", content, dir.path()).unwrap_err();
        // 巨集：快捷鍵看不懂
        assert!(reject(Kind::Macro, "// @shortcut A\nx").contains("@shortcut"));
        assert!(reject(Kind::Macro, "// @shortcut Ctrl+Nope\nx").contains("@shortcut"));
        // 預覽外掛：缺 @extensions、@output 不認得
        assert!(reject(Kind::Preview, "// @output table\nfunction preview(){}").contains("@extensions"));
        assert!(reject(Kind::Preview, "// @extensions log\n// @output nope\n").contains("@output"));
        // 語法檔、配色檔
        assert!(plan(Kind::Syntax, "x", "extensions = lua\n", dir.path()).is_err(), "缺 name");
        assert!(plan(Kind::Theme, "x", "name = X\nbogus = #fff\n", dir.path()).is_err(), "不認得的設定");
        assert!(plan(Kind::Theme, "x", "name = X\neditor_bg = red\n", dir.path()).is_err(), "不是顏色");
        assert!(plan(Kind::Theme, "x", "name = X\nbase = 不存在的配色\n", dir.path()).is_err());
        // 專案命令規則：不是 TOML、不認得的設定、沒有命令
        assert!(reject(Kind::Project, "[[project]\n").contains("第 1 行"));
        assert!(reject(Kind::Project, "bogus = 1\n").contains("bogus"));
        assert!(reject(Kind::Project, "[[project]]\nlanguages = [\"Go\"]\ncommand = []\n").contains("command"));
        // 空的、二進位、太大
        assert!(reject(Kind::Macro, "  \n ").contains("空"));
        assert!(reject(Kind::Macro, "a\0b").contains("文字檔"));
        let big = "x".repeat(MAX_BYTES + 1);
        assert!(reject(Kind::Macro, &big).contains("太大"));
        assert!(plan(Kind::Macro, "x", &"x".repeat(MAX_BYTES), dir.path()).is_ok(), "剛好上限");
    }

    #[test]
    fn existing_files_are_reported_as_same_or_different_and_odd_targets_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("wrap.js");
        std::fs::write(&file, MACRO).unwrap();
        assert_eq!(plan(Kind::Macro, "wrap", MACRO, dir.path()).unwrap().existing, Existing::Same);
        // 換行不同不算不同
        let crlf = MACRO.replace('\n', "\r\n");
        assert_eq!(plan(Kind::Macro, "wrap", &crlf, dir.path()).unwrap().existing, Existing::Same);
        let other = format!("{MACRO}// more\n");
        assert_eq!(plan(Kind::Macro, "wrap", &other, dir.path()).unwrap().existing, Existing::Different);
        // 目標是資料夾：不安裝
        std::fs::create_dir(dir.path().join("folder.js")).unwrap();
        assert!(plan(Kind::Macro, "folder", MACRO, dir.path()).unwrap_err().contains("不是一般的檔案"));
    }

    #[test]
    fn write_creates_the_folder_replaces_the_file_and_leaves_no_temp_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("nested").join("macros");
        let p = plan(Kind::Macro, "wrap", MACRO, &dir).unwrap();
        assert_eq!(write(&p).unwrap(), dir.join("wrap.js"));
        assert_eq!(std::fs::read_to_string(dir.join("wrap.js")).unwrap(), MACRO);
        // 覆蓋
        let newer = format!("{MACRO}// v2\n");
        let p = plan(Kind::Macro, "wrap", &newer, &dir).unwrap();
        assert_eq!(p.existing, Existing::Different);
        write(&p).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("wrap.js")).unwrap(), newer);
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("wrap.js")], "沒有留下暫存檔");
        // 計畫之後目標被換成資料夾：寫入時再擋一次
        let p = plan(Kind::Macro, "late", MACRO, &dir).unwrap();
        std::fs::create_dir(dir.join("late.js")).unwrap();
        assert!(write(&p).is_err());
        assert!(dir.join("late.js").is_dir());
    }

    #[test]
    fn list_and_remove_only_touch_regular_files_with_the_right_extension_inside_the_folder() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("macros");
        std::fs::create_dir(&dir).unwrap();
        for f in ["b.js", "a.js", "C.JS", "x.conf", ".hidden.js", ".feditor-install.tmp"] {
            std::fs::write(dir.join(f), MACRO).unwrap();
        }
        std::fs::create_dir(dir.join("folder.js")).unwrap();
        let outside = root.path().join("outside.js");
        std::fs::write(&outside, MACRO).unwrap();
        assert_eq!(list(Kind::Macro, &dir), ["C", "a", "b"], "只列 .js 的一般檔案，排序");
        assert_eq!(list(Kind::Syntax, &dir), ["x"]);
        assert!(list(Kind::Theme, &root.path().join("不存在")).is_empty());

        let plan = plan_remove(Kind::Macro, "a", &dir).unwrap();
        assert_eq!(plan.path, dir.join("a.js"));
        assert_eq!(plan.content, MACRO);
        assert_eq!(plan_remove(Kind::Macro, "a.js", &dir).unwrap().path, dir.join("a.js"), "帶副檔名也行");
        assert_eq!(remove(&plan).unwrap(), dir.join("a.js"));
        assert!(!dir.join("a.js").exists());
        assert!(dir.join("b.js").exists() && outside.exists(), "別的檔案不動");

        // 不存在：說明有哪些可以移除
        let e = plan_remove(Kind::Macro, "a", &dir).unwrap_err();
        assert!(e.contains("沒有安裝") && e.contains("b") && e.contains("C"), "{e}");
        assert!(plan_remove(Kind::Theme, "z", &root.path().join("空")).unwrap_err().contains("一個都沒有"));
        // 目標是資料夾：不刪
        assert!(plan_remove(Kind::Macro, "folder", &dir).unwrap_err().contains("不是一般的檔案"));
        assert!(dir.join("folder.js").is_dir());
        // 路徑穿越與保留名稱：和安裝一樣擋下，外面的檔案不會被刪
        for bad in ["../outside", "..\\outside", "/outside", "sub/x", "con", "", ".."] {
            assert!(plan_remove(Kind::Macro, bad, &dir).is_err(), "{bad:?}");
        }
        assert!(outside.exists());
        // 計畫之後檔案被換成資料夾：刪的時候再擋一次
        let plan = plan_remove(Kind::Macro, "b", &dir).unwrap();
        std::fs::remove_file(dir.join("b.js")).unwrap();
        std::fs::create_dir(dir.join("b.js")).unwrap();
        assert!(remove(&plan).is_err());
        assert!(dir.join("b.js").is_dir());
    }

    #[test]
    fn summaries_show_the_header_and_previews_are_truncated() {
        assert_eq!(summary_lines(Kind::Macro, MACRO), ["@name 加括號", "@shortcut Alt+9"]);
        assert_eq!(
            summary_lines(Kind::Preview, PREVIEW),
            ["@name 記錄檔", "@extensions log", "@output table"]
        );
        assert_eq!(summary_lines(Kind::Syntax, SYNTAX), ["name = Lua", "extensions = lua"]);
        assert_eq!(
            summary_lines(Kind::Theme, THEME),
            ["name = Mine", "mode = dark", "base = Tokyo Night"]
        );
        // 專案命令規則：列出會執行的命令，偵測工具時會自動執行的排最前面
        let shown = summary_lines(Kind::Project, PROJECT);
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(shown[0].contains("go version") && shown[1].contains("go test ./..."), "{shown:?}");
        // 檔頭之後的 @ 不算
        assert_eq!(summary_lines(Kind::Macro, "code();\n// @name x\n"), Vec::<String>::new());
        let long = (1..=30).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
        let shown = preview_text(&long, 5, 100);
        assert_eq!(shown.lines().count(), 6);
        assert!(shown.starts_with("line 1\n") && shown.contains("25"));
        assert!(preview_text(&"x".repeat(300), 5, 20).ends_with('…'));
        assert_eq!(preview_text("a\nb", 5, 20), "a\nb");
    }
}
