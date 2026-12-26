//! 設定面板「範例」頁：把隨 FEditor 發布的範例（巨集、預覽外掛、語法檔、配色檔、專案命令規則）放進設定資料夾。
//!
//! 範例的內容和 `feditor-extend` skill 附的是同一份（都編進執行檔，見 `agent_skill`），測試會確認它和 `examples/` 一致。
//!
//! 只新增、不覆蓋：已經有同名的檔案，或別的檔案已經做同一件事（同一種語言、同名的配色、處理同樣副檔名的外掛…）就略過。

use crate::ext_install::{self, Existing, Kind};
use feditor_core::i18n::t;
use feditor_core::tf;
use std::path::{Path, PathBuf};

/// 一個範例檔。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Example {
    pub kind: Kind,
    /// 檔名（含副檔名），也是安裝後的檔名。
    pub file: &'static str,
    pub content: &'static str,
}

impl Example {
    /// 一句話說明，依介面語言翻譯。
    pub fn about(&self) -> &'static str {
        match self.file {
            "uppercase.js" => t("把全文轉成大寫"),
            "line-numbers.js" => t("在每一行開頭加上行號"),
            "log-table.js" => t("記錄檔（.log）顯示成表格"),
            "ini-tree.js" => t("INI 設定檔（.ini、.cfg、.conf）顯示成樹"),
            "jsonl-table.js" => t("JSON Lines（.jsonl、.ndjson）顯示成表格"),
            "todo-markdown.js" => t("待辦清單（.todo）顯示成勾選清單"),
            "php.conf" => t("PHP 的語法上色"),
            "midnight.conf" => t("深色配色 Midnight"),
            "go.toml" => t("Go 專案的執行、測試、建置命令"),
            _ => "",
        }
    }
}

/// 一個範例，以及它會不會被略過。
#[derive(Clone, Debug)]
pub struct Entry {
    pub example: Example,
    /// 略過的原因；`None` 表示會套用。
    pub skip: Option<String>,
}

/// 種類對應的資料夾；測試換成暫存資料夾。
pub type DirOf<'a> = &'a dyn Fn(Kind) -> Option<PathBuf>;

/// 全部的範例，依種類排列。
pub fn examples() -> Vec<Example> {
    let files = crate::agent_skill::find("feditor-extend").map_or(&[][..], |s| s.files);
    let mut out: Vec<Example> = files
        .iter()
        .filter_map(|(path, content)| {
            let (folder, file) = path.strip_prefix("examples/")?.split_once('/')?;
            let kind = match folder {
                "macros" => Kind::Macro,
                "previews" => Kind::Preview,
                "syntax" => Kind::Syntax,
                "themes" => Kind::Theme,
                "project-commands" => Kind::Project,
                _ => return None,
            };
            Some(Example {
                kind,
                file,
                content,
            })
        })
        .collect();
    out.sort_by_key(|e| e.kind.index());
    out
}

/// 每個範例現在會套用還是略過（只讀檔案）。
pub fn check(dir_of: DirOf<'_>) -> Vec<Entry> {
    examples()
        .into_iter()
        .map(|example| Entry {
            skip: skip_reason(&example, dir_of(example.kind).as_deref()),
            example,
        })
        .collect()
}

/// 套用所有不會被略過的範例。回傳寫好的檔案，以及失敗的訊息。
pub fn apply(dir_of: DirOf<'_>) -> (Vec<(Kind, PathBuf)>, Vec<String>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for Entry { example, .. } in check(dir_of).into_iter().filter(|e| e.skip.is_none()) {
        let Some(dir) = dir_of(example.kind) else {
            continue;
        };
        let written = ext_install::plan(example.kind, example.file, example.content, &dir)
            .and_then(|plan| match plan.existing {
                Existing::None => ext_install::write(&plan).map(Some),
                // 檢查之後才冒出來的同名檔案：不覆蓋
                Existing::Same | Existing::Different => Ok(None),
            });
        match written {
            Ok(Some(path)) => done.push((example.kind, path)),
            Ok(None) => {}
            Err(e) => failed.push(format!("{}: {e}", example.file)),
        }
    }
    (done, failed)
}

fn skip_reason(example: &Example, dir: Option<&Path>) -> Option<String> {
    let Some(dir) = dir else {
        return Some(t("找不到使用者的設定資料夾").to_owned());
    };
    // 同名的東西（包括資料夾與連結）
    if std::fs::symlink_metadata(dir.join(example.file)).is_ok() {
        return Some(tf!("已經有 {}", example.file));
    }
    let suffix = format!(".{}", example.kind.ext());
    for stem in ext_install::list(example.kind, dir) {
        let file = format!("{stem}{suffix}");
        let same_name = file.eq_ignore_ascii_case(example.file);
        let same_job = || {
            std::fs::read(dir.join(&file))
                .is_ok_and(|b| does_the_same(example, &String::from_utf8_lossy(&b)))
        };
        if same_name || same_job() {
            return Some(tf!("已經有 {}", file));
        }
    }
    None
}

/// 使用者的檔案是不是已經做了範例做的事。
fn does_the_same(example: &Example, theirs: &str) -> bool {
    let ours = example.content;
    let same_name = || {
        conf_values(ours, "name")
            .iter()
            .any(|n| conf_values(theirs, "name").contains(n))
    };
    match example.kind {
        Kind::Macro => ours.replace("\r\n", "\n") == theirs.replace("\r\n", "\n"),
        Kind::Preview => {
            let extensions = |text: &str| {
                crate::preview::parse_plugin(example.file, text)
                    .map(|p| p.extensions)
                    .unwrap_or_default()
            };
            let theirs = extensions(theirs);
            extensions(ours).iter().any(|e| theirs.contains(e))
        }
        Kind::Syntax => {
            let theirs = conf_values(theirs, "extensions");
            same_name()
                || conf_values(ours, "extensions")
                    .iter()
                    .any(|e| theirs.contains(e))
        }
        Kind::Theme => same_name(),
        Kind::Project => crate::project_rules::overlaps(ours, theirs),
    }
}

/// `key = a, b` 的值：小寫、去掉開頭的點。
fn conf_values(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim() == key)
        .flat_map(|(_, v)| v.split(','))
        .map(|v| v.trim().trim_start_matches('.').to_lowercase())
        .filter(|v| !v.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(root: &Path) -> impl Fn(Kind) -> Option<PathBuf> + '_ {
        |kind| Some(root.join(kind.word()))
    }

    fn put(root: &Path, kind: Kind, file: &str, text: &str) {
        std::fs::create_dir_all(root.join(kind.word())).unwrap();
        std::fs::write(root.join(kind.word()).join(file), text).unwrap();
    }

    fn skipped(root: &Path) -> Vec<(&'static str, String)> {
        check(&folders(root))
            .into_iter()
            .filter_map(|e| Some((e.example.file, e.skip?)))
            .collect()
    }

    #[test]
    fn every_kind_has_an_example_and_every_example_is_described() {
        let all = examples();
        for kind in Kind::ALL {
            assert!(all.iter().any(|e| e.kind == kind), "{kind:?}");
        }
        for e in &all {
            assert!(!e.about().is_empty(), "{} 沒有說明", e.file);
        }
    }

    #[test]
    fn applying_writes_every_example_once_and_then_there_is_nothing_left() {
        let root = tempfile::tempdir().unwrap();
        assert!(
            skipped(root.path()).is_empty(),
            "空的設定資料夾：全部都會套用"
        );
        let (done, failed) = apply(&folders(root.path()));
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(done.len(), examples().len());
        for e in examples() {
            let path = root.path().join(e.kind.word()).join(e.file);
            assert_eq!(std::fs::read_to_string(path).unwrap(), e.content);
        }
        assert_eq!(skipped(root.path()).len(), examples().len());
        assert!(apply(&folders(root.path())).0.is_empty());
    }

    #[test]
    fn files_that_already_do_the_same_are_skipped_and_never_changed() {
        let root = tempfile::tempdir().unwrap();
        let go = "[[project]]\nlanguages = [\"go\"]\nmanifest = [\"go.mod\"]\ntool = \"go\"\n[[project.command]]\nargs = [\"vet\"]\n";
        let mine = [
            (Kind::Macro, "uppercase.js", "// 我自己的\n", "uppercase.js"),
            (
                Kind::Preview,
                "my-log.js",
                "// @extensions .LOG\n// @output text\n",
                "log-table.js",
            ),
            (
                Kind::Syntax,
                "web.conf",
                "name = Web\nextensions = html5, .phtml\n",
                "php.conf",
            ),
            (
                Kind::Theme,
                "dark.conf",
                "name = midnight\nmode = dark\n",
                "midnight.conf",
            ),
            (Kind::Project, "golang.toml", go, "go.toml"),
        ];
        for (kind, file, text, _) in mine {
            put(root.path(), kind, file, text);
        }
        let found = skipped(root.path());
        assert_eq!(found.len(), mine.len(), "{found:?}");
        for (_, file, _, example) in mine {
            assert!(
                found
                    .iter()
                    .any(|(e, why)| *e == example && why.contains(file)),
                "{example}：{found:?}"
            );
        }
        let (done, _) = apply(&folders(root.path()));
        assert_eq!(done.len(), examples().len() - mine.len());
        for (kind, file, text, _) in mine {
            let path = root.path().join(kind.word()).join(file);
            assert_eq!(std::fs::read_to_string(path).unwrap(), text);
        }
        assert!(!root.path().join("syntax").join("php.conf").exists());
    }

    #[test]
    fn unrelated_or_broken_files_do_not_block_an_example() {
        let root = tempfile::tempdir().unwrap();
        put(root.path(), Kind::Macro, "mine.js", "editor.text();\n");
        put(root.path(), Kind::Preview, "x.js", "壞掉的外掛");
        put(
            root.path(),
            Kind::Syntax,
            "lua.conf",
            "name = Lua\nextensions = lua\n",
        );
        put(root.path(), Kind::Theme, "t.conf", "name = Mine\n");
        put(root.path(), Kind::Project, "bad.toml", "[[project]\n");
        put(
            root.path(),
            Kind::Project,
            "other.toml",
            "[[project]]\nlanguages = [\"Go\"]\nmanifest = [\"Makefile\"]\ntool = \"make\"\n[[project.command]]\nargs = []\n",
        );
        assert!(skipped(root.path()).is_empty());
        // 找不到設定資料夾：全部略過，不會寫到別的地方
        assert!(check(&|_| None).iter().all(|e| e.skip.is_some()));
        assert!(apply(&|_| None).0.is_empty());
    }
}
