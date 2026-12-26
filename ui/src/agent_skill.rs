//! 把隨 FEditor 發布的 Agent skill 安裝到 AI 程式助理，或移除。
//!
//! Skill 是一個資料夾：一份 `SKILL.md`，可以再附 `references/`、`examples/` 底下的檔案。
//! Claude Code 放在 `~/.claude/skills/`、Codex 放在 `~/.codex/skills/`
//! （各自可以用環境變數 `CLAUDE_CONFIG_DIR`、`CODEX_HOME` 改位置）。也可以裝到使用者指定的資料夾，
//! 例如專案裡的 `.claude/skills`。
//!
//! 內容都編進執行檔（[`SKILLS`]），所以離線也能裝，而且永遠和這個版本相符。
//!
//! 安全：只動 [`Skill::files`] 列出的那幾個檔案、而且 `SKILL.md` 帶著 `name: 名稱` 才算是我們的；
//! 同名但不是我們的東西不覆蓋也不刪除；移除時只刪我們寫的檔案，使用者自己加進去的檔案留著。

use feditor_core::i18n::t;
use feditor_core::tf;
use std::path::{Path, PathBuf};

/// 一個內建的 skill。
pub struct Skill {
    /// 名稱，也是安裝時的資料夾名稱。
    pub name: &'static str,
    /// 檔案：（相對於 skill 資料夾的路徑，內容）。第一個必須是 `SKILL.md`。路徑一律用 `/`，
    /// 不含 `..`，只在 `references/`、`examples/` 底下（測試會檢查）。
    pub files: &'static [(&'static str, &'static str)],
}

impl Skill {
    /// 一句話說明（設定面板與 `feditor skill list` 顯示），依介面語言翻譯。
    pub fn summary(&self) -> &'static str {
        match self.name {
            "feditor-terminal" => t(
                "用 feditor terminal 指令操作 FEditor 的終端機（開新終端機、送文字與按鍵、互相傳訊息）",
            ),
            "feditor-extend" => t("客製 FEditor：寫巨集、預覽外掛、自訂語法、配色與專案命令規則，並安裝到設定資料夾"),
            _ => "",
        }
    }

    /// `SKILL.md` 的內容。
    pub fn skill_md(&self) -> &'static str {
        self.files[0].1
    }

    /// 依相對路徑找一個內建檔案（`/` 或 `\` 都行）。
    pub fn file(&self, rel: &str) -> Option<&'static str> {
        let rel = rel.replace('\\', "/");
        self.files.iter().find(|(p, _)| *p == rel).map(|(_, c)| *c)
    }
}

/// 隨 FEditor 發布的 skill。
pub const SKILLS: &[Skill] = &[
    Skill {
        name: "feditor-terminal",
        files: &[(
            "SKILL.md",
            include_str!("../../skills/feditor-terminal/SKILL.md"),
        )],
    },
    Skill {
        name: "feditor-extend",
        files: &[
            (
                "SKILL.md",
                include_str!("../../skills/feditor-extend/SKILL.md"),
            ),
            (
                "references/macros.md",
                include_str!("../../skills/feditor-extend/references/macros.md"),
            ),
            (
                "references/preview-plugins.md",
                include_str!("../../skills/feditor-extend/references/preview-plugins.md"),
            ),
            (
                "references/syntax.md",
                include_str!("../../skills/feditor-extend/references/syntax.md"),
            ),
            (
                "references/themes.md",
                include_str!("../../skills/feditor-extend/references/themes.md"),
            ),
            (
                "references/project-commands.md",
                include_str!("../../skills/feditor-extend/references/project-commands.md"),
            ),
            (
                "examples/macros/uppercase.js",
                include_str!("../../skills/feditor-extend/examples/macros/uppercase.js"),
            ),
            (
                "examples/macros/line-numbers.js",
                include_str!("../../skills/feditor-extend/examples/macros/line-numbers.js"),
            ),
            (
                "examples/previews/log-table.js",
                include_str!("../../skills/feditor-extend/examples/previews/log-table.js"),
            ),
            (
                "examples/previews/ini-tree.js",
                include_str!("../../skills/feditor-extend/examples/previews/ini-tree.js"),
            ),
            (
                "examples/previews/todo-markdown.js",
                include_str!("../../skills/feditor-extend/examples/previews/todo-markdown.js"),
            ),
            (
                "examples/previews/jsonl-table.js",
                include_str!("../../skills/feditor-extend/examples/previews/jsonl-table.js"),
            ),
            (
                "examples/syntax/php.conf",
                include_str!("../../skills/feditor-extend/examples/syntax/php.conf"),
            ),
            (
                "examples/themes/midnight.conf",
                include_str!("../../skills/feditor-extend/examples/themes/midnight.conf"),
            ),
            (
                "examples/project-commands/go.toml",
                include_str!("../../skills/feditor-extend/examples/project-commands/go.toml"),
            ),
        ],
    },
];

/// 依名稱找內建的 skill。也接受省略 `feditor-` 前綴（`terminal`、`extend`）。
pub fn find(name: &str) -> Option<&'static Skill> {
    let name = name.trim();
    SKILLS
        .iter()
        .find(|s| s.name == name || s.name.strip_prefix("feditor-") == Some(name))
}

/// `feditor skill list|show …` 要印的內容。
pub fn cli_text(cmd: &crate::cli::SkillCmd) -> Result<String, String> {
    use crate::cli::SkillCmd;
    match cmd {
        SkillCmd::List => {
            let mut out = String::from("內建的 skill（feditor skill show 名稱 印出內容）：\n");
            for s in SKILLS {
                out.push_str(&format!("  {}\t{}\n", s.name, s.summary()));
            }
            Ok(out)
        }
        SkillCmd::Show { name, file } => {
            let skill = find(name).ok_or_else(|| {
                let names: Vec<_> = SKILLS.iter().map(|s| s.name).collect();
                format!("沒有叫 {name} 的 skill（可用：{}）", names.join("、"))
            })?;
            match file {
                None => Ok(skill.skill_md().to_owned()),
                Some(rel) => skill.file(rel).map(str::to_owned).ok_or_else(|| {
                    let files: Vec<_> = skill.files.iter().map(|(p, _)| *p).collect();
                    format!("{} 沒有附 {rel}（有：{}）", skill.name, files.join("、"))
                }),
            }
        }
    }
}

/// 認得的 Agent。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agent {
    pub name: &'static str,
    /// 設定資料夾的名稱（在家目錄底下）。
    dir: &'static str,
    /// 可以改設定資料夾位置的環境變數。
    env: &'static str,
}

pub const AGENTS: [Agent; 2] = [
    Agent {
        name: "Claude Code",
        dir: ".claude",
        env: "CLAUDE_CONFIG_DIR",
    },
    Agent {
        name: "Codex",
        dir: ".codex",
        env: "CODEX_HOME",
    },
];

impl Agent {
    /// 設定資料夾（`~/.claude`、`~/.codex`，或環境變數指定的位置）。
    pub fn config_dir(&self) -> Option<PathBuf> {
        self.config_dir_in(home_dir().as_deref())
    }

    fn config_dir_in(&self, home: Option<&Path>) -> Option<PathBuf> {
        if let Some(custom) = std::env::var_os(self.env).filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(custom));
        }
        Some(home?.join(self.dir))
    }

    /// 放 skill 的資料夾（不一定存在）。
    pub fn skills_dir(&self) -> Option<PathBuf> {
        self.config_dir().map(|d| d.join("skills"))
    }

    /// 這台電腦上有沒有這個 Agent（設定資料夾存在就算）。
    pub fn detected(&self) -> bool {
        self.config_dir().is_some_and(|d| d.is_dir())
    }
}

/// 使用者的家目錄。
pub fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// 安裝狀態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 沒裝。
    Missing,
    /// 已經裝了，而且全部檔案都是這一版的內容。
    Current,
    /// 裝了，但有檔案缺少或內容不同（舊版或使用者改過）；再按安裝會更新。
    Outdated,
    /// 同名的 `SKILL.md` 不是 FEditor 的 skill；不覆蓋、不移除。
    Foreign,
}

/// `skills_dir` 底下 skill 的 `SKILL.md`。
pub fn skill_file(skill: &Skill, skills_dir: &Path) -> PathBuf {
    skills_dir.join(skill.name).join("SKILL.md")
}

/// skill 的資料夾。
pub fn skill_dir(skill: &Skill, skills_dir: &Path) -> PathBuf {
    skills_dir.join(skill.name)
}

fn is_ours(skill: &Skill, text: &str) -> bool {
    text.lines()
        .take(6)
        .any(|l| l.trim() == format!("name: {}", skill.name))
}

fn same(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
}

/// 檔案在磁碟上的位置（`rel` 是 `/` 分隔的內建路徑）。
fn on_disk(skill: &Skill, skills_dir: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(skill_dir(skill, skills_dir), |p, part| p.join(part))
}

pub fn state(skill: &Skill, skills_dir: &Path) -> State {
    let md = skill_file(skill, skills_dir);
    let Ok(text) = std::fs::read_to_string(&md) else {
        // 讀不到：沒有檔案就是沒裝；有檔案但讀不了（不是文字等）當成別人的
        return if md.exists() { State::Foreign } else { State::Missing };
    };
    if !is_ours(skill, &text) {
        return State::Foreign;
    }
    let all_current = skill.files.iter().all(|(rel, content)| {
        std::fs::read_to_string(on_disk(skill, skills_dir, rel)).is_ok_and(|t| same(&t, content))
    });
    if all_current { State::Current } else { State::Outdated }
}

/// 各個 AI 程式助理裡「已安裝但過期」的 skill：（`SKILLS` 的索引，`AGENTS` 的索引）。給「全部更新」用。
pub fn outdated() -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (si, skill) in SKILLS.iter().enumerate() {
        for (ai, agent) in AGENTS.iter().enumerate() {
            if agent.skills_dir().is_some_and(|d| state(skill, &d) == State::Outdated) {
                found.push((si, ai));
            }
        }
    }
    found
}

/// 安裝（或更新）到 `skills_dir`，回傳 `SKILL.md` 的位置。
pub fn install(skill: &Skill, skills_dir: &Path) -> Result<PathBuf, String> {
    if state(skill, skills_dir) == State::Foreign {
        return Err(tf!(
            "{} 已經有同名的檔案，而且不是 FEditor 的 skill，沒有覆蓋",
            skill_file(skill, skills_dir).display()
        ));
    }
    for (rel, content) in skill.files {
        let file = on_disk(skill, skills_dir, rel);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&file, content).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(skill_file(skill, skills_dir))
}

/// 從 `skills_dir` 移除：只刪我們寫的檔案，資料夾空了才一併刪掉（使用者自己加的檔案留著）。沒裝回傳 `Ok(false)`。
pub fn remove(skill: &Skill, skills_dir: &Path) -> Result<bool, String> {
    match state(skill, skills_dir) {
        State::Missing => return Ok(false),
        State::Foreign => {
            return Err(tf!(
                "{} 不是 FEditor 的 skill，沒有移除",
                skill_file(skill, skills_dir).display()
            ));
        }
        State::Current | State::Outdated => {}
    }
    for (rel, _) in skill.files {
        let file = on_disk(skill, skills_dir, rel);
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", file.display())),
        }
        // 由內往外刪空資料夾；`remove_dir` 只刪空的，還有別的檔案就留著
        let mut dir = file.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d == skills_dir || std::fs::remove_dir(&d).is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version_of(md: &str) -> String {
        md.lines()
            .take(10)
            .find_map(|l| l.trim().strip_prefix("version:"))
            .map(|v| v.trim().trim_matches('"').to_owned())
            .expect("SKILL.md 檔頭要有 metadata.version")
    }

    /// 可以比較先後的版本：測試版（`0.34.0-beta.1`）排在同號的正式版之前。
    fn parts(v: &str) -> (Vec<u32>, bool, String) {
        let (numbers, pre) = v.split_once('-').unwrap_or((v, ""));
        let numbers = numbers.split('.').map(|n| n.parse().unwrap()).collect();
        (numbers, pre.is_empty(), pre.to_owned())
    }

    fn terminal() -> &'static Skill {
        find("feditor-terminal").unwrap()
    }

    fn extend() -> &'static Skill {
        find("feditor-extend").unwrap()
    }

    #[test]
    fn every_skill_declares_its_name_and_a_version_never_older_than_the_program() {
        for s in SKILLS {
            let md = s.skill_md();
            assert_eq!(s.files[0].0, "SKILL.md", "{}", s.name);
            assert!(is_ours(s, md), "{} 的 SKILL.md 檔頭 name 不對", s.name);
            let v = version_of(md);
            // 發布時程式版本號會變，skill 的版本跟著改（沒改這個測試就失敗），助理才看得出自己讀到的是舊的
            assert!(
                parts(&v) >= parts(env!("CARGO_PKG_VERSION")),
                "{} 的 metadata.version（{v}）比程式（{}）舊，發布前要一起更新",
                s.name,
                env!("CARGO_PKG_VERSION")
            );
            // 內文也寫了同一個版本號（助理讀內文時看得到）
            assert!(
                md.contains(&format!("This skill is version {v}")),
                "{} 內文的版本號要和檔頭一致",
                s.name
            );
        }
    }

    #[test]
    fn bundled_file_paths_are_safe_and_unique() {
        for s in SKILLS {
            let mut seen = std::collections::HashSet::new();
            for (rel, content) in s.files {
                assert!(seen.insert(*rel), "{} 重複的檔案 {rel}", s.name);
                assert!(!content.is_empty(), "{rel} 是空的");
                let ok = *rel == "SKILL.md"
                    || rel.starts_with("references/")
                    || rel.starts_with("examples/");
                assert!(ok, "{} 的 {rel} 不在 references/ 或 examples/ 底下", s.name);
                assert!(
                    !rel.contains("..") && !rel.contains('\\') && !rel.starts_with('/') && !rel.contains(':'),
                    "不安全的路徑 {rel}"
                );
            }
        }
    }

    #[test]
    fn find_accepts_the_full_name_or_the_short_one() {
        assert_eq!(find("feditor-terminal").map(|s| s.name), Some("feditor-terminal"));
        assert_eq!(find("terminal").map(|s| s.name), Some("feditor-terminal"));
        assert_eq!(find(" extend ").map(|s| s.name), Some("feditor-extend"));
        assert!(find("nope").is_none() && find("").is_none() && find("feditor-").is_none());
        assert_eq!(extend().file("references\\macros.md"), extend().file("references/macros.md"));
        assert!(extend().file("references/macros.md").is_some());
        assert!(extend().file("../SKILL.md").is_none());
    }

    #[test]
    fn the_cli_lists_skills_and_shows_one_or_one_of_its_files() {
        use crate::cli::SkillCmd;
        let list = cli_text(&SkillCmd::List).unwrap();
        for s in SKILLS {
            assert!(list.contains(s.name) && list.contains(s.summary()), "{}", s.name);
        }
        let show = |name: &str, file: Option<&str>| {
            cli_text(&SkillCmd::Show { name: name.into(), file: file.map(str::to_owned) })
        };
        assert_eq!(show("extend", None).unwrap(), extend().skill_md());
        assert_eq!(show("feditor-terminal", None).unwrap(), terminal().skill_md());
        assert_eq!(
            show("extend", Some("references/macros.md")).unwrap(),
            extend().file("references/macros.md").unwrap()
        );
        // 找不到時列出有哪些，助理才知道怎麼改
        let e = show("nope", None).unwrap_err();
        assert!(e.contains("feditor-terminal") && e.contains("feditor-extend"), "{e}");
        let e = show("extend", Some("../SKILL.md")).unwrap_err();
        assert!(e.contains("references/macros.md"), "{e}");
        // 只有一個檔案的 skill 沒有附屬檔案
        assert!(show("terminal", Some("references/x.md")).is_err());
    }

    #[test]
    fn the_terminal_skill_mentions_every_subcommand() {
        for word in ["terminal list", "terminal new", "terminal send", "terminal name", "id:7", "--paste"] {
            assert!(terminal().skill_md().contains(word), "SKILL.md 沒提到 {word}");
        }
    }

    /// SKILL.md 裡連到的 references／examples 檔案都要真的附在 skill 裡。
    #[test]
    fn links_inside_the_extend_skill_point_at_bundled_files() {
        let md = extend().skill_md();
        let mut n = 0;
        for part in md.split("](").skip(1) {
            let target = part.split(')').next().unwrap();
            if target.starts_with("http") {
                continue;
            }
            n += 1;
            assert!(extend().file(target).is_some(), "SKILL.md 連到沒附的檔案：{target}");
        }
        assert!(n >= 8, "連結數量不對：{n}");
    }

    /// 附的範例要和 `examples/` 一致，發布時才不會悄悄過期。
    #[test]
    fn the_extend_examples_match_the_examples_folder() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let norm = |p: PathBuf| std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
        let mut n = 0;
        for (rel, content) in extend().files {
            let Some(name) = rel.strip_prefix("examples/") else { continue };
            n += 1;
            assert_eq!(
                norm(root.join("examples").join(name)),
                content.replace("\r\n", "\n"),
                "skills/feditor-extend/{rel} 和 examples/{name} 不一致，請重新複製"
            );
        }
        assert_eq!(n, 9);
    }

    /// 參考文件裡的語法檔範例要能被 FEditor 自己的解析器載入。
    #[test]
    fn the_syntax_example_in_the_extend_skill_loads() {
        let md = extend().file("references/syntax.md").unwrap().replace("\r\n", "\n");
        let after = md.split("## Example").nth(1).expect("syntax.md 要有 Example 一節");
        let conf = after.split("```").nth(1).expect("Example 一節要有程式碼區塊");
        let (exts, _lang) = crate::syntax::parse_language(conf).expect("範例語法檔要能解析");
        assert_eq!(exts, ["lua"]);
    }

    /// 參考文件裡的專案命令規則範例要能被 FEditor 自己的解析器載入。
    #[test]
    fn the_project_command_example_in_the_extend_skill_loads() {
        let md = extend().file("references/project-commands.md").unwrap().replace("\r\n", "\n");
        let after = md.split("## Example").nth(1).expect("project-commands.md 要有 Example 一節");
        let block = after.split("```").nth(1).expect("Example 一節要有程式碼區塊");
        let toml = block.strip_prefix("toml\n").expect("範例要標成 toml");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("go.toml"), toml).unwrap();
        let (rules, messages) = crate::project_rules::Rules::load(Some(dir.path()));
        assert!(messages.is_empty(), "{messages:?}");
        assert!(rules.supports("Go"));
    }

    #[test]
    fn install_update_and_remove_round_trip_for_every_skill() {
        for skill in SKILLS {
            let dir = tempfile::tempdir().unwrap();
            let skills = dir.path().join("skills");
            assert_eq!(state(skill, &skills), State::Missing);
            assert_eq!(remove(skill, &skills), Ok(false));

            let file = install(skill, &skills).unwrap();
            assert_eq!(file, skill_file(skill, &skills));
            assert_eq!(state(skill, &skills), State::Current);
            for (rel, _) in skill.files {
                assert!(on_disk(skill, &skills, rel).is_file(), "{rel}");
            }

            // 只有 SKILL.md 舊了，或附的檔案被刪了，都算過期；再安裝就補齊
            std::fs::write(&file, format!("---\nname: {}\n---\nold", skill.name)).unwrap();
            assert_eq!(state(skill, &skills), State::Outdated);
            install(skill, &skills).unwrap();
            assert_eq!(state(skill, &skills), State::Current);
            if let Some((rel, _)) = skill.files.get(1) {
                std::fs::remove_file(on_disk(skill, &skills, rel)).unwrap();
                assert_eq!(state(skill, &skills), State::Outdated, "附的檔案缺了");
                install(skill, &skills).unwrap();
                assert_eq!(state(skill, &skills), State::Current);
            }

            assert_eq!(remove(skill, &skills), Ok(true));
            assert_eq!(state(skill, &skills), State::Missing);
            assert!(!skill_dir(skill, &skills).exists(), "{}：空資料夾要一起刪", skill.name);
            assert!(skills.is_dir(), "上層的 skills 資料夾不動");
        }
    }

    #[test]
    fn someone_elses_file_is_never_overwritten_or_removed() {
        for skill in SKILLS {
            let dir = tempfile::tempdir().unwrap();
            let skills = dir.path().to_path_buf();
            let file = skill_file(skill, &skills);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "mine").unwrap();
            assert_eq!(state(skill, &skills), State::Foreign);
            assert!(install(skill, &skills).is_err());
            assert!(remove(skill, &skills).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
            // 沒有寫進任何附屬檔案
            assert_eq!(std::fs::read_dir(skill_dir(skill, &skills)).unwrap().count(), 1);
        }
    }

    #[test]
    fn removing_keeps_files_the_user_added() {
        let dir = tempfile::tempdir().unwrap();
        let skill = extend();
        install(skill, dir.path()).unwrap();
        let extra = skill_dir(skill, dir.path()).join("notes.txt");
        let extra_deep = skill_dir(skill, dir.path()).join("examples").join("macros").join("mine.js");
        std::fs::write(&extra, "x").unwrap();
        std::fs::write(&extra_deep, "x").unwrap();
        assert_eq!(remove(skill, dir.path()), Ok(true));
        assert!(extra.exists() && extra_deep.exists(), "自己加的檔案留著");
        assert!(!skill_file(skill, dir.path()).exists());
        assert!(
            !skill_dir(skill, dir.path()).join("references").exists(),
            "空的子資料夾刪掉"
        );
    }

    #[test]
    fn line_endings_do_not_make_a_skill_look_outdated() {
        for skill in SKILLS {
            let dir = tempfile::tempdir().unwrap();
            install(skill, dir.path()).unwrap();
            for (rel, content) in skill.files {
                // 檢出時內容可能已經是 CRLF（Windows 的 autocrlf），先正規化再轉，才不會變成 \r\r\n
                let crlf = content.replace("\r\n", "\n").replace('\n', "\r\n");
                std::fs::write(on_disk(skill, dir.path(), rel), crlf).unwrap();
            }
            assert_eq!(state(skill, dir.path()), State::Current, "{}", skill.name);
        }
    }

    #[test]
    fn agents_live_under_the_home_folder_unless_an_environment_variable_says_otherwise() {
        let home = Path::new("/home/me");
        let claude = AGENTS[0];
        let codex = AGENTS[1];
        // 測試環境沒設這兩個變數時才驗預設位置
        if std::env::var_os(claude.env).is_none() {
            assert_eq!(claude.config_dir_in(Some(home)), Some(home.join(".claude")));
        }
        if std::env::var_os(codex.env).is_none() {
            assert_eq!(codex.config_dir_in(Some(home)), Some(home.join(".codex")));
        }
        assert_eq!(claude.config_dir_in(None).is_some(), std::env::var_os(claude.env).is_some());
    }
}