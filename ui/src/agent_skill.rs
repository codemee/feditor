//! 把「操作 FEditor 終端機」的 Agent skill（`skills/feditor-terminal/SKILL.md`）安裝到 AI 程式助理，或移除。
//!
//! Skill 是一個資料夾，裡面一份 `SKILL.md`：Claude Code 放在 `~/.claude/skills/`、Codex 放在 `~/.codex/skills/`
//! （各自可以用環境變數 `CLAUDE_CONFIG_DIR`、`CODEX_HOME` 改位置）。也可以裝到使用者指定的資料夾，
//! 例如專案裡的 `.claude/skills`。
//!
//! 安全：只動 `feditor-terminal/SKILL.md` 這一份、而且內容帶著 `name: feditor-terminal` 的檔案；
//! 同名但不是我們的東西不覆蓋也不刪除。

use feditor_core::tf;
use std::path::{Path, PathBuf};

/// Skill 的名稱，也是安裝時的資料夾名稱。
pub const SKILL_NAME: &str = "feditor-terminal";

/// 內建的 SKILL.md。
pub const SKILL_MD: &str = include_str!("../../skills/feditor-terminal/SKILL.md");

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
    /// 已經裝了，而且是這一版的內容。
    Current,
    /// 裝了，但內容不同（舊版或使用者改過）；再按安裝會更新。
    Outdated,
    /// 同名的檔案不是 FEditor 的 skill；不覆蓋、不移除。
    Foreign,
}

/// `skills_dir` 底下 skill 的檔案。
pub fn skill_file(skills_dir: &Path) -> PathBuf {
    skills_dir.join(SKILL_NAME).join("SKILL.md")
}

fn is_ours(text: &str) -> bool {
    text.lines()
        .take(6)
        .any(|l| l.trim() == format!("name: {SKILL_NAME}"))
}

pub fn state(skills_dir: &Path) -> State {
    let Ok(text) = std::fs::read_to_string(skill_file(skills_dir)) else {
        // 讀不到：沒有檔案就是沒裝；有檔案但讀不了（不是文字等）當成別人的
        return if skill_file(skills_dir).exists() {
            State::Foreign
        } else {
            State::Missing
        };
    };
    if !is_ours(&text) {
        State::Foreign
    } else if text.replace("\r\n", "\n") == SKILL_MD.replace("\r\n", "\n") {
        State::Current
    } else {
        State::Outdated
    }
}

/// 安裝（或更新）到 `skills_dir`，回傳寫入的檔案。
pub fn install(skills_dir: &Path) -> Result<PathBuf, String> {
    if state(skills_dir) == State::Foreign {
        return Err(tf!(
            "{} 已經有同名的檔案，而且不是 FEditor 的 skill，沒有覆蓋",
            skill_file(skills_dir).display()
        ));
    }
    let file = skill_file(skills_dir);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&file, SKILL_MD).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
}

/// 從 `skills_dir` 移除；資料夾空了就一併刪掉。沒裝回傳 `Ok(false)`。
pub fn remove(skills_dir: &Path) -> Result<bool, String> {
    match state(skills_dir) {
        State::Missing => return Ok(false),
        State::Foreign => {
            return Err(tf!(
                "{} 不是 FEditor 的 skill，沒有移除",
                skill_file(skills_dir).display()
            ));
        }
        State::Current | State::Outdated => {}
    }
    let file = skill_file(skills_dir);
    std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    if let Some(dir) = file.parent() {
        // 還有別的檔案就留著；`remove_dir` 只刪空資料夾
        let _ = std::fs::remove_dir(dir);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SKILL.md 檔頭 `metadata:` 底下的 `version: "x.y.z"`。
    fn skill_version() -> String {
        SKILL_MD
            .lines()
            .take(10)
            .find_map(|l| l.trim().strip_prefix("version:"))
            .map(|v| v.trim().trim_matches('"').to_owned())
            .expect("SKILL.md 檔頭要有 metadata.version")
    }

    fn parts(v: &str) -> Vec<u32> {
        v.split('.').map(|n| n.parse().unwrap()).collect()
    }

    #[test]
    fn the_skill_version_is_declared_and_never_older_than_the_program() {
        let v = skill_version();
        // 發布時程式版本號會變，skill 的版本跟著改（沒改這個測試就失敗），助理才看得出自己讀到的是舊的
        assert!(
            parts(&v) >= parts(env!("CARGO_PKG_VERSION")),
            "SKILL.md 的 metadata.version（{v}）比程式（{}）舊，發布前要一起更新",
            env!("CARGO_PKG_VERSION")
        );
        // 內文也寫了同一個版本號（助理讀內文時看得到）
        assert!(SKILL_MD.contains(&format!("This skill is version {v}")), "內文的版本號要和檔頭一致");
    }

    #[test]
    fn the_bundled_skill_has_the_right_name_and_mentions_every_subcommand() {
        assert!(is_ours(SKILL_MD));
        for word in ["terminal list", "terminal new", "terminal send", "terminal name", "id:7", "--paste"] {
            assert!(SKILL_MD.contains(word), "SKILL.md 沒提到 {word}");
        }
    }

    #[test]
    fn install_update_and_remove_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let skills = dir.path().join("skills");
        assert_eq!(state(&skills), State::Missing);
        assert_eq!(remove(&skills), Ok(false));

        let file = install(&skills).unwrap();
        assert_eq!(file, skill_file(&skills));
        assert_eq!(state(&skills), State::Current);

        std::fs::write(&file, format!("---\nname: {SKILL_NAME}\n---\nold")).unwrap();
        assert_eq!(state(&skills), State::Outdated);
        install(&skills).unwrap();
        assert_eq!(state(&skills), State::Current);

        assert_eq!(remove(&skills), Ok(true));
        assert_eq!(state(&skills), State::Missing);
        assert!(!skills.join(SKILL_NAME).exists(), "空資料夾要一起刪");
        assert!(skills.is_dir(), "上層的 skills 資料夾不動");
    }

    #[test]
    fn someone_elses_file_is_never_overwritten_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let skills = dir.path().to_path_buf();
        let file = skill_file(&skills);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "mine").unwrap();
        assert_eq!(state(&skills), State::Foreign);
        assert!(install(&skills).is_err());
        assert!(remove(&skills).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
    }

    #[test]
    fn removing_keeps_other_files_in_the_skill_folder() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path()).unwrap();
        let extra = dir.path().join(SKILL_NAME).join("notes.txt");
        std::fs::write(&extra, "x").unwrap();
        assert_eq!(remove(dir.path()), Ok(true));
        assert!(extra.exists());
    }

    #[test]
    fn line_endings_do_not_make_the_skill_look_outdated() {
        let dir = tempfile::tempdir().unwrap();
        let file = install(dir.path()).unwrap();
        // 檢出時 SKILL_MD 可能已經是 CRLF（Windows 的 autocrlf），先正規化再轉，才不會變成 \r\r\n
        std::fs::write(&file, SKILL_MD.replace("\r\n", "\n").replace('\n', "\r\n")).unwrap();
        assert_eq!(state(dir.path()), State::Current);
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
