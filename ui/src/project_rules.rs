//! 專案命令的規則檔：用 TOML 宣告「哪種語言的檔案、往上找哪一種專案設定檔、從裡面列出哪些命令、需要哪個工具」。
//!
//! 內建的規則在 `ui/project_commands/*.toml`（編譯進程式），使用者自己的放在設定資料夾下的 `project-commands`；
//! 兩者格式完全相同，使用者的檔名和內建的一樣時整份取代內建的。格式說明見 `docs/project-commands.md`。
//!
//! 這裡只負責讀規則、讀專案設定檔、產生命令的描述（[`Finding`]）；**不執行任何東西**，工具偵測在 `project_cmd`。
//! 規則只從內建與設定資料夾來，不讀專案資料夾裡的規則檔：打開別人的專案不會因此改變探測的行為。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use feditor_core::i18n::t;
use feditor_core::tf;
use serde::Deserialize;
use serde_json::Value;

/// 設定檔（與規則檔）大小上限：超過就略過，不讓巨大的檔案拖慢搜尋。
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
/// 一份清單（`each` 展開的對象）最多幾項；選單另外有自己的顯示上限。
const MAX_ITEMS: usize = 200;
/// 用萬用字元找檔案時，一個資料夾最多看幾個項目。
const MAX_DIR_ENTRIES: usize = 2000;
/// 說明文字（例如 npm 腳本的內容）最多幾個字。
const MAX_DETAIL_CHARS: usize = 300;

const BUILTIN: [(&str, &str); 5] = [
    ("cargo", include_str!("../project_commands/cargo.toml")),
    ("uv", include_str!("../project_commands/uv.toml")),
    ("poetry", include_str!("../project_commands/poetry.toml")),
    (
        "python-venv",
        include_str!("../project_commands/python-venv.toml"),
    ),
    ("npm", include_str!("../project_commands/npm.toml")),
];

/// 使用者自己的規則檔的資料夾：設定資料夾下的 `project-commands`。
pub fn rules_dir() -> Option<PathBuf> {
    crate::settings::Settings::default_path()
        .and_then(|p| p.parent().map(|d| d.join("project-commands")))
}

// ───────────────────────────── 檔案格式 ─────────────────────────────

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    /// `false`：這份規則不用（放一份同名的檔案就能關掉內建的）。
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    tools: BTreeMap<String, ToolDef>,
    #[serde(default)]
    project: Vec<Project>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolDef {
    /// `PATH` 找不到時另外試的資料夾；`~/` 開頭的是家目錄底下。
    #[serde(default)]
    dirs: Vec<String>,
    #[serde(default)]
    hint_windows: String,
    #[serde(default)]
    hint_unix: String,
    /// 確認工具能執行時用的參數，沒寫就是 `--version`。
    version_args: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Cwd {
    /// 專案設定檔所在的資料夾。
    #[default]
    Root,
    /// 目前檔案所在的資料夾。
    File,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    languages: Vec<String>,
    /// 往上找的設定檔，最近的一層優先；同一層有好幾個時取寫在前面的。空的表示不需要設定檔（用檔案所在的資料夾）。
    #[serde(default)]
    manifest: Vec<String>,
    /// 選單標題與說明文字裡的來源名稱；沒寫就是設定檔的檔名。
    label: Option<String>,
    /// 任一項成立才用這個專案（空的表示不用檢查）。
    #[serde(default)]
    when: Vec<Cond>,
    tool: Option<String>,
    /// 說明文字裡一併列出的依據（存在的才列）。
    #[serde(default)]
    evidence: Vec<String>,
    /// `program` 的命令在這些資料夾裡找執行檔；`{bin}` 是虛擬環境的執行檔資料夾。
    #[serde(default)]
    program_dirs: Vec<String>,
    #[serde(default)]
    cwd: Cwd,
    /// 沒有直譯器、使用者也沒選過時，可不可以自動用這裡的命令。
    #[serde(default = "yes")]
    auto: bool,
    #[serde(default)]
    lists: BTreeMap<String, Vec<Source>>,
    command: Vec<Command>,
}

/// 條件：一項裡寫的每個檢查都要成立（且）；清單裡任一項成立就算（或）。
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cond {
    /// 專案資料夾裡有這個檔案或資料夾（可以用 `*`）。
    exists: Option<String>,
    /// 設定檔裡有這個鍵。
    key: Option<String>,
    /// 目前的檔案依序有這幾行（整行相同，忽略行尾空白）。
    file_lines: Option<Vec<String>>,
    /// 這些鍵底下的相依套件清單裡有 `name`。
    names_in: Option<Vec<String>>,
    name: Option<String>,
    /// 清單的項目數在 `min`、`max` 之間。
    list: Option<String>,
    min: Option<usize>,
    max: Option<usize>,
    not: Option<Box<Cond>>,
}

/// 清單的來源：三種寫法擇一。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    /// 這個表格的每個鍵。
    keys: Option<String>,
    /// 這個位置的字串。
    values: Option<String>,
    /// 符合的檔案，取 `{name}` 的部分。
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    when: Vec<Cond>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    /// 設定裡記住選擇用的識別；沒寫就由命令本身產生。
    id: Option<String>,
    /// 直接執行 `program_dirs` 裡的這個程式；沒寫就用專案的 `tool`。
    program: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    /// 目前的檔案符合任一個樣式才列出來。
    #[serde(default)]
    file: Vec<String>,
    /// 對這份清單的每一項各產生一個命令。
    each: Option<String>,
    #[serde(default)]
    when: Vec<Cond>,
    /// 使用者寫的額外參數前面要不要加 `--`。
    #[serde(default)]
    extra_sep: bool,
}

// ───────────────────────────── 檢查 ─────────────────────────────

/// 文字裡的 `{…}` 都要是 `allowed` 裡的。
fn check_placeholders(text: &str, allowed: &[&str]) -> Result<(), String> {
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let end = rest[start..].find('}').map(|e| start + e);
        let name = end.map(|e| &rest[start + 1..e]).unwrap_or_default();
        if !allowed.contains(&name) {
            return Err(tf!("「{}」裡有這裡不能用的代換欄位", text));
        }
        rest = &rest[end.unwrap_or(start) + 1..];
    }
    Ok(())
}

/// 工具與程式的名稱只能是單純的檔名，不能是路徑。
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

impl Cond {
    fn check(&self, lists: &BTreeMap<String, Vec<Source>>) -> Result<(), String> {
        if self.exists.is_none()
            && self.key.is_none()
            && self.file_lines.is_none()
            && self.names_in.is_none()
            && self.list.is_none()
            && self.not.is_none()
        {
            return Err(tf!("{} 的條件是空的", "when"));
        }
        if self.names_in.is_some() != self.name.is_some() {
            return Err(tf!("{} 和 {} 要一起寫", "names_in", "name"));
        }
        if self.list.is_none() && (self.min.is_some() || self.max.is_some()) {
            return Err(tf!("{} 和 {} 要一起寫", "min／max", "list"));
        }
        if let Some(list) = &self.list {
            known_list(list, lists)?;
        }
        self.not.as_ref().map_or(Ok(()), |c| c.check(lists))
    }
}

fn known_list(name: &str, lists: &BTreeMap<String, Vec<Source>>) -> Result<(), String> {
    if lists.contains_key(name) {
        Ok(())
    } else {
        Err(tf!("沒有叫「{}」的清單", name))
    }
}

impl Project {
    fn check(&self) -> Result<(), String> {
        if self.languages.is_empty() {
            return Err(tf!("{} 不能是空的", "languages"));
        }
        if self.command.is_empty() {
            return Err(tf!("{} 不能是空的", "command"));
        }
        if let Some(name) = self.manifest.iter().find(|n| !is_plain_name(n)) {
            return Err(tf!("「{}」只能是檔名，不能是路徑", name));
        }
        self.when.iter().try_for_each(|c| c.check(&self.lists))?;
        for dir in &self.program_dirs {
            check_placeholders(dir, &["bin"])?;
        }
        for source in self.lists.values().flatten() {
            let kinds = usize::from(source.keys.is_some())
                + usize::from(source.values.is_some())
                + usize::from(!source.files.is_empty());
            if kinds != 1 {
                return Err(tf!("清單的來源要寫 {} 其中一種", "keys／values／files"));
            }
            for pattern in &source.files {
                check_placeholders(pattern, &["name"])?;
                if !pattern.contains("{name}") {
                    return Err(tf!("「{}」裡沒有 name 欄位", pattern));
                }
            }
            // 清單的條件裡不能再用清單，免得互相參考
            source
                .when
                .iter()
                .try_for_each(|c| c.check(&BTreeMap::new()))?;
        }
        for command in &self.command {
            command.when.iter().try_for_each(|c| c.check(&self.lists))?;
            let mut allowed = vec!["file"];
            if let Some(each) = &command.each {
                known_list(each, &self.lists)?;
                allowed.push("item");
            }
            for pattern in &command.file {
                check_placeholders(pattern, &["name"])?;
            }
            if !command.file.is_empty() && command.file.iter().all(|p| p.contains("{name}")) {
                allowed.push("name");
            }
            for text in command.args.iter().chain(&command.id) {
                check_placeholders(text, &allowed)?;
            }
            match &command.program {
                Some(program) => {
                    check_placeholders(program, &allowed)?;
                    if self.program_dirs.is_empty() {
                        return Err(tf!("{} 和 {} 要一起寫", "program", "program_dirs"));
                    }
                }
                None if self.tool.is_none() => {
                    return Err(tf!("命令要有 {} 其中一種", "tool／program"));
                }
                None => {}
            }
        }
        if let Some(tool) = self.tool.as_ref().filter(|t| !is_plain_name(t)) {
            return Err(tf!("「{}」只能是檔名，不能是路徑", tool));
        }
        Ok(())
    }
}

fn parse(text: &str) -> Result<RuleFile, String> {
    let file: RuleFile = toml::from_str(text).map_err(|e| {
        // toml 的錯誤訊息有好幾行（附上原文）；輸出面板一則一行，只留行號與原因
        let line = e
            .span()
            .map(|s| text[..s.start.min(text.len())].matches('\n').count() + 1);
        match line {
            Some(line) => tf!("第 {} 行：{}", line, e.message()),
            None => e.message().to_owned(),
        }
    })?;
    if let Some(name) = file.tools.keys().find(|n| !is_plain_name(n)) {
        return Err(tf!("「{}」只能是檔名，不能是路徑", name));
    }
    for (i, project) in file.project.iter().enumerate() {
        project
            .check()
            .map_err(|e| tf!("第 {} 個 {}：{}", i + 1, "[[project]]", e))?;
    }
    Ok(file)
}

/// 安裝前檢查一份規則檔的內容；有錯時回傳原因。
pub fn check(text: &str) -> Result<(), String> {
    parse(text).map(|_| ())
}

/// 有沒有叫這個名稱的內建規則（使用者的同名檔案會整份取代它）。
pub fn is_builtin(stem: &str) -> bool {
    BUILTIN.iter().any(|(s, _)| s.eq_ignore_ascii_case(stem))
}

/// 規則檔會執行什麼，一行一個，安裝前給使用者看：先是偵測工具時**自動**執行的，再來是列進清單的命令。
pub fn summary(text: &str) -> Vec<String> {
    let Ok(file) = parse(text) else {
        return Vec::new();
    };
    if !file.enabled {
        return vec!["enabled = false".to_owned()];
    }
    let line = |program: &str, args: &[String]| {
        let words: Vec<&str> = std::iter::once(program)
            .chain(args.iter().map(String::as_str))
            .collect();
        printable(&words.join(" "))
    };
    let mut out = Vec::new();
    for (name, tool) in &file.tools {
        if let Some(args) = &tool.version_args {
            out.push(tf!("偵測工具時自動執行：{}", line(name, args)));
        }
    }
    for project in &file.project {
        let languages = printable(&project.languages.join(", "));
        for command in &project.command {
            let program = command.program.as_ref().or(project.tool.as_ref());
            let program = program.map(String::as_str).unwrap_or_default();
            let shown = tf!("{}：{}", languages, line(program, &command.args));
            if !out.contains(&shown) {
                out.push(shown);
            }
        }
    }
    out
}

/// 兩份規則檔是不是管同一種專案：有一段規則的語言和設定檔都重疊。看不懂的檔案不算。
pub fn overlaps(a: &str, b: &str) -> bool {
    let (Ok(a), Ok(b)) = (parse(a), parse(b)) else {
        return false;
    };
    let shares = |x: &[String], y: &[String]| {
        x.iter().any(|i| y.iter().any(|j| i.eq_ignore_ascii_case(j)))
    };
    a.project.iter().any(|p| {
        b.project.iter().any(|q| {
            shares(&p.languages, &q.languages)
                && (shares(&p.manifest, &q.manifest)
                    || p.manifest.is_empty() && q.manifest.is_empty())
        })
    })
}

// ───────────────────────────── 規則集 ─────────────────────────────

/// 命令需要的命令列工具與它的安裝提示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: String,
    /// `PATH` 找不到時另外試的資料夾；從圖形介面啟動時 `PATH` 常常不完整。`~/` 開頭的是家目錄底下。
    pub dirs: Vec<String>,
    pub hint: String,
    pub version_args: Vec<String>,
}

/// 提供者產生的命令描述：還沒綁定工具的路徑。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    /// 設定裡記住手動選擇用的穩定識別：`cargo:run`、`cargo:example:demo`、`uv:script:serve`…
    pub id: String,
    /// 選單上顯示的名稱。
    pub label: String,
    /// 直接執行的檔案（`.venv` 裡的腳本）；`None` 表示用 [`Finding::tool`] 偵測到的工具。
    pub program: Option<PathBuf>,
    pub args: Vec<String>,
    /// 使用者寫的額外參數是否要放在 `--` 後面（交給 `cargo run` 跑的程式本身）。
    pub extra_sep: bool,
    /// 命令背後實際的內容（npm 腳本寫的那一行），滑鼠停上去時顯示。
    pub detail: Option<String>,
}

/// 一段 `[[project]]` 規則在一個專案裡的發現。
#[derive(Clone, Debug)]
pub struct Finding {
    /// 來源的名稱，選單標題用（`Cargo.toml`、`PEP 723`）。
    pub source: String,
    pub cwd: PathBuf,
    /// 命令需要的工具；`None` 表示命令自己就是可以直接執行的檔案。
    pub tool: Option<ToolSpec>,
    /// 說明文字裡引用的依據，例如 `pyproject.toml, uv.lock`。
    pub evidence: String,
    pub auto: bool,
    pub commands: Vec<CommandSpec>,
}

/// 目前生效的全部規則。
#[derive(Clone, Debug)]
pub struct Rules {
    files: Vec<RuleFile>,
}

impl Default for Rules {
    fn default() -> Self {
        Rules::load(None).0
    }
}

impl Rules {
    /// 內建的規則，加上 `dir` 裡使用者的 `*.toml`（`None` 表示只用內建的）。壞掉的檔案略過，
    /// 回傳要顯示給使用者的訊息；和內建同名的檔案壞掉時，內建的照用。
    pub fn load(dir: Option<&Path>) -> (Rules, Vec<String>) {
        let mut messages = Vec::new();
        let mut files: Vec<(String, RuleFile)> = Vec::new();
        for (stem, text) in BUILTIN {
            match parse(text) {
                Ok(file) => files.push((stem.to_owned(), file)),
                Err(e) => messages.push(tf!("專案命令規則 {}：{}", stem, e)),
            }
        }
        let mut paths: Vec<PathBuf> = dir
            .and_then(|d| std::fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
            })
            .collect();
        paths.sort();
        for path in paths {
            let stem = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let parsed = read_limited(&path)
                .ok_or_else(|| t("無法讀取").to_owned())
                .and_then(|text| parse(&text));
            match parsed {
                Ok(file) => match files
                    .iter_mut()
                    .find(|(s, _)| s.eq_ignore_ascii_case(&stem))
                {
                    Some(slot) => slot.1 = file,
                    None => files.push((stem, file)),
                },
                Err(e) => messages.push(tf!("專案命令規則 {}：{}", path.display(), e)),
            }
        }
        let files = files
            .into_iter()
            .map(|(_, f)| f)
            .filter(|f| f.enabled)
            .collect();
        (Rules { files }, messages)
    }

    /// 這個語言有沒有規則。
    pub fn supports(&self, lang: &str) -> bool {
        self.projects().any(|p| p.is_for(lang))
    }

    fn projects(&self) -> impl Iterator<Item = &Project> {
        self.files.iter().flat_map(|f| &f.project)
    }

    /// 工具的定義：好幾個檔案都有時用後面的（使用者的蓋過內建的）；都沒有就只有名稱。
    pub fn tool(&self, name: &str) -> ToolSpec {
        let def = self.files.iter().rev().find_map(|f| f.tools.get(name));
        ToolSpec {
            name: name.to_owned(),
            dirs: def.map(|d| d.dirs.clone()).unwrap_or_default(),
            hint: def
                .map(|d| {
                    if cfg!(windows) {
                        d.hint_windows.clone()
                    } else {
                        d.hint_unix.clone()
                    }
                })
                .unwrap_or_default(),
            version_args: def
                .and_then(|d| d.version_args.clone())
                .unwrap_or_else(|| vec!["--version".to_owned()]),
        }
    }

    /// 開啟 `lang` 語言的 `file` 時，所有規則的發現（只讀檔案，不執行任何東西）。
    pub fn findings(&self, lang: &str, file: &Path, home: Option<&Path>) -> Vec<Finding> {
        self.projects()
            .filter(|p| p.is_for(lang))
            .filter_map(|p| {
                let mut finding = p.find(file, home)?;
                finding.tool = p.tool.as_deref().map(|t| self.tool(t));
                Some(finding)
            })
            .collect()
    }
}

// ───────────────────────────── 套用規則 ─────────────────────────────

/// 從 `start` 往上找 `names` 裡的檔案：走到有 `.git` 的那一層、家目錄、或磁碟根目錄就停（和直譯器搜尋一樣，
/// 不會去用別的專案的設定）。
fn find_up(start: &Path, names: &[String], home: Option<&Path>) -> Option<PathBuf> {
    for dir in start.ancestors() {
        if let Some(found) = names.iter().map(|n| dir.join(n)).find(|p| p.is_file()) {
            return Some(found);
        }
        if dir.join(".git").exists() || home.is_some_and(|h| h == dir) {
            break;
        }
    }
    None
}

fn read_limited(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_CONFIG_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// 讀設定檔的內容：TOML 與 JSON 解析成同一種資料；其他格式只當作「有這個檔案」。解析失敗回傳 `None`。
fn read_manifest(path: &Path) -> Option<Value> {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    match ext.as_str() {
        "toml" => serde_json::to_value(read_limited(path)?.parse::<toml::Table>().ok()?).ok(),
        "json" => serde_json::from_str(read_limited(path)?.trim_start_matches('\u{feff}')).ok(),
        _ => Some(Value::Null),
    }
}

/// `a.b.*.c` 這種位置指到的所有值；`*` 是每一個鍵或每一個元素。
fn lookup<'a>(doc: &'a Value, path: &str) -> Vec<&'a Value> {
    let mut current = vec![doc];
    for key in path.split('.') {
        current = current
            .into_iter()
            .flat_map(|v| -> Vec<&Value> {
                match (v, key) {
                    (Value::Object(map), "*") => map.values().collect(),
                    (Value::Array(list), "*") => list.iter().collect(),
                    (Value::Object(map), key) => map.get(key).into_iter().collect(),
                    _ => Vec::new(),
                }
            })
            .collect();
    }
    current
}

/// 相依套件的名稱：`Pytest-Cov[x]>=4; python_version…` 取前面的名稱，並照 PyPI 的規則正規化。
fn dependency_name(text: &str) -> String {
    text.trim()
        .chars()
        .take_while(|c| c.is_alphanumeric() || "-_.@/".contains(*c))
        .collect::<String>()
        .to_lowercase()
        .replace(['_', '.'], "-")
}

/// 一段路徑是否符合樣式：`*` 是任意文字，`{name}` 是至少一個字並記到 `name`。
fn match_segment(pattern: &str, text: &str, name: &mut Option<String>) -> bool {
    if let Some(rest) = pattern.strip_prefix("{name}") {
        return text
            .char_indices()
            .map(|(i, c)| i + c.len_utf8())
            .any(|end| {
                let hit = match_segment(rest, &text[end..], name);
                if hit {
                    *name = Some(text[..end].to_owned());
                }
                hit
            });
    }
    if let Some(rest) = pattern.strip_prefix('*') {
        return text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .any(|start| match_segment(rest, &text[start..], name));
    }
    match (pattern.chars().next(), text.chars().next()) {
        (None, None) => true,
        (Some(p), Some(t)) if p == t => {
            match_segment(&pattern[p.len_utf8()..], &text[t.len_utf8()..], name)
        }
        _ => false,
    }
}

/// `root` 底下符合樣式的路徑，以及各自的 `{name}`。
fn glob(root: &Path, pattern: &str) -> Vec<Option<String>> {
    let mut found: Vec<(PathBuf, Option<String>)> = vec![(root.to_path_buf(), None)];
    for segment in pattern.split('/') {
        let mut next = Vec::new();
        for (dir, name) in found {
            if !segment.contains('*') && !segment.contains("{name}") {
                let path = dir.join(segment);
                if path.exists() {
                    next.push((path, name));
                }
                continue;
            }
            for entry in std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .take(MAX_DIR_ENTRIES)
            {
                let mut name = name.clone();
                if match_segment(segment, &entry.file_name().to_string_lossy(), &mut name) {
                    next.push((entry.path(), name));
                }
            }
        }
        next.truncate(MAX_DIR_ENTRIES);
        found = next;
    }
    found.into_iter().map(|(_, name)| name).collect()
}

/// 專案裡來的名稱能不能放進命令列：控制字元（換行會直接送出）與雙引號（cmd 沒辦法跳脫）不行，
/// `-` 開頭的會被當成選項。
fn is_safe_item(item: &str) -> bool {
    !item.trim().is_empty()
        && !item.starts_with('-')
        && !item.chars().any(|c| c.is_control() || c == '"')
}

struct Item {
    text: String,
    detail: Option<String>,
}

/// 套用一段規則時的專案情況。
struct Context<'a> {
    root: &'a Path,
    file: &'a Path,
    doc: &'a Value,
    lists: BTreeMap<&'a str, Vec<Item>>,
}

impl Context<'_> {
    fn any(&self, conds: &[Cond]) -> bool {
        conds.is_empty() || conds.iter().any(|c| self.holds(c))
    }

    fn holds(&self, c: &Cond) -> bool {
        c.exists
            .as_ref()
            .is_none_or(|p| !glob(self.root, p).is_empty())
            && c.key
                .as_ref()
                .is_none_or(|k| !lookup(self.doc, k).is_empty())
            && c.file_lines.as_ref().is_none_or(|l| self.has_lines(l))
            && c.names_in
                .as_ref()
                .is_none_or(|keys| self.has_dependency(keys, c.name.as_deref().unwrap_or_default()))
            && c.list.as_ref().is_none_or(|l| {
                let n = self.lists.get(l.as_str()).map_or(0, Vec::len);
                n >= c.min.unwrap_or(1) && c.max.is_none_or(|max| n <= max)
            })
            && c.not.as_ref().is_none_or(|n| !self.holds(n))
    }

    fn has_lines(&self, wanted: &[String]) -> bool {
        let Some(text) = read_limited(self.file) else {
            return false;
        };
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        wanted
            .iter()
            .all(|w| lines.any(|line| line.trim_end() == w))
    }

    fn has_dependency(&self, keys: &[String], name: &str) -> bool {
        let wanted = dependency_name(name);
        keys.iter()
            .flat_map(|k| lookup(self.doc, k))
            .any(|v| match v {
                Value::Object(map) => map.keys().any(|k| dependency_name(k) == wanted),
                Value::Array(list) => list
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|d| dependency_name(d) == wanted),
                _ => false,
            })
    }

    fn items(&self, sources: &[Source]) -> Vec<Item> {
        let mut out: Vec<Item> = Vec::new();
        for source in sources.iter().filter(|s| self.any(&s.when)) {
            let mut found: Vec<Item> = Vec::new();
            if let Some(path) = &source.keys {
                for map in lookup(self.doc, path)
                    .into_iter()
                    .filter_map(Value::as_object)
                {
                    found.extend(map.iter().map(|(k, v)| Item {
                        text: k.clone(),
                        detail: v.as_str().map(printable),
                    }));
                }
            }
            if let Some(path) = &source.values {
                found.extend(
                    lookup(self.doc, path)
                        .into_iter()
                        .filter_map(Value::as_str)
                        .map(|s| Item {
                            text: s.to_owned(),
                            detail: None,
                        }),
                );
            }
            let mut names: Vec<String> = source
                .files
                .iter()
                .flat_map(|p| glob(self.root, p))
                .flatten()
                .collect();
            names.sort();
            found.extend(names.into_iter().map(|text| Item { text, detail: None }));
            for item in found {
                if is_safe_item(&item.text) && !out.iter().any(|i| i.text == item.text) {
                    out.push(item);
                }
            }
        }
        out.truncate(MAX_ITEMS);
        out
    }

    /// 目前的檔案符合樣式時回傳 `{name}`。樣式有 `/` 時比對相對於專案資料夾的路徑，沒有就只比對檔名。
    fn match_file(&self, pattern: &str) -> Option<Option<String>> {
        let parts: Vec<String> = if pattern.contains('/') {
            self.file
                .strip_prefix(self.root)
                .ok()?
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect()
        } else {
            vec![self.file.file_name()?.to_string_lossy().into_owned()]
        };
        let segments: Vec<&str> = pattern.split('/').collect();
        let mut name = None;
        (segments.len() == parts.len()
            && segments
                .iter()
                .zip(&parts)
                .all(|(s, p)| match_segment(s, p, &mut name)))
        .then_some(name)
    }
}

/// 顯示用：控制字元換成空白，太長的截斷。
fn printable(text: &str) -> String {
    let mut out: String = text
        .chars()
        .take(MAX_DETAIL_CHARS)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.chars().nth(MAX_DETAIL_CHARS).is_some() {
        out.push('…');
    }
    out
}

/// 在 `dirs` 裡找執行檔。`{bin}` 換成虛擬環境的執行檔資料夾（Windows `Scripts`，其他 `bin`），
/// 而且那個資料夾要真的是虛擬環境（有 `pyvenv.cfg`）。
fn find_program(root: &Path, dirs: &[String], name: &str) -> Option<PathBuf> {
    if !is_plain_name(name) {
        return None;
    }
    let bin = if cfg!(windows) { "Scripts" } else { "bin" };
    dirs.iter()
        .filter(|d| {
            d.split_once("/{bin}")
                .is_none_or(|(env, _)| root.join(env).join("pyvenv.cfg").is_file())
        })
        .map(|d| root.join(d.replace("{bin}", bin)))
        .find_map(|dir| executable_in(&dir, name))
}

/// 資料夾裡叫 `name` 的執行檔；Windows 試 `.exe`、`.cmd`、`.bat`。
pub fn executable_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    exts.iter()
        .map(|e| dir.join(format!("{name}{e}")))
        .find(|p| p.is_file())
}

impl Project {
    fn is_for(&self, lang: &str) -> bool {
        self.languages.iter().any(|l| l.eq_ignore_ascii_case(lang))
    }

    fn find(&self, file: &Path, home: Option<&Path>) -> Option<Finding> {
        let dir = file.parent()?;
        let file_name = file.file_name()?.to_string_lossy().into_owned();
        let (root, doc, manifest_name) = if self.manifest.is_empty() {
            (dir.to_path_buf(), Value::Null, None)
        } else {
            let manifest = find_up(dir, &self.manifest, home)?;
            let name = manifest.file_name()?.to_string_lossy().into_owned();
            (
                manifest.parent()?.to_path_buf(),
                read_manifest(&manifest)?,
                Some(name),
            )
        };
        let mut ctx = Context {
            root: &root,
            file,
            doc: &doc,
            lists: BTreeMap::new(),
        };
        // 清單的條件不會用到別的清單（見 `Project::check`），所以可以依序算
        for (name, sources) in &self.lists {
            let items = ctx.items(sources);
            ctx.lists.insert(name, items);
        }
        if !ctx.any(&self.when) {
            return None;
        }
        let mut commands: Vec<CommandSpec> = Vec::new();
        for command in &self.command {
            self.expand(command, &ctx, &file_name, &mut commands);
        }
        let source = self
            .label
            .clone()
            .or_else(|| manifest_name.clone())
            .unwrap_or(file_name);
        let evidence = std::iter::once(
            self.label
                .clone()
                .or(manifest_name)
                .unwrap_or(source.clone()),
        )
        .chain(
            self.evidence
                .iter()
                .filter(|e| root.join(e).exists())
                .cloned(),
        )
        .collect::<Vec<_>>()
        .join(", ");
        Some(Finding {
            source,
            cwd: match self.cwd {
                Cwd::Root => root.clone(),
                Cwd::File => dir.to_path_buf(),
            },
            tool: None,
            evidence,
            auto: self.auto,
            commands,
        })
    }

    /// 一段 `[[project.command]]` 展開成零到多個命令；識別重複的只留第一個。
    fn expand(
        &self,
        command: &Command,
        ctx: &Context<'_>,
        file_name: &str,
        out: &mut Vec<CommandSpec>,
    ) {
        let name = if command.file.is_empty() {
            None
        } else {
            match command.file.iter().find_map(|p| ctx.match_file(p)) {
                Some(name) if name.as_deref().is_none_or(is_safe_item) => name,
                _ => return,
            }
        };
        if !ctx.any(&command.when) {
            return;
        }
        let none = [Item {
            text: String::new(),
            detail: None,
        }];
        let items = match &command.each {
            Some(list) => ctx.lists.get(list.as_str()).map_or(&[][..], Vec::as_slice),
            None => &none[..],
        };
        for item in items {
            let fill = |text: &str, file: &str| {
                substitute(
                    text,
                    &[
                        ("{item}", &item.text),
                        ("{name}", name.as_deref().unwrap_or_default()),
                        ("{file}", file),
                    ],
                )
            };
            let (program_name, program) = match &command.program {
                Some(program) => {
                    let program = fill(program, "");
                    let Some(path) = find_program(ctx.root, &self.program_dirs, &program) else {
                        continue;
                    };
                    (program, Some(path))
                }
                None => (self.tool.clone().unwrap_or_default(), None),
            };
            let line = |file: &str| {
                std::iter::once(program_name.clone())
                    .chain(command.args.iter().map(|a| fill(a, file)))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            // 自動產生的識別保留 `{file}` 不代入，換一個檔案還是同一個命令
            let id = match &command.id {
                Some(id) => fill(id, "{file}"),
                None => line("{file}"),
            };
            if out.iter().any(|c| c.id == id) {
                continue;
            }
            let path = ctx.file.to_string_lossy();
            out.push(CommandSpec {
                id,
                label: line(file_name),
                program,
                args: command.args.iter().map(|a| fill(a, &path)).collect(),
                extra_sep: command.extra_sep,
                detail: item.detail.clone(),
            });
        }
    }
}

/// 一次把 `{…}` 換成對應的內容；換進去的內容裡就算有 `{file}` 也不會再換一次。
fn substitute(text: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    'scan: while let Some(c) = rest.chars().next() {
        for (var, value) in vars {
            if let Some(after) = rest.strip_prefix(var) {
                out.push_str(value);
                rest = after;
                continue 'scan;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// 所有發現的命令：（識別、名稱）。
    fn commands(rules: &Rules, lang: &str, file: &Path) -> Vec<(String, String)> {
        rules
            .findings(lang, file, None)
            .into_iter()
            .flat_map(|f| f.commands)
            .map(|c| (c.id, c.label))
            .collect()
    }

    fn labels(rules: &Rules, lang: &str, file: &Path) -> Vec<String> {
        commands(rules, lang, file)
            .into_iter()
            .map(|c| c.1)
            .collect()
    }

    const JS: &str = "JavaScript/TypeScript";

    #[test]
    fn builtin_rules_and_the_shipped_example_are_valid() {
        let (rules, messages) = Rules::load(None);
        assert_eq!(messages, Vec::<String>::new());
        assert_eq!(rules.files.len(), BUILTIN.len());
        for lang in rules.projects().flat_map(|p| &p.languages) {
            assert!(
                crate::syntax::language_named(lang).is_some(),
                "規則寫的語言名稱要是真的有的：{lang}"
            );
        }
        parse(include_str!("../../examples/project-commands/go.toml")).unwrap();
    }

    #[test]
    fn a_pep_723_script_is_offered_without_any_project_file() {
        let dir = tempfile::tempdir().unwrap();
        let script = "#!/usr/bin/env python\r\n# /// script\r\n# dependencies = [\"rich\"]\r\n# ///\r\nprint(1)\r\n";
        let file = write(dir.path(), "tool.py", script);
        let found = Rules::default().findings("Python", &file, None);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].source.as_str(), found[0].evidence.as_str()),
            ("PEP 723", "PEP 723")
        );
        assert_eq!(found[0].cwd, dir.path());
        assert_eq!(found[0].tool.as_ref().unwrap().name, "uv");
        assert_eq!(found[0].commands[0].label, "uv run tool.py");
        assert!(!found[0].commands[0].extra_sep, "uv 會把 -- 原樣交給程式");
        // 沒有結尾、或只是字串裡提到：不算
        let open = write(dir.path(), "open.py", "# /// script\nprint(1)\n");
        let mention = write(dir.path(), "m.py", "x = '# /// script'\n# ///\n");
        for file in [open, mention] {
            assert!(Rules::default().findings("Python", &file, None).is_empty());
        }
    }

    #[test]
    fn pytest_is_offered_for_test_files_of_projects_that_depend_on_it() {
        let uv = |deps: &str| {
            let dir = tempfile::tempdir().unwrap();
            write(
                dir.path(),
                "pyproject.toml",
                &format!("[tool.uv]\n{deps}\n"),
            );
            let test = write(dir.path(), "tests/test_api.py", "");
            write(dir.path(), "tests/api_test.py", "");
            write(dir.path(), "api.py", "");
            (dir, test)
        };
        let rules = Rules::default();
        for deps in [
            "[project]\ndependencies = [\"PyTest>=8\"]",
            "[dependency-groups]\ndev = [{ include-group = \"x\" }, \"pytest\"]",
            "[project.optional-dependencies]\ntest = [\"pytest[x] ; python_version > '3.8'\"]",
        ] {
            let (dir, test) = uv(deps);
            assert_eq!(
                labels(&rules, "Python", &test),
                ["uv run pytest test_api.py", "uv run test_api.py"],
                "{deps}"
            );
            assert_eq!(
                labels(&rules, "Python", &dir.path().join("tests/api_test.py"))[0],
                "uv run pytest api_test.py"
            );
            assert_eq!(
                labels(&rules, "Python", &dir.path().join("api.py")),
                ["uv run api.py"],
                "不是測試檔"
            );
        }
        // 只有名字相近的套件：不算
        let (_dir, test) = uv("[dependency-groups]\ndev = [\"pytest-cov\"]");
        assert_eq!(labels(&rules, "Python", &test), ["uv run test_api.py"]);

        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "pyproject.toml",
            "[tool.poetry.group.dev.dependencies]\npytest = \"^8\"\n",
        );
        let test = write(dir.path(), "test_a.py", "");
        assert_eq!(
            labels(&rules, "Python", &test)[0],
            "poetry run pytest test_a.py"
        );
    }

    #[test]
    fn pytest_in_the_virtual_environment_runs_directly() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "requirements.txt", "pytest\n");
        let exe = if cfg!(windows) {
            ".venv/Scripts/pytest.exe"
        } else {
            ".venv/bin/pytest"
        };
        let exe = write(dir.path(), exe, "");
        let test = write(dir.path(), "tests/test_a.py", "");
        let rules = Rules::default();
        assert!(
            labels(&rules, "Python", &test).is_empty(),
            "沒有 pyvenv.cfg：不是虛擬環境"
        );
        write(dir.path(), ".venv/pyvenv.cfg", "");
        let found = rules.findings("Python", &test, None);
        let command = &found.iter().find(|f| !f.commands.is_empty()).unwrap();
        assert_eq!(command.cwd, dir.path());
        assert!(command.tool.is_none());
        let command = &command.commands[0];
        assert_eq!(command.label, "pytest test_a.py");
        assert_eq!(
            command
                .program
                .as_ref()
                .unwrap()
                .components()
                .collect::<Vec<_>>(),
            exe.components().collect::<Vec<_>>()
        );
        assert_eq!(command.args, [test.display().to_string()]);
    }

    #[test]
    fn npm_lists_scripts_in_file_order_with_their_content() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "package.json",
            "\u{feff}{\"scripts\": {\"start\": \"node a.js\", \"build:prod\": \"tsc\\n-p .\", \"a\\rrm\": \"x\", \"-g\": \"x\", \"q\\\"&\": \"x\", \"\": \"x\"}}",
        );
        let file = write(dir.path(), "src/app.ts", "");
        let found = Rules::default().findings(JS, &file, None);
        assert_eq!(found[0].source, "package.json");
        assert!(!found[0].auto, "npm 的腳本不自動執行");
        let got: Vec<(&str, Option<&str>)> = found[0]
            .commands
            .iter()
            .map(|c| (c.label.as_str(), c.detail.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("npm run start", Some("node a.js")),
                ("npm run build:prod", Some("tsc -p ."))
            ],
            "照檔案裡的順序；名稱有控制字元、雙引號、或像選項的不列"
        );
        // 沒有 scripts、或壞掉的 package.json：沒有命令
        for text in ["{}", "{\"scripts\": 3}", "{ nope"] {
            write(dir.path(), "package.json", text);
            assert!(labels(&Rules::default(), JS, &file).is_empty(), "{text}");
        }
    }

    #[test]
    fn user_rules_add_languages_override_builtins_and_report_mistakes() {
        let dir = tempfile::tempdir().unwrap();
        let rules_dir = dir.path().join("rules");
        write(
            &rules_dir,
            "go.toml",
            include_str!("../../examples/project-commands/go.toml"),
        );
        write(&rules_dir, "npm.toml", "enabled = false\n");
        write(&rules_dir, "cargo.toml", "[[project]]\nlanguages = 3\n");
        write(&rules_dir, "notes.txt", "ignored");
        let (rules, messages) = Rules::load(Some(&rules_dir));
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].contains("cargo.toml") && messages[0].contains('2'));
        assert!(rules.supports("Rust"), "使用者的檔案壞掉時內建的照用");
        assert!(!rules.supports(JS), "同名的檔案取代內建的");

        write(dir.path(), "go.mod", "module x\n");
        let test = write(dir.path(), "pkg/a_test.go", "");
        assert_eq!(
            commands(&rules, "Go", &test),
            [
                ("go test -v .".to_owned(), "go test -v .".to_owned()),
                ("go run .".to_owned(), "go run .".to_owned()),
                ("go test ./...".to_owned(), "go test ./...".to_owned()),
                ("go build ./...".to_owned(), "go build ./...".to_owned()),
            ]
        );
        let found = rules.findings("Go", &test, None);
        assert_eq!(found[0].cwd, dir.path().join("pkg"));
        assert_eq!(found[1].cwd, dir.path());
        assert_eq!(found[0].tool.as_ref().unwrap().version_args, ["version"]);
    }

    #[test]
    fn a_generated_id_does_not_change_with_the_file() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join("rules"),
            "x.toml",
            "[[project]]\nlanguages = [\"Go\"]\ntool = \"t\"\n[[project.command]]\nargs = [\"-f\", \"{file}\", \"x\"]\n",
        );
        let (rules, messages) = Rules::load(Some(&dir.path().join("rules")));
        assert!(messages.is_empty(), "{messages:?}");
        let file = write(dir.path(), "a.go", "");
        assert_eq!(
            commands(&rules, "Go", &file),
            [("t -f {file} x".to_owned(), "t -f a.go x".to_owned())]
        );
    }

    #[test]
    fn rule_mistakes_are_refused() {
        let with = |project: &str, command: &str| {
            parse(&format!(
                "[[project]]\nlanguages = [\"Go\"]\n{project}\n[[project.command]]\n{command}\n"
            ))
        };
        with("tool = \"go\"", "args = [\"x\"]").unwrap();
        for (project, command, why) in [
            ("", "args = [\"x\"]", "沒有 tool 也沒有 program"),
            (
                "tool = \"/bin/sh\"",
                "args = []",
                "工具只能是名稱，不能是路徑",
            ),
            (
                "tool = \"go\"\nmanifest = [\"../x\"]",
                "args = []",
                "設定檔只能是檔名",
            ),
            (
                "tool = \"go\"",
                "args = [\"{item}\"]",
                "沒有 each 不能用 item",
            ),
            (
                "tool = \"go\"",
                "args = [\"{name}\"]",
                "沒有 file 不能用 name",
            ),
            ("tool = \"go\"", "args = [\"{oops\"]", "沒有結尾的括號"),
            ("tool = \"go\"", "each = \"nope\"", "沒有這份清單"),
            ("tool = \"go\"", "when = [{}]", "空的條件"),
            ("tool = \"go\"", "program = \"x\"", "沒有 program_dirs"),
            ("tool = \"go\"", "typo = 1", "不認得的鍵"),
        ] {
            assert!(with(project, command).is_err(), "{why}");
        }
    }

    #[test]
    fn patterns_match_names_and_capture_the_wildcard() {
        let get = |pattern: &str, text: &str| {
            let mut name = None;
            match_segment(pattern, text, &mut name).then_some(name)
        };
        assert_eq!(get("{name}.rs", "a.b.rs"), Some(Some("a.b".to_owned())));
        assert_eq!(get("{name}.rs", ".rs"), None, "{{name}} 至少一個字");
        assert_eq!(get("test_*.py", "test_.py"), Some(None));
        assert_eq!(get("test_*.py", "atest_x.py"), None);
        assert_eq!(
            get("{name}測試.py", "中文測試.py"),
            Some(Some("中文".to_owned()))
        );
        assert_eq!(
            substitute("a{x}{y}", &[("{x}", "{y}"), ("{y}", "1")]),
            "a{y}1"
        );
    }
}
