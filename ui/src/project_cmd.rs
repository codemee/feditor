//! 專案命令：開啟某種語言的檔案時，從檔案所在資料夾往上找專案設定檔（`Cargo.toml`、`pyproject.toml`、`package.json`…），
//! 把其中可以執行的命令列為「在終端機執行」的選項（設計見 `docs/project-commands.md`）。
//!
//! - 要找哪些設定檔、列出哪些命令，由宣告式的規則檔決定（`project_rules`），規則只讀設定檔、產生命令的描述，不執行任何東西。
//! - 工具偵測（[`detect_tool`]）找命令需要的工具（`cargo`、`uv`、`npm`…），並用 `--version` 確認真的能跑。
//! - **工具不是可用的，它的命令就不會進入可選清單**，只留一筆說明（[`Notice`]），避免出現按了執行不了的項目。
//! - 結果由背景執行緒算好、快取（[`Resolver`]），和直譯器搜尋（`runtime_env::Resolver`）互不相干。

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::project_rules::{self, CommandSpec, Rules, ToolSpec};

/// 選單直接列出幾個專案命令，其餘收進「更多…」。
pub const MAX_LISTED: usize = 12;

// ───────────────────────────── 工具偵測 ─────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Available {
        path: PathBuf,
        version: String,
    },
    NotFound,
    /// 找到了但跑不起來（例如 rustup 的 `cargo` 沒有安裝任何工具鏈），附上原因。
    Broken(String),
}

/// 工具在 `PATH`（以及規則寫的固定位置）上的實際檔案；Windows 試 `.exe`、`.cmd`、`.bat`，
/// 並排除商店的假捷徑 `WindowsApps`。
pub fn find_tool(
    spec: &ToolSpec,
    home: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_var
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    dirs.extend(spec.dirs.iter().filter_map(|d| match d.strip_prefix("~/") {
        Some(rest) => home.map(|h| h.join(rest)),
        None => Some(PathBuf::from(d)),
    }));
    dirs.iter()
        .filter(|d| {
            !d.to_string_lossy()
                .to_ascii_lowercase()
                .replace('\\', "/")
                .contains("windowsapps")
        })
        .find_map(|d| project_rules::executable_in(d, &spec.name))
}

/// 確認工具能執行的函式（工具的路徑、參數）；測試換成假的。
pub type Probe<'a> = &'a dyn Fn(&Path, &[String]) -> Result<String, String>;

/// 偵測工具：先找檔案，找到了再用 `probe` 確認真的能執行（回傳版本號；不能執行回傳原因）。
pub fn detect_tool(
    spec: &ToolSpec,
    home: Option<&Path>,
    path_var: Option<&OsStr>,
    probe: Probe<'_>,
) -> ToolStatus {
    match find_tool(spec, home, path_var) {
        None => ToolStatus::NotFound,
        Some(path) => match probe(&path, &spec.version_args) {
            Ok(version) => ToolStatus::Available { path, version },
            Err(reason) => ToolStatus::Broken(reason),
        },
    }
}

/// 執行 `工具 --version`（規則可以改用別的參數，例如 `go version`）：成功回傳版本號；打不開、逾時、離開碼不是 0 都回傳原因（不會執行任何專案裡的東西）。
pub fn probe_tool(path: &Path, args: &[String], timeout: Duration) -> Result<String, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(path);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timeout".to_owned());
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let mut out = Vec::new();
    if let Some(mut s) = child.stdout.take() {
        let _ = s.read_to_end(&mut out);
    }
    let mut err = Vec::new();
    if let Some(mut s) = child.stderr.take() {
        let _ = s.read_to_end(&mut err);
    }
    if !status.success() {
        let text = String::from_utf8_lossy(&err);
        let line = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        let line: String = line.chars().take(160).collect();
        return Err(if line.is_empty() {
            format!("exit code {}", status.code().unwrap_or(-1))
        } else {
            line
        });
    }
    let text = String::from_utf8_lossy(&out).into_owned() + &String::from_utf8_lossy(&err);
    Ok(crate::runtime_env::first_dotted_number(&text).unwrap_or_default())
}

// ───────────────────────────── 結果 ─────────────────────────────

/// 確認能執行的專案命令。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectCommand {
    pub id: String,
    pub label: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// 來源的名稱（設定檔的檔名），顯示用。
    pub source: String,
    pub extra_sep: bool,
    /// 命令背後實際的內容（npm 腳本寫的那一行）。
    pub detail: Option<String>,
    /// 沒有直譯器、使用者也沒選過時，可不可以自動用它（npm 的腳本不行）。
    pub auto: bool,
}

impl ProjectCommand {
    /// 滑鼠停在選單項目上時顯示：執行的資料夾、完整的命令列，以及腳本實際的內容。
    pub fn tooltip(&self) -> String {
        let line = std::iter::once(self.program.display().to_string())
            .chain(self.args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ");
        let mut text = format!("{}\n{line}", self.cwd.display());
        if let Some(detail) = &self.detail {
            text.push_str("\n→ ");
            text.push_str(detail);
        }
        text
    }
}

/// 「找到專案設定，但工具用不了」的說明（不是可以按的項目）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub tool: String,
    pub evidence: String,
    /// `None`：找不到工具；`Some`：找到了但跑不起來，附原因。
    pub problem: Option<String>,
    /// 安裝提示；規則沒寫就是空的。
    pub hint: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectResolved {
    pub commands: Vec<ProjectCommand>,
    pub notices: Vec<Notice>,
    /// 命令來源的設定檔檔名（不重複），選單標題用。
    pub sources: Vec<String>,
}

impl ProjectResolved {
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.notices.is_empty()
    }
    pub fn find(&self, id: &str) -> Option<&ProjectCommand> {
        self.commands.iter().find(|c| c.id == id)
    }
}

/// 同步做完整個搜尋。背景執行緒用它；測試也直接呼叫（`probe` 可以換成假的）。
pub fn resolve(
    rules: &Rules,
    lang: &str,
    file: &Path,
    home: Option<&Path>,
    path_var: Option<&OsStr>,
    probe: Probe<'_>,
) -> ProjectResolved {
    let mut out = ProjectResolved::default();
    let mut status: HashMap<String, ToolStatus> = HashMap::new();
    for finding in rules.findings(lang, file, home) {
        if finding.commands.is_empty() {
            continue;
        }
        let bind = |out: &mut ProjectResolved, spec: &CommandSpec, program: PathBuf| {
            if out.commands.iter().any(|c| c.id == spec.id) {
                return;
            }
            out.commands.push(ProjectCommand {
                id: spec.id.clone(),
                label: spec.label.clone(),
                program,
                args: spec.args.clone(),
                cwd: finding.cwd.clone(),
                source: finding.source.clone(),
                extra_sep: spec.extra_sep,
                detail: spec.detail.clone(),
                auto: finding.auto,
            });
            if !out.sources.contains(&finding.source) {
                out.sources.push(finding.source.clone());
            }
        };
        // 自己就是執行檔的命令（虛擬環境裡的腳本）不需要工具
        let (direct, by_tool): (Vec<&CommandSpec>, Vec<&CommandSpec>) =
            finding.commands.iter().partition(|c| c.program.is_some());
        if let Some(tool) = finding.tool.as_ref().filter(|_| !by_tool.is_empty()) {
            match status
                .entry(tool.name.clone())
                .or_insert_with(|| detect_tool(tool, home, path_var, probe))
                .clone()
            {
                ToolStatus::Available { path, .. } => {
                    for spec in by_tool {
                        bind(&mut out, spec, path.clone());
                    }
                }
                other => {
                    if !out.notices.iter().any(|n| n.tool == tool.name) {
                        let problem = if let ToolStatus::Broken(reason) = other {
                            Some(reason)
                        } else {
                            None
                        };
                        out.notices.push(Notice {
                            tool: tool.name.clone(),
                            evidence: finding.evidence.clone(),
                            problem,
                            hint: tool.hint.clone(),
                        });
                    }
                }
            }
        }
        for spec in direct {
            if let Some(program) = spec.program.clone() {
                bind(&mut out, spec, program);
            }
        }
    }
    out
}

// ───────────────────────────── 背景搜尋與快取 ─────────────────────────────

const STALE_AFTER: Duration = Duration::from_secs(30);
const STALE_AFTER_EMPTY: Duration = Duration::from_secs(5);

enum Slot {
    Pending,
    Ready(Arc<ProjectResolved>, Instant, bool),
}

/// 背景搜尋與快取：依（語言, 檔案路徑）記住結果（命令和檔案的位置有關，例如 `examples/` 底下的檔案）；
/// 第一次問的時候回傳 `None` 並開背景執行緒去找，找完叫畫面重畫；結果太舊了先給舊的、同時在背景重找。
#[derive(Clone, Default)]
pub struct Resolver {
    rules: Arc<Rules>,
    slots: Arc<Mutex<HashMap<(String, PathBuf), Slot>>>,
}

impl Resolver {
    /// 換一組規則（重新讀了使用者的規則檔）：之前的結果全部作廢，下次問的時候重找。
    pub fn set_rules(&mut self, rules: Rules) {
        self.rules = Arc::new(rules);
        // 換一個新的表，還在跑的舊執行緒寫不進來
        self.slots = Arc::default();
    }

    /// 這個語言有沒有專案命令的規則。
    pub fn supports(&self, lang: &str) -> bool {
        self.rules.supports(lang)
    }

    pub fn get(
        &self,
        ctx: &egui::Context,
        lang: &str,
        file: &Path,
    ) -> Option<Arc<ProjectResolved>> {
        if !self.supports(lang) {
            return None;
        }
        let key = (lang.to_owned(), file.to_path_buf());
        let mut slots = self.slots.lock().ok()?;
        let (current, spawn) = match slots.get(&key) {
            None => (None, true),
            Some(Slot::Pending) => (None, false),
            Some(Slot::Ready(r, at, refreshing)) => {
                let limit = if r.is_empty() {
                    STALE_AFTER_EMPTY
                } else {
                    STALE_AFTER
                };
                (Some(r.clone()), !*refreshing && at.elapsed() > limit)
            }
        };
        if spawn {
            match slots.get_mut(&key) {
                Some(Slot::Ready(_, _, refreshing)) => *refreshing = true,
                _ => {
                    slots.insert(key.clone(), Slot::Pending);
                }
            }
            let (slots, rules, ctx) = (self.slots.clone(), self.rules.clone(), ctx.clone());
            std::thread::spawn(move || {
                let home = std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .filter(|h| !h.is_empty())
                    .map(PathBuf::from);
                let path = std::env::var_os("PATH");
                let probe = |p: &Path, args: &[String]| probe_tool(p, args, Duration::from_secs(4));
                let resolved = resolve(
                    &rules,
                    &key.0,
                    &key.1,
                    home.as_deref(),
                    path.as_deref(),
                    &probe,
                );
                if let Ok(mut slots) = slots.lock() {
                    slots.insert(key, Slot::Ready(Arc::new(resolved), Instant::now(), false));
                }
                ctx.request_repaint();
            });
        }
        current
    }

    /// 全部標成過期（使用者按了「重新搜尋」，或剛裝好工具）：下次問的時候在背景重找，找完之前先顯示舊的。
    pub fn refresh(&self) {
        let Ok(mut slots) = self.slots.lock() else {
            return;
        };
        for slot in slots.values_mut() {
            if let Slot::Ready(_, at, _) = slot {
                *at = at
                    .checked_sub(STALE_AFTER + Duration::from_secs(1))
                    .unwrap_or(*at);
            }
        }
    }
}

// ───────────────────────────── 現在要用哪一個 ─────────────────────────────

/// 設定裡記住「手動選了專案命令」的鍵（值是命令的 `id`）。直譯器的選擇鍵不變（見 `runtime_env::choice_key`），
/// 所以舊的設定檔照樣讀得進來。
pub fn command_choice_key(lang: &str, project_root: &str) -> String {
    format!("{project_root}#cmd:{lang}")
}

/// 按下「執行」時實際會用的東西。
pub enum Active<'a> {
    Command(&'a ProjectCommand),
    Interpreter(&'a crate::runtime_env::Item),
    None,
}

/// 決定現在用什麼：手動選的專案命令（還在、而且能執行）優先；
/// 否則是直譯器（手動選的或自動找到的第一個能執行的，**預設仍是直譯器**）；
/// 都沒有（例如 Rust 沒有直譯器，或 Python 的直譯器都壞了）才用第一個可以自動用的專案命令
/// （npm 的腳本可能是 `deploy` 之類的，要使用者選過才行）。
pub fn active<'a>(
    manual_command: Option<&str>,
    manual_interpreter: Option<&str>,
    interpreters: Option<&'a crate::runtime_env::Resolved>,
    project: Option<&'a ProjectResolved>,
) -> Active<'a> {
    if let Some(command) = manual_command.and_then(|id| project.and_then(|p| p.find(id))) {
        return Active::Command(command);
    }
    if let Some(item) = interpreters.and_then(|r| r.chosen(manual_interpreter)) {
        return Active::Interpreter(item);
    }
    match project.and_then(|p| p.commands.iter().find(|c| c.auto)) {
        Some(command) => Active::Command(command),
        None => Active::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_rules::Finding;

    /// 用內建的規則搜尋。
    fn resolve(
        lang: &str,
        file: &Path,
        home: Option<&Path>,
        path_var: Option<&OsStr>,
        probe: Probe<'_>,
    ) -> ProjectResolved {
        super::resolve(&Rules::default(), lang, file, home, path_var, probe)
    }

    fn cargo_findings(file: &Path, home: Option<&Path>) -> Vec<Finding> {
        Rules::default().findings("Rust", file, home)
    }

    fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// 在 `bin` 資料夾放一個假的工具檔案，回傳那個 `PATH`。
    fn path_with(bin: &Path, tools: &[&str]) -> std::ffi::OsString {
        std::fs::create_dir_all(bin).unwrap();
        for tool in tools {
            std::fs::write(
                bin.join(format!("{tool}{}", if cfg!(windows) { ".exe" } else { "" })),
                "",
            )
            .unwrap();
        }
        std::env::join_paths([bin]).unwrap()
    }

    fn ok_probe(_: &Path, _: &[String]) -> Result<String, String> {
        Ok("1.0.0".to_owned())
    }

    fn labels(r: &ProjectResolved) -> Vec<&str> {
        r.commands.iter().map(|c| c.label.as_str()).collect()
    }

    const PKG: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";

    #[test]
    fn cargo_lists_run_test_build_and_puts_the_commands_of_the_current_file_first() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", PKG);
        write(dir.path(), "src/main.rs", "fn main() {}");
        let example = write(dir.path(), "examples/hello.rs", "fn main() {}");
        let path = path_with(&dir.path().join("bin"), &["cargo"]);
        let r = resolve("Rust", &example, None, Some(&path), &ok_probe);
        assert_eq!(
            labels(&r),
            [
                "cargo run --example hello",
                "cargo run",
                "cargo test",
                "cargo build"
            ]
        );
        assert!(r.notices.is_empty());
        assert_eq!(r.commands[0].cwd, dir.path());
        assert_eq!(r.sources, ["Cargo.toml"]);
        assert!(
            r.commands
                .iter()
                .all(|c| !c.args.iter().any(|a| a.contains("hello.rs"))),
            "cargo 不接目前的檔案"
        );
    }

    #[test]
    fn cargo_with_several_binaries_lists_each_with_bin_and_a_lib_has_no_run() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", PKG);
        write(dir.path(), "src/main.rs", "fn main() {}");
        let tool = write(dir.path(), "src/bin/tool.rs", "fn main() {}");
        let f = cargo_findings(&tool, None);
        let ids: Vec<&str> = f[0].commands.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "cargo:bin:tool",
                "cargo:bin:demo",
                "cargo:test",
                "cargo:build"
            ],
            "有兩個執行檔又沒有 default-run：沒有單純的 cargo run"
        );

        let lib = tempfile::tempdir().unwrap();
        write(lib.path(), "Cargo.toml", PKG);
        let src = write(lib.path(), "src/lib.rs", "");
        let ids: Vec<String> = cargo_findings(&src, None)[0]
            .commands
            .iter()
            .map(|c| c.id.clone())
            .collect();
        assert_eq!(ids, ["cargo:test", "cargo:build"], "只有函式庫：不能 run");
    }

    #[test]
    fn cargo_integration_tests_and_the_nearest_manifest_win() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "Cargo.toml",
            "[workspace]\nmembers = [\"member\"]\n",
        );
        write(
            dir.path(),
            "member/Cargo.toml",
            "[package]\nname = \"member\"\nversion = \"0.1.0\"\n",
        );
        write(dir.path(), "member/src/main.rs", "fn main() {}");
        let test = write(dir.path(), "member/tests/api.rs", "");
        let f = cargo_findings(&test, None);
        assert_eq!(
            f[0].cwd,
            dir.path().join("member"),
            "用最近的 Cargo.toml（成員自己的）"
        );
        assert_eq!(f[0].commands[0].label, "cargo test --test api");
        // 虛擬 workspace 根目錄（沒有 [package]）只有 test、build
        let root_file = write(dir.path(), "xtask.rs", "");
        let ids: Vec<String> = cargo_findings(&root_file, None)[0]
            .commands
            .iter()
            .map(|c| c.id.clone())
            .collect();
        assert_eq!(ids, ["cargo:test", "cargo:build"]);
    }

    #[test]
    fn the_search_stops_at_a_git_folder_and_ignores_unreadable_manifests() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", PKG);
        write(dir.path(), "inner/.git/HEAD", "");
        let file = write(dir.path(), "inner/a.rs", "");
        assert!(
            cargo_findings(&file, None).is_empty(),
            "不會用 .git 外面別的專案的設定"
        );
        let bad = tempfile::tempdir().unwrap();
        write(bad.path(), "Cargo.toml", "this is [not toml");
        let file = write(bad.path(), "a.rs", "");
        assert!(
            cargo_findings(&file, None).is_empty(),
            "讀不懂的設定檔直接略過"
        );
    }

    #[test]
    fn a_missing_tool_produces_one_notice_and_no_clickable_command() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", PKG);
        let file = write(dir.path(), "src/main.rs", "fn main() {}");
        let empty_path = path_with(&dir.path().join("empty"), &[]);
        let r = resolve("Rust", &file, None, Some(&empty_path), &ok_probe);
        assert!(r.commands.is_empty(), "沒有 cargo：不放可以按的項目");
        assert_eq!(r.notices.len(), 1);
        assert_eq!(r.notices[0].tool, "cargo");
        assert_eq!(r.notices[0].evidence, "Cargo.toml");
        assert_eq!(r.notices[0].problem, None);
        assert!(!r.notices[0].hint.is_empty());
    }

    #[test]
    fn a_broken_tool_is_reported_with_its_reason_and_not_offered() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", PKG);
        let file = write(dir.path(), "src/main.rs", "fn main() {}");
        let path = path_with(&dir.path().join("bin"), &["cargo"]);
        let broken =
            |_: &Path, _: &[String]| Err("rustup could not choose a version of cargo".to_owned());
        let r = resolve("Rust", &file, None, Some(&path), &broken);
        assert!(r.commands.is_empty());
        assert_eq!(
            r.notices[0].problem.as_deref(),
            Some("rustup could not choose a version of cargo")
        );
    }

    #[test]
    fn tools_are_also_found_in_their_fixed_home_folders() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".cargo/bin");
        path_with(&bin, &["cargo"]);
        let spec = &Rules::default().tool("cargo");
        let found = find_tool(spec, Some(home.path()), Some(OsStr::new("")))
            .expect("PATH 沒有也要試 ~/.cargo/bin");
        assert!(found.starts_with(&bin));
        assert!(find_tool(spec, None, Some(OsStr::new(""))).is_none());
    }

    #[test]
    fn uv_projects_offer_uv_commands_only_when_uv_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "pyproject.toml",
            "[project]\nname = \"app\"\n[project.scripts]\nserve = \"app:main\"\n",
        );
        write(dir.path(), "uv.lock", "");
        let file = write(dir.path(), "main.py", "print(1)");
        let none = path_with(&dir.path().join("none"), &[]);
        let r = resolve("Python", &file, None, Some(&none), &ok_probe);
        assert!(r.commands.is_empty(), "沒有 uv：不能按的項目一個都不放");
        assert_eq!(r.notices.len(), 1);
        assert_eq!(
            (r.notices[0].tool.as_str(), r.notices[0].evidence.as_str()),
            ("uv", "pyproject.toml, uv.lock")
        );

        let with_uv = path_with(&dir.path().join("with"), &["uv"]);
        let r = resolve("Python", &file, None, Some(&with_uv), &ok_probe);
        assert_eq!(labels(&r), ["uv run main.py", "uv run serve"]);
        assert_eq!(
            r.commands[0].args,
            ["run".to_owned(), file.display().to_string()],
            "接的是目前檔案的完整路徑"
        );
        assert_eq!(r.commands[1].args, ["run", "serve"]);
        assert!(r.notices.is_empty());
    }

    #[test]
    fn scripts_installed_in_a_venv_named_venv_or_env_are_listed_too() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "pyproject.toml",
            "[project]\nname = \"app\"\n[project.scripts]\nserve = \"app:main\"\nother = \"app:other\"\n",
        );
        let bin = |env: &str, name: &str| {
            format!(
                "{env}/{}",
                if cfg!(windows) {
                    format!("Scripts/{name}.exe")
                } else {
                    format!("bin/{name}")
                }
            )
        };
        write(dir.path(), "venv/pyvenv.cfg", "");
        write(dir.path(), &bin("venv", "serve"), "");
        write(dir.path(), "env/pyvenv.cfg", "");
        write(dir.path(), &bin("env", "other"), "");
        let file = write(dir.path(), "main.py", "");
        let none = path_with(&dir.path().join("none"), &[]);
        let r = resolve("Python", &file, None, Some(&none), &ok_probe);
        assert_eq!(
            labels(&r),
            ["other", "serve"],
            "不同名字的環境裡的腳本都要列出來"
        );
    }

    #[test]
    fn venv_scripts_run_directly_even_without_uv() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "pyproject.toml",
            "[project]\nname = \"app\"\n[project.scripts]\nserve = \"app:main\"\n[tool.uv]\n",
        );
        write(dir.path(), ".venv/pyvenv.cfg", "");
        let exe = if cfg!(windows) {
            ".venv/Scripts/serve.exe"
        } else {
            ".venv/bin/serve"
        };
        write(dir.path(), exe, "");
        let file = write(dir.path(), "main.py", "");
        let none = path_with(&dir.path().join("none"), &[]);
        let r = resolve("Python", &file, None, Some(&none), &ok_probe);
        assert_eq!(labels(&r), ["serve"], "有 .venv：腳本直接執行，不需要 uv");
        assert!(
            r.commands[0]
                .program
                .ends_with(Path::new(exe).file_name().unwrap())
        );
        assert_eq!(r.notices.len(), 1, "uv 的專案設定還是提醒一下 uv 沒裝");
        // 有 uv 時，`uv run serve` 也要列出來（uv 會先同步環境），直接執行的版本接在後面
        let with_uv = path_with(&dir.path().join("with"), &["uv"]);
        let r = resolve("Python", &file, None, Some(&with_uv), &ok_probe);
        assert_eq!(labels(&r), ["uv run main.py", "uv run serve", "serve"]);
    }

    #[test]
    fn a_plain_pyproject_without_evidence_of_uv_or_poetry_shows_nothing() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "pyproject.toml",
            "[project]\nname = \"app\"\n[build-system]\nrequires = [\"setuptools\"]\n",
        );
        let file = write(dir.path(), "main.py", "");
        let path = path_with(&dir.path().join("bin"), &["uv", "poetry"]);
        let r = resolve("Python", &file, None, Some(&path), &ok_probe);
        assert!(
            r.is_empty(),
            "光有 pyproject.toml 不代表要用 uv：什麼都不顯示"
        );
    }

    #[test]
    fn poetry_projects_offer_poetry_run() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "pyproject.toml",
            "[tool.poetry]\nname = \"app\"\n[tool.poetry.scripts]\ncli = \"app:main\"\n",
        );
        let file = write(dir.path(), "app.py", "");
        let path = path_with(&dir.path().join("bin"), &["poetry"]);
        let r = resolve("Python", &file, None, Some(&path), &ok_probe);
        assert_eq!(labels(&r), ["poetry run python app.py", "poetry run cli"]);
    }

    fn command(id: &str) -> ProjectCommand {
        ProjectCommand {
            id: id.to_owned(),
            label: id.to_owned(),
            program: PathBuf::from(id),
            args: vec![],
            cwd: PathBuf::new(),
            source: String::new(),
            extra_sep: false,
            detail: None,
            auto: true,
        }
    }

    fn interpreters(works: bool) -> crate::runtime_env::Resolved {
        let candidate = crate::runtime_env::Candidate {
            program: PathBuf::from("/py"),
            args: vec![],
            source: crate::runtime_env::Source::Global,
            origin: "PATH".to_owned(),
            env_dir: None,
        };
        crate::runtime_env::Resolved {
            items: vec![crate::runtime_env::Item {
                candidate,
                version: works.then(|| "3.12".to_owned()),
            }],
        }
    }

    #[test]
    fn the_interpreter_stays_the_default_and_a_chosen_command_wins_only_while_it_exists() {
        let project = ProjectResolved {
            commands: vec![command("cargo:run"), command("cargo:test")],
            ..Default::default()
        };
        let interp = interpreters(true);
        // 沒有手動選：預設仍是直譯器
        assert!(matches!(
            active(None, None, Some(&interp), Some(&project)),
            Active::Interpreter(_)
        ));
        // 手動選了專案命令
        assert!(
            matches!(active(Some("cargo:test"), None, Some(&interp), Some(&project)), Active::Command(c) if c.id == "cargo:test")
        );
        // 選的命令已經不在了（設定檔改了、工具被移除）：退回直譯器
        assert!(matches!(
            active(Some("cargo:gone"), None, Some(&interp), Some(&project)),
            Active::Interpreter(_)
        ));
        // 沒有直譯器（Rust）：用第一個專案命令
        assert!(
            matches!(active(None, None, None, Some(&project)), Active::Command(c) if c.id == "cargo:run")
        );
        // 直譯器都壞了：也用第一個專案命令
        let broken = interpreters(false);
        assert!(matches!(
            active(None, None, Some(&broken), Some(&project)),
            Active::Command(_)
        ));
        // 什麼都沒有
        assert!(matches!(
            active(None, None, Some(&broken), Some(&ProjectResolved::default())),
            Active::None
        ));
        assert!(matches!(active(None, None, None, None), Active::None));
    }

    #[test]
    fn npm_scripts_need_npm_and_are_never_picked_automatically() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "package.json",
            r#"{"scripts": {"deploy": "./deploy.sh", "dev": "vite"}}"#,
        );
        let file = write(dir.path(), "a.js", "");
        let lang = "JavaScript/TypeScript";
        let bin = path_with(&dir.path().join("bin"), &["npm"]);
        let r = resolve(lang, &file, None, Some(&bin), &ok_probe);
        assert_eq!(labels(&r), ["npm run deploy", "npm run dev"]);
        assert!(
            r.commands[0].tooltip().contains("./deploy.sh"),
            "停上去看得到實際會執行什麼"
        );
        assert!(
            matches!(active(None, None, None, Some(&r)), Active::None),
            "沒選過就不執行"
        );
        assert!(
            matches!(active(Some("npm:script:dev"), None, None, Some(&r)), Active::Command(c) if c.label == "npm run dev")
        );
        let broken = |_: &Path, _: &[String]| Err("no node".to_owned());
        let r = resolve(lang, &file, None, Some(&bin), &broken);
        assert!(r.commands.is_empty());
        assert_eq!(r.notices[0].tool, "npm");
    }

    #[test]
    fn a_pep_723_script_without_uv_only_shows_a_notice() {
        let dir = tempfile::tempdir().unwrap();
        let file = write(dir.path(), "a.py", "# /// script\n# ///\n");
        let none = path_with(&dir.path().join("none"), &[]);
        let r = resolve("Python", &file, None, Some(&none), &ok_probe);
        assert!(r.commands.is_empty());
        assert_eq!(
            (r.notices[0].tool.as_str(), r.notices[0].evidence.as_str()),
            ("uv", "PEP 723")
        );
    }

    #[test]
    fn other_languages_have_no_provider_and_the_resolver_ignores_them() {
        let rules = Rules::default();
        assert!(rules.supports("Rust") && rules.supports("Python") && !rules.supports("Go"));
        let dir = tempfile::tempdir().unwrap();
        let file = write(dir.path(), "a.go", "");
        assert!(resolve("Go", &file, None, None, &ok_probe).is_empty());
        assert!(
            Resolver::default()
                .get(&egui::Context::default(), "Go", &file)
                .is_none()
        );
    }

    #[test]
    fn resolver_computes_in_the_background_and_returns_the_cached_result() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", PKG);
        let file = write(dir.path(), "src/main.rs", "fn main() {}");
        let ctx = egui::Context::default();
        let resolver = Resolver::default();
        assert!(
            resolver.get(&ctx, "Rust", &file).is_none(),
            "第一次：背景開始找"
        );
        let start = Instant::now();
        let found = loop {
            if let Some(r) = resolver.get(&ctx, "Rust", &file) {
                break r;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "背景搜尋太久");
            std::thread::sleep(Duration::from_millis(20));
        };
        // 不管這台機器有沒有裝 cargo，都不會同時有命令和說明，而且一定有東西可以告訴使用者
        assert!(
            found.commands.is_empty() != found.notices.is_empty(),
            "{found:?}"
        );
        resolver.refresh();
    }
}
