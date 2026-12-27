//! 預覽：把文字檔轉成可以顯示的內容。這裡只做「文字 → 呈現模型」，畫面在 [`crate::preview_ui`]。
//!
//! 呈現模型（[`Rendered`]）只有幾種：Markdown 區塊、表格、樹、SVG、純文字，外加錯誤訊息。
//! 內建的預覽（Markdown、CSV／TSV、JSON／TOML／YAML、SVG、Mermaid／DOT 圖表檔）和使用者的 JavaScript 外掛
//! （設定資料夾的 `previews/*.js`）都是產生同一種模型，所以外掛能用到所有內建的呈現方式。
//!
//! 外掛檔頭用 `//` 註解宣告：
//!
//! ```text
//! // @name 存取記錄表格
//! // @extensions log, access
//! // @output table
//! function preview(text, info) { return { header: [...], rows: [[...]] }; }
//! ```
//!
//! `@output` 是 `markdown`（回傳字串）、`table`（`{ header, rows }`）、`tree`（任何 JSON 值）、
//! `svg`（回傳字串）或 `text`（回傳字串）。

use crate::syntax::{self, LangChoice};
use feditor_core::i18n::t;
use feditor_core::tf;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 超過這個大小的檔案不預覽（解析與畫面都會變得太慢）。
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// 表格最多顯示幾列。
pub const MAX_ROWS: usize = 5000;

// ── 呈現模型 ────────────────────────────────────────────────

// Markdown 的模型與解析在共用的 `egui-kit-markdown`
pub use egui_kit_markdown::{Block, Span, parse_markdown, parse_markdown_lines};
#[cfg(test)]
pub use egui_kit_markdown::SpanImage;

#[derive(Clone, Debug, PartialEq)]
pub enum Rendered {
    /// 區塊，加上最上層每個區塊在原文從第幾行開始（從 0 算）；外掛轉出來的 Markdown 不是原文，這個清單是空的。
    Markdown(Vec<Block>, Vec<usize>),
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
        truncated: bool,
    },
    Tree(Value),
    Svg(String),
    Text(String),
    Error(String),
}

// ── CSV／TSV ────────────────────────────────────────────────

/// 解析分隔符號分隔的表格；第一列當標題列。超過 [`MAX_ROWS`] 列的部分不讀。
pub fn parse_table(text: &str, delimiter: u8) -> Rendered {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes());
    let mut all: Vec<Vec<String>> = Vec::new();
    let mut truncated = false;
    for record in reader.records() {
        match record {
            Ok(r) => {
                if all.len() > MAX_ROWS {
                    truncated = true;
                    break;
                }
                all.push(r.iter().map(str::to_owned).collect());
            }
            Err(e) => return Rendered::Error(e.to_string()),
        }
    }
    let mut rows = all.into_iter();
    let header = rows.next().unwrap_or_default();
    Rendered::Table {
        header,
        rows: rows.collect(),
        truncated,
    }
}

// ── JSON／TOML／YAML（樹） ──────────────────────────────────

/// 去掉函式庫錯誤訊息尾巴的位置說明（我們自己用行、欄重新組）。
fn strip_location(msg: &str) -> String {
    let msg = msg.split(" at line ").next().unwrap_or(msg);
    msg.lines().next().unwrap_or(msg).trim().to_owned()
}

fn at_line_column(line: usize, column: usize, msg: &str) -> Rendered {
    Rendered::Error(tf!(
        "第 {} 行，第 {} 欄：{}",
        line,
        column,
        strip_location(msg)
    ))
}

pub fn parse_json(text: &str) -> Rendered {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match serde_json::from_str::<Value>(text) {
        Ok(v) => Rendered::Tree(v),
        Err(e) => at_line_column(e.line(), e.column(), &e.to_string()),
    }
}

/// TOML 的日期時間經由 serde 會變成帶特殊鍵的物件，換回字串。
fn fix_toml_dates(v: &mut Value) {
    match v {
        Value::Object(map) => {
            if map.len() == 1 {
                if let Some(Value::String(s)) = map.get("$__toml_private_datetime") {
                    *v = Value::String(s.clone());
                    return;
                }
            }
            for child in map.values_mut() {
                fix_toml_dates(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(fix_toml_dates),
        _ => {}
    }
}

pub fn parse_toml(text: &str) -> Rendered {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match toml::from_str::<Value>(text) {
        Ok(mut v) => {
            fix_toml_dates(&mut v);
            Rendered::Tree(v)
        }
        Err(e) => {
            let (line, col) = e
                .span()
                .map(|s| {
                    let before = &text[..s.start.min(text.len())];
                    let line = before.matches('\n').count() + 1;
                    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
                    (line, col)
                })
                .unwrap_or((1, 1));
            at_line_column(line, col, e.message())
        }
    }
}

pub fn parse_yaml(text: &str) -> Rendered {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match serde_yaml::from_str::<Value>(text) {
        Ok(v) => Rendered::Tree(v),
        Err(e) => match e.location() {
            Some(l) => at_line_column(l.line(), l.column(), &e.to_string()),
            None => Rendered::Error(strip_location(&e.to_string())),
        },
    }
}

// ── 圖表檔（Mermaid、DOT） ──────────────────────────────────

/// 整個檔案就是一張圖：當成 Markdown 裡只有一個 `lang` 程式碼區塊，繪圖、複製、另存、錯誤訊息都共用。
/// 圖的上下位置和原文的行對不起來，所以起始行的清單是空的（不同步捲動）。
fn diagram(lang: &str, text: &str) -> Rendered {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() {
        return Rendered::Markdown(Vec::new(), Vec::new()); // 剛建立的空檔案不算錯
    }
    let mut blocks = Vec::new();
    let mut code = text;
    if lang == "mermaid" {
        // 繪圖器會在最前面加一行設定，front matter 不在開頭就畫不出來：先拿掉，標題另外放在圖的上面
        if let Some((front, body)) = split_front_matter(text) {
            code = body;
            let title = serde_yaml::from_str::<Value>(front)
                .ok()
                .and_then(|v| v.get("title")?.as_str().map(str::to_owned));
            if let Some(text) = title {
                blocks.push(Block::Heading(
                    3,
                    vec![Span {
                        text,
                        ..Default::default()
                    }],
                ));
            }
        }
    }
    blocks.push(Block::Code {
        lang: lang.to_owned(),
        text: code.to_owned(),
    });
    Rendered::Markdown(blocks, Vec::new())
}

/// 開頭用兩行 `---` 包起來的 front matter：回傳（裡面的 YAML，後面的內容）；沒有或沒有結尾就是 `None`。
fn split_front_matter(text: &str) -> Option<(&str, &str)> {
    let mut lines = text.split_inclusive('\n');
    let start = lines.next().filter(|l| l.trim_end() == "---")?.len();
    let mut end = start;
    for line in lines {
        if line.trim_end() == "---" {
            return Some((&text[start..end], &text[end + line.len()..]));
        }
        end += line.len();
    }
    None
}

// ── 外掛 ────────────────────────────────────────────────────

/// 外掛 `@output` 宣告的呈現方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Markdown,
    Table,
    Tree,
    Svg,
    Text,
}

impl Output {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "markdown" => Some(Output::Markdown),
            "table" => Some(Output::Table),
            "tree" => Some(Output::Tree),
            "svg" => Some(Output::Svg),
            "text" => Some(Output::Text),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub name: String,
    /// 小寫、不含點的副檔名。
    pub extensions: Vec<String>,
    pub output: Output,
    pub source: String,
    /// 檔案名稱（錯誤訊息用）。
    pub file: String,
}

/// 讀外掛檔頭（檔案開頭連續的 `//` 註解）。
pub fn parse_plugin(file: &str, source: &str) -> Result<Plugin, String> {
    let (mut name, mut extensions, mut output) = (None, Vec::new(), None);
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(comment) = line.strip_prefix("//") else {
            break;
        };
        let comment = comment.trim();
        let Some((key, value)) = comment
            .strip_prefix('@')
            .and_then(|c| c.split_once(char::is_whitespace))
        else {
            continue;
        };
        let value = value.trim();
        match key {
            "name" => name = Some(value.to_owned()),
            "extensions" => {
                extensions = value
                    .split(',')
                    .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                    .filter(|e| !e.is_empty())
                    .collect();
            }
            "output" => {
                output = Some(Output::parse(value).ok_or_else(|| {
                    tf!(
                        "@output 只能是 markdown、table、tree、svg 或 text，不是「{}」",
                        value
                    )
                })?);
            }
            _ => {}
        }
    }
    if extensions.is_empty() {
        return Err(t("缺少 @extensions（要處理哪些副檔名，例如 log, access）").to_owned());
    }
    let output =
        output.ok_or_else(|| t("缺少 @output（markdown、table、tree、svg 或 text）").to_owned())?;
    let name = name.unwrap_or_else(|| {
        Path::new(file)
            .file_stem()
            .map_or_else(|| file.to_owned(), |s| s.to_string_lossy().into_owned())
    });
    Ok(Plugin {
        name,
        extensions,
        output,
        source: source.to_owned(),
        file: file.to_owned(),
    })
}

/// 預覽外掛放的資料夾（設定資料夾下的 `previews`）。
pub fn previews_dir() -> Option<PathBuf> {
    crate::settings::Settings::default_path().and_then(|p| p.parent().map(|d| d.join("previews")))
}

/// 讀取資料夾裡所有的 `*.js` 外掛（依檔名排序）；有問題的檔案略過，原因放進回傳的訊息。
pub fn load_plugins(dir: Option<&Path>) -> (Vec<Arc<Plugin>>, Vec<String>) {
    let mut plugins = Vec::new();
    let mut messages = Vec::new();
    let Some(dir) = dir else {
        return (plugins, messages);
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (plugins, messages);
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("js")))
        .collect();
    files.sort();
    for path in files {
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::read(&path) {
            Ok(bytes) => match parse_plugin(&label, &String::from_utf8_lossy(&bytes)) {
                Ok(p) => plugins.push(Arc::new(p)),
                Err(e) => messages.push(tf!(
                    "預覽外掛 {label} 有誤，已略過：{e}",
                    label = label,
                    e = e
                )),
            },
            Err(_) => messages.push(tf!("無法讀取預覽外掛 {label}", label = label)),
        }
    }
    (plugins, messages)
}

/// 外掛回傳的 JSON 轉成呈現模型。
fn plugin_result(output: Output, json: &str) -> Rendered {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return Rendered::Error(t("外掛回傳的不是有效的 JSON").to_owned());
    };
    let need_string = |name: &str| Rendered::Error(tf!("{} 外掛要回傳字串", name));
    match output {
        Output::Tree => Rendered::Tree(value),
        Output::Markdown => match value {
            Value::String(s) => Rendered::Markdown(parse_markdown(&s), Vec::new()),
            _ => need_string("markdown"),
        },
        Output::Svg => match value {
            Value::String(s) => Rendered::Svg(s),
            _ => need_string("svg"),
        },
        Output::Text => match value {
            Value::String(s) => Rendered::Text(s),
            _ => need_string("text"),
        },
        Output::Table => {
            let cell = |v: &Value| match v {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let header = value.get("header").and_then(Value::as_array);
            let rows = value.get("rows").and_then(Value::as_array);
            match (header, rows) {
                (Some(h), Some(r)) if r.iter().all(Value::is_array) => {
                    let truncated = r.len() > MAX_ROWS;
                    Rendered::Table {
                        header: h.iter().map(cell).collect(),
                        rows: r
                            .iter()
                            .take(MAX_ROWS)
                            .map(|row| {
                                row.as_array()
                                    .map(|c| c.iter().map(cell).collect())
                                    .unwrap_or_default()
                            })
                            .collect(),
                        truncated,
                    }
                }
                _ => Rendered::Error(
                    t("table 外掛要回傳 { header: [...], rows: [[...], ...] }").to_owned(),
                ),
            }
        }
    }
}

// ── 對應與執行 ──────────────────────────────────────────────

/// 內建的預覽種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    Csv,
    Tsv,
    Json,
    Toml,
    Yaml,
    Svg,
    Mermaid,
    Dot,
}

impl Kind {
    fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext {
            "md" | "markdown" | "mdown" => Kind::Markdown,
            "csv" => Kind::Csv,
            "tsv" => Kind::Tsv,
            "json" => Kind::Json,
            "toml" => Kind::Toml,
            "yaml" | "yml" => Kind::Yaml,
            "svg" => Kind::Svg,
            "mmd" | "mermaid" => Kind::Mermaid,
            "dot" | "gv" => Kind::Dot,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Markdown => "Markdown",
            Kind::Csv => "CSV",
            Kind::Tsv => "TSV",
            Kind::Json => "JSON",
            Kind::Toml => "TOML",
            Kind::Yaml => "YAML",
            Kind::Svg => "SVG",
            Kind::Mermaid => "Mermaid",
            Kind::Dot => "DOT",
        }
    }
}

/// 一個檔案用哪個渲染器預覽。
#[derive(Clone, Debug)]
pub enum Renderer {
    Builtin(Kind),
    Plugin(Arc<Plugin>),
}

impl Renderer {
    /// 預覽窗格標題上顯示的名稱。
    pub fn label(&self) -> String {
        match self {
            Renderer::Builtin(k) => k.label().to_owned(),
            Renderer::Plugin(p) => p.name.clone(),
        }
    }

    /// 識別用的簽章：外掛內容改了，快取就要作廢。
    pub fn signature(&self) -> String {
        match self {
            Renderer::Builtin(k) => format!("builtin:{k:?}"),
            Renderer::Plugin(p) => format!("plugin:{}:{}", p.file, p.source.len()),
        }
    }
}

/// 判斷內容是哪一種格式時，最多看開頭幾個字元。
pub const HEAD_CHARS: usize = 4000;

/// 找出一份文件用哪個渲染器預覽：先看使用者選的檔案類型，選「自動」才看副檔名。
///
/// `lang` 是文件目前生效的語言（見 `document_lang`），`head` 是內容的開頭（最多 [`HEAD_CHARS`] 個字元）。
/// - 指定了類型：以它為準。副檔名本來就屬於這個類型時用副檔名（`.yaml` 和 `.toml` 是同一個類型，
///   副檔名分得比較細），否則由類型決定；這個類型沒有預覽（包括純文字）就是沒有，不會退回副檔名。
/// - 自動：看副檔名；沒有副檔名（還沒存檔）才用從內容猜出來的語言。
pub fn resolve(
    choice: LangChoice,
    lang: Option<&str>,
    path: Option<&Path>,
    head: &str,
    plugins: &[Arc<Plugin>],
) -> Option<Renderer> {
    let ext = path
        .and_then(Path::extension)
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    match (choice, ext) {
        (LangChoice::Plain, _) => None,
        (LangChoice::Auto, Some(ext)) => for_extension(&ext, plugins),
        (LangChoice::Auto, None) => for_language(lang?, head, plugins),
        (LangChoice::Named(name), ext) => ext
            .filter(|_| syntax::language_for(path).is_some_and(|l| l.name == name))
            .and_then(|ext| for_extension(&ext, plugins))
            .or_else(|| for_language(name, head, plugins)),
    }
}

/// 某個副檔名（小寫）的渲染器：使用者的外掛優先（同一個副檔名取檔名排序在前的），沒有才用內建的。
fn for_extension(ext: &str, plugins: &[Arc<Plugin>]) -> Option<Renderer> {
    if let Some(p) = plugins
        .iter()
        .find(|p| p.extensions.iter().any(|e| e == ext))
    {
        return Some(Renderer::Plugin(p.clone()));
    }
    Kind::from_extension(ext).map(Renderer::Builtin)
}

/// 某個檔案類型的渲染器。一個類型包含好幾種格式時（TOML 與 YAML、HTML 與 SVG）看內容決定是哪一種。
fn for_language(name: &str, head: &str, plugins: &[Arc<Plugin>]) -> Option<Renderer> {
    let is_type = |ext: &str| {
        syntax::language_for_name(&format!("x.{ext}")).is_some_and(|l| l.name == name)
    };
    let typical = if is_type("md") {
        Some("md")
    } else if is_type("json") {
        Some("json")
    } else if is_type("svg") && looks_like_svg(head) {
        Some("svg")
    } else if is_type("toml") && !(is_type("yaml") && looks_like_yaml(head)) {
        Some("toml")
    } else if is_type("yaml") {
        Some("yaml")
    } else {
        None
    };
    if let Some(ext) = typical {
        return for_extension(ext, plugins);
    }
    // 其他類型（包括使用者自訂的語言）：有外掛或內建預覽處理屬於這個類型的副檔名就用它。
    // SVG 是圖，內容不是 SVG 時不能拿來畫，所以不在這裡
    plugins
        .iter()
        .flat_map(|p| p.extensions.iter().map(String::as_str))
        .filter(|ext| *ext != "svg")
        .chain(["csv", "tsv", "mmd", "dot"])
        .find(|ext| is_type(ext))
        .and_then(|ext| for_extension(ext, plugins))
}

/// 第一個標籤（跳過 XML 宣告、DOCTYPE 與註解）是不是 `<svg`。
fn looks_like_svg(head: &str) -> bool {
    let mut rest = head.trim_start_matches('\u{feff}').trim_start();
    loop {
        let end = if rest.starts_with("<!--") {
            "-->"
        } else if rest.starts_with("<?") {
            "?>"
        } else if rest.starts_with("<!") {
            ">"
        } else {
            return rest
                .strip_prefix("<svg")
                .is_some_and(|r| r.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/'));
        };
        match rest.split_once(end) {
            Some((_, after)) => rest = after.trim_start(),
            None => return false,
        }
    }
}

/// 設定檔的內容像 YAML 還是 TOML：看第一個有內容的行。只看寫法、不解析，打字中途格式還不完整時也不會變來變去。
fn looks_like_yaml(head: &str) -> bool {
    let line = head
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'));
    let Some(line) = line else {
        return false;
    };
    if line.starts_with("---") || line.starts_with("%YAML") || line == "-" || line.starts_with("- ")
    {
        return true;
    }
    // `鍵: 值` 是 YAML，`鍵 = 值` 是 TOML：看哪個符號先出現
    match (line.find(':'), line.find('=')) {
        (Some(colon), Some(equals)) => colon < equals,
        (Some(_), None) => !line.starts_with('['),
        _ => false,
    }
}

/// 檔案太大不預覽時顯示的訊息。
pub fn too_big() -> Rendered {
    Rendered::Error(tf!(
        "檔案太大（超過 {} MB），不預覽",
        MAX_BYTES / 1024 / 1024
    ))
}

/// 預覽。外掛可能跑到逾時，所以呼叫端要放在背景執行緒。
pub fn render(renderer: &Renderer, text: &str, path: Option<&Path>) -> Rendered {
    if text.len() > MAX_BYTES {
        return too_big();
    }
    match renderer {
        Renderer::Builtin(kind) => match kind {
            Kind::Markdown => {
                let (blocks, lines) = parse_markdown_lines(text);
                Rendered::Markdown(blocks, lines)
            }
            Kind::Csv => parse_table(text, b','),
            Kind::Tsv => parse_table(text, b'\t'),
            Kind::Json => parse_json(text),
            Kind::Toml => parse_toml(text),
            Kind::Yaml => parse_yaml(text),
            Kind::Svg => Rendered::Svg(text.to_owned()),
            Kind::Mermaid => diagram("mermaid", text),
            Kind::Dot => diagram("dot", text),
        },
        Renderer::Plugin(plugin) => {
            let path_str = path.map(|p| p.to_string_lossy().into_owned());
            let result = feditor_script_js::JsEngine::new()
                .and_then(|mut engine| engine.convert(&plugin.source, text, path_str.as_deref()));
            match result {
                Ok(json) => plugin_result(plugin.output, &json),
                Err(e) => Rendered::Error(e.to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 檔案類型是「自動」、內容是空的時候的渲染器。
    fn by_path(path: Option<&Path>, plugins: &[Arc<Plugin>]) -> Option<Renderer> {
        resolve(LangChoice::Auto, None, path, "", plugins)
    }

    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn math_becomes_inline_spans_and_display_blocks() {
        let blocks = parse_markdown("勢能 $E = mc^2$ 與動能。\n\n$$\n\\int_0^1 x\\,dx\n$$\n\n結束\n");
        let Block::Paragraph(spans) = &blocks[0] else { panic!("{blocks:?}") };
        let math: Vec<&Span> = spans.iter().filter(|s| s.math).collect();
        assert_eq!(math.len(), 1);
        assert_eq!(math[0].text, "E = mc^2");
        assert!(spans.iter().any(|s| !s.math && s.text.contains("勢能")));
        assert_eq!(blocks[1], Block::Math(r"\int_0^1 x\,dx".to_owned()));
        assert!(matches!(blocks[2], Block::Paragraph(_)));
        // GitHub 的 ```math 區塊也是獨立公式，`\\` 保留（矩陣換列）
        let fenced = parse_markdown("```math\n\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}\n```\n");
        assert_eq!(fenced, vec![Block::Math(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}".to_owned())]);
        // 程式碼裡的 $ 不是數學式
        let code = parse_markdown("`$x$` 與\n\n```\n$$y$$\n```\n");
        assert!(!code.iter().any(|b| matches!(b, Block::Math(_))));
    }
    #[test]
    fn front_matter_becomes_fields_and_body_follows() {
        let blocks = parse_markdown("---\ntitle: 標題\ntags:\n  - a\n  - b\n---\n\n# 內文\n");
        assert_eq!(
            blocks[0],
            Block::FrontMatter(vec![
                ("title".to_owned(), "標題".to_owned()),
                ("tags".to_owned(), "  - a\n  - b".to_owned()),
            ])
        );
        assert!(matches!(blocks[1], Block::Heading(1, _)));
        // 不在開頭的 --- 還是分隔線
        assert_eq!(parse_markdown("文字\n\n---\n\n再來")[1], Block::Rule);
    }
    #[test]
    fn markdown_headings_paragraphs_and_inline_styles() {
        let blocks = parse_markdown(
            "# 標題\n\n一段 **粗** 和 *斜* 與 `code` 還有 [連結](http://x.y)。\n\n~~刪~~",
        );
        assert_eq!(blocks.len(), 3);
        assert!(matches!(&blocks[0], Block::Heading(1, s) if plain(s) == "標題"));
        let Block::Paragraph(spans) = &blocks[1] else {
            panic!("{blocks:?}")
        };
        assert!(spans.iter().any(|s| s.bold && s.text == "粗"));
        assert!(spans.iter().any(|s| s.italic && s.text == "斜"));
        assert!(spans.iter().any(|s| s.code && s.text == "code"));
        assert!(
            spans
                .iter()
                .any(|s| s.link.as_deref() == Some("http://x.y") && s.text == "連結")
        );
        let Block::Paragraph(spans) = &blocks[2] else {
            panic!()
        };
        assert!(spans[0].strike);
    }

    #[test]
    fn markdown_levels_and_rules() {
        let blocks = parse_markdown("## 二\n\n###### 六\n\n---\n");
        assert!(matches!(&blocks[0], Block::Heading(2, _)));
        assert!(matches!(&blocks[1], Block::Heading(6, _)));
        assert_eq!(blocks[2], Block::Rule);
    }

    #[test]
    fn markdown_code_blocks_keep_the_language_and_the_text() {
        let blocks = parse_markdown("```rust\nfn main() {}\n\nlet x = 1;\n```\n\n    縮排程式碼\n");
        assert_eq!(
            blocks[0],
            Block::Code {
                lang: "rust".into(),
                text: "fn main() {}\n\nlet x = 1;".into()
            }
        );
        assert_eq!(
            blocks[1],
            Block::Code {
                lang: String::new(),
                text: "縮排程式碼".into()
            }
        );
    }

    #[test]
    fn markdown_lists_nest_and_numbering_and_task_items() {
        let blocks =
            parse_markdown("- 一\n- 二\n  - 二之一\n\n3. 三\n4. 四\n\n- [x] 完成\n- [ ] 待辦\n");
        let Block::List { start: None, items } = &blocks[0] else {
            panic!("{blocks:?}")
        };
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0][0], Block::Paragraph(s) if plain(s) == "一"));
        assert!(
            items[1]
                .iter()
                .any(|b| matches!(b, Block::List { items, .. } if items.len() == 1)),
            "巢狀清單"
        );
        let Block::List {
            start: Some(3),
            items,
        } = &blocks[1]
        else {
            panic!("{blocks:?}")
        };
        assert_eq!(items.len(), 2);
        let Block::List { items, .. } = &blocks[2] else {
            panic!()
        };
        assert!(matches!(&items[0][0], Block::Paragraph(s) if plain(s) == "☑ 完成"));
        assert!(matches!(&items[1][0], Block::Paragraph(s) if plain(s) == "☐ 待辦"));
    }

    #[test]
    fn markdown_quotes_tables_and_images() {
        let blocks = parse_markdown(
            "> 引用\n> 第二行\n\n| 甲 | 乙 |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\n![圖說](pic/a.png)\n",
        );
        let Block::Quote(inner) = &blocks[0] else {
            panic!("{blocks:?}")
        };
        assert!(matches!(&inner[0], Block::Paragraph(s) if plain(s) == "引用 第二行"));
        let Block::Table { header, rows, .. } = &blocks[1] else {
            panic!("{blocks:?}")
        };
        assert_eq!(
            header.iter().map(|c| plain(c)).collect::<Vec<_>>(),
            ["甲", "乙"]
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(plain(&rows[1][1]), "4");
        assert_eq!(
            blocks[2],
            Block::Image(SpanImage {
                alt: "圖說".into(),
                url: "pic/a.png".into(),
                ..Default::default()
            })
        );
    }

    #[test]
    fn markdown_raw_html_is_never_rendered() {
        let blocks = parse_markdown(
            "<script>alert(1)</script>\n\n文字 <b onclick=x>粗</b>\n\n<div>區塊</div>\n",
        );
        let all: String = blocks
            .iter()
            .filter_map(|b| {
                if let Block::Paragraph(s) = b {
                    Some(plain(s))
                } else {
                    None
                }
            })
            .collect();
        assert!(
            !all.contains("script") && !all.contains("onclick"),
            "{blocks:?}"
        );
        assert!(all.contains("文字"));
    }

    #[test]
    fn kbd_tags_become_key_styled_spans_inline() {
        let blocks = parse_markdown("按 <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<KBD>P</KBD> 開關預覽。");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("{blocks:?}")
        };
        let keys: Vec<&str> = spans
            .iter()
            .filter(|s| s.kbd)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(keys, ["Ctrl", "Shift", "P"], "{spans:?}");
        assert_eq!(plain(spans), "按 Ctrl+Shift+P 開關預覽。");
        assert!(
            spans.iter().filter(|s| !s.kbd).all(|s| s.text != "Ctrl"),
            "標籤外的字不是按鍵樣式"
        );
        // 在粗體、表格裡也一樣
        let blocks = parse_markdown("**<kbd>Esc</kbd>**\n\n| 鍵 |\n|---|\n| <kbd>F5</kbd> |\n");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!()
        };
        assert!(spans.iter().any(|s| s.kbd && s.bold && s.text == "Esc"));
        let Block::Table { rows, .. } = &blocks[1] else {
            panic!("{blocks:?}")
        };
        assert!(rows[0][0].iter().any(|s| s.kbd && s.text == "F5"));
    }

    #[test]
    fn picture_picks_the_theme_specific_source_like_github() {
        let md = "<picture>\n  <source media=\"(prefers-color-scheme: dark)\" srcset=\"img/dark.png\">\n  <source media=\"(prefers-color-scheme: light)\" srcset=\"img/light.png 1x, img/light@2x.png 2x\">\n  <img src=\"img/fallback.png\" alt=\"標誌\">\n</picture>\n";
        let blocks = parse_markdown(md);
        let expect = SpanImage {
            alt: "標誌".into(),
            url: "img/fallback.png".into(),
            dark_url: Some("img/dark.png".into()),
            light_url: Some("img/light.png".into()),
            ..Default::default()
        };
        assert_eq!(blocks, vec![Block::Image(expect.clone())]);
        // 外面包一層 <p align="center"> 也行
        let wrapped = parse_markdown(&format!("<p align=\"center\">\n{md}</p>\n"));
        assert_eq!(wrapped, vec![Block::Image(expect.clone())]);
        assert_eq!(expect.url_for(true), "img/dark.png");
        assert_eq!(expect.url_for(false), "img/light.png");
        // 只有深色來源：淺色主題用 <img>
        let only_dark = parse_markdown(
            "<picture><source media=\"(prefers-color-scheme: dark)\" srcset=\"d.png\"><img src=\"x.png\"></picture>",
        );
        let Block::Image(img) = &only_dark[0] else {
            panic!("{only_dark:?}")
        };
        assert_eq!((img.url_for(false), img.url_for(true)), ("x.png", "d.png"));
    }

    #[test]
    fn images_stay_where_they_are_inline_in_paragraphs_headings_and_table_cells() {
        // 表格儲存格裡的 <picture>／<img> 留在儲存格裡，不會被搬到表格上面
        let md = "| 圖示 | 說明 |\n|---|---|\n| <picture><source media=\"(prefers-color-scheme: dark)\" srcset=\"d.png\"><img src=\"l.png\" width=\"24\" alt=\"開啟\"></picture> | 開啟檔案 |\n| ![存檔](s.png) | 存檔 |\n";
        let blocks = parse_markdown(md);
        assert_eq!(
            blocks.len(),
            1,
            "只有一個表格區塊，沒有被搬出來的圖片：{blocks:?}"
        );
        let Block::Table { rows, .. } = &blocks[0] else {
            panic!("{blocks:?}")
        };
        let img = rows[0][0]
            .iter()
            .find_map(|s| s.image.as_ref())
            .expect("儲存格裡有圖");
        assert_eq!(
            (img.url.as_str(), img.dark_url.as_deref(), img.width),
            ("l.png", Some("d.png"), Some(24.0))
        );
        assert_eq!(plain(&rows[0][1]), "開啟檔案");
        assert_eq!(
            rows[1][0]
                .iter()
                .find_map(|s| s.image.as_ref())
                .map(|i| i.url.as_str()),
            Some("s.png")
        );
        // 段落中間的圖片是行內的
        let blocks = parse_markdown("前面 ![徽章](b.svg) 後面 <img src=\"c.png\" height=\"16px\">");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("{blocks:?}")
        };
        assert_eq!(spans.iter().filter(|s| s.image.is_some()).count(), 2);
        assert!(plain(spans).contains("前面") && plain(spans).contains("後面"));
        assert_eq!(
            spans
                .iter()
                .filter_map(|s| s.image.as_ref())
                .last()
                .and_then(|i| i.height),
            Some(16.0)
        );
        // 標題裡也可以
        let Block::Heading(_, spans) = &parse_markdown("# 標誌 ![x](x.png)")[0] else {
            panic!()
        };
        assert!(spans.iter().any(|s| s.image.is_some()));
        // 一排徽章（同一段裡好幾張圖）是一個段落，不是好幾個區塊
        let blocks = parse_markdown(
            "<p>\n<img src=\"1.svg\"> <img src=\"2.svg\"> <img src=\"3.svg\">\n</p>\n",
        );
        assert_eq!(blocks.len(), 1);
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("{blocks:?}")
        };
        assert_eq!(spans.iter().filter(|s| s.image.is_some()).count(), 3);
    }

    #[test]
    fn plain_img_and_br_tags_work_but_other_html_scripts_and_comments_do_not() {
        let blocks =
            parse_markdown("<img src=\"a.png\" alt=\"甲\" width=\"100\" height=\"50%\">\n");
        assert_eq!(
            blocks,
            vec![Block::Image(SpanImage {
                alt: "甲".into(),
                url: "a.png".into(),
                width: Some(100.0),
                height: None,
                ..Default::default()
            })],
            "百分比的高度當作沒寫"
        );
        let blocks = parse_markdown("第一行<br>第二行<br/>第三行");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!()
        };
        assert_eq!(plain(spans), "第一行\n第二行\n第三行");
        let blocks = parse_markdown(
            "<div onclick=\"x()\">\n<script>alert(1)</script>\n<style>p{color:red}</style>\n<!-- 註解 <kbd>X</kbd> -->\n<a href=\"javascript:x\">連結文字</a>\n</div>\n",
        );
        let text: String = blocks
            .iter()
            .filter_map(|b| {
                if let Block::Paragraph(s) = b {
                    Some(plain(s))
                } else {
                    None
                }
            })
            .collect();
        assert!(
            !text.contains("alert")
                && !text.contains("color:red")
                && !text.contains("註解")
                && !text.contains("javascript"),
            "{blocks:?}"
        );
        assert!(!blocks.iter().any(|b| matches!(b, Block::Image(_))));
        // 沒有 src 的 <img>、壞掉的標籤都不會當掉
        let _ = parse_markdown(
            "<img alt=\"沒有來源\">\n\n<picture><source srcset=\"a.png\">\n\n<kbd>沒關\n\n<img src=\"<\n\n< <> </> <1a>\n",
        );
    }
    #[test]
    fn markdown_blocks_know_which_source_line_they_start_on() {
        let md = "# 標題\n\n第一段\n第二行\n\n- 一\n- 二\n\n```rust\nfn main() {}\n```\n\n---\n\n| 甲 | 乙 |\n|---|---|\n| 1 | 2 |\n\n> 引用\n\n最後一段";
        let (blocks, lines) = parse_markdown_lines(md);
        assert_eq!(
            blocks.len(),
            lines.len(),
            "每個最上層區塊都有起始行：{blocks:?} {lines:?}"
        );
        assert_eq!(lines, vec![0, 2, 5, 8, 12, 14, 18, 20], "{blocks:?}");
        assert!(parse_markdown_lines("").1.is_empty());
        // 一段原文拆成好幾個區塊（原始 HTML）也要一一對應，不能少
        let (blocks, lines) = parse_markdown_lines("前\n\n<p>\n<img src=\"a.png\">\n</p>\n\n後");
        assert_eq!(blocks.len(), lines.len(), "{blocks:?} {lines:?}");
        assert!(
            lines.windows(2).all(|w| w[0] <= w[1]),
            "起始行由小到大：{lines:?}"
        );
    }

    #[test]
    fn markdown_handles_empty_and_odd_input() {
        assert!(parse_markdown("").is_empty());
        let _ = parse_markdown("*未結束的強調 [壞連結](\n\n```\n未結束的程式碼");
    }

    #[test]
    fn csv_and_tsv_become_tables_with_the_first_row_as_the_header() {
        let r = parse_table("名稱,數量\n蘋果,3\n\"香,蕉\",5\n", b',');
        let Rendered::Table {
            header,
            rows,
            truncated,
        } = r
        else {
            panic!()
        };
        assert_eq!(header, ["名稱", "數量"]);
        assert_eq!(rows, [["蘋果", "3"], ["香,蕉", "5"]]);
        assert!(!truncated);
        let Rendered::Table { header, rows, .. } = parse_table("a\tb\n1\t2\t3\n", b'\t') else {
            panic!()
        };
        assert_eq!(header, ["a", "b"]);
        assert_eq!(rows[0].len(), 3, "欄數不一致也能讀（flexible）");
        let Rendered::Table { header, rows, .. } = parse_table("\u{feff}x,y\n1,2", b',') else {
            panic!()
        };
        assert_eq!(header, ["x", "y"], "BOM 要去掉");
        assert_eq!(rows.len(), 1);
        let Rendered::Table { header, rows, .. } = parse_table("", b',') else {
            panic!()
        };
        assert!(header.is_empty() && rows.is_empty());
    }

    #[test]
    fn big_tables_are_cut_at_the_row_limit() {
        let text: String = (0..MAX_ROWS + 50).map(|i| format!("{i},x\n")).collect();
        let Rendered::Table {
            rows, truncated, ..
        } = parse_table(&text, b',')
        else {
            panic!()
        };
        assert!(truncated);
        assert_eq!(rows.len(), MAX_ROWS);
    }

    #[test]
    fn json_toml_and_yaml_become_trees_and_errors_say_where() {
        let Rendered::Tree(v) = parse_json(r#"{"b": [1, 2], "a": {"x": null}}"#) else {
            panic!()
        };
        assert_eq!(v["b"][1], 2);
        assert_eq!(
            v.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["b", "a"],
            "保留原本的鍵順序"
        );
        let Rendered::Error(e) = parse_json("{\n  \"a\": 1,\n  oops\n}") else {
            panic!()
        };
        assert!(e.contains("第 3 行"), "{e}");
        let Rendered::Tree(v) =
            parse_toml("title = \"T\"\nwhen = 1979-05-27T07:32:00Z\n[owner]\nname = \"我\"\n")
        else {
            panic!()
        };
        assert_eq!(v["owner"]["name"], "我");
        assert_eq!(v["when"], "1979-05-27T07:32:00Z", "日期時間轉成字串");
        let Rendered::Error(e) = parse_toml("a = 1\nb = \n") else {
            panic!()
        };
        assert!(e.contains("第 2 行"), "{e}");
        let Rendered::Tree(v) = parse_yaml("name: 我\nlist:\n  - 1\n  - two\n") else {
            panic!()
        };
        assert_eq!(v["list"][1], "two");
        assert!(matches!(parse_yaml("a: [1, 2"), Rendered::Error(_)));
    }

    const LOG_PLUGIN: &str = "// @name 記錄表\n// @extensions .LOG, access\n// @output table\n\nfunction preview(text) {\n  return { header: ['行', '長度'], rows: text.split('\\n').filter(l => l).map(l => [l, l.length]) };\n}\n";

    #[test]
    fn plugin_headers_are_parsed_and_validated() {
        let p = parse_plugin("log.js", LOG_PLUGIN).unwrap();
        assert_eq!((p.name.as_str(), p.output), ("記錄表", Output::Table));
        assert_eq!(p.extensions, ["log", "access"], "小寫、去掉點");
        let p = parse_plugin("無名.js", "// @extensions x\n// @output text\n").unwrap();
        assert_eq!(p.name, "無名", "沒寫 @name 就用檔名");
        assert!(
            parse_plugin("a.js", "// @output text\n")
                .unwrap_err()
                .contains("@extensions")
        );
        assert!(
            parse_plugin("a.js", "// @extensions x\n")
                .unwrap_err()
                .contains("@output")
        );
        assert!(
            parse_plugin("a.js", "// @extensions x\n// @output pdf\n")
                .unwrap_err()
                .contains("pdf")
        );
        // 檔頭只看開頭連續的註解：後面的 // @output 不算
        assert!(parse_plugin("a.js", "// @extensions x\nvar a;\n// @output text\n").is_err());
    }

    #[test]
    fn plugins_run_in_the_sandbox_and_their_results_become_the_declared_model() {
        let plugin = Arc::new(parse_plugin("log.js", LOG_PLUGIN).unwrap());
        let r = render(
            &Renderer::Plugin(plugin),
            "ab\ncde\n",
            Some(Path::new("x.log")),
        );
        let Rendered::Table { header, rows, .. } = r else {
            panic!("{r:?}")
        };
        assert_eq!(header, ["行", "長度"]);
        assert_eq!(rows, [["ab", "2"], ["cde", "3"]], "數字轉成字串");
        let md = Arc::new(
            parse_plugin(
                "m.js",
                "// @extensions x\n// @output markdown\nfunction preview(t) { return '# ' + t; }",
            )
            .unwrap(),
        );
        assert!(
            matches!(render(&Renderer::Plugin(md), "標題", None), Rendered::Markdown(b, _) if matches!(&b[0], Block::Heading(1, _)))
        );
        let tree = Arc::new(parse_plugin("t.js", "// @extensions x\n// @output tree\nfunction preview(t) { return { n: t.length }; }").unwrap());
        assert!(
            matches!(render(&Renderer::Plugin(tree), "abc", None), Rendered::Tree(v) if v["n"] == 3)
        );
        let svg = Arc::new(
            parse_plugin(
                "s.js",
                "// @extensions x\n// @output svg\nfunction preview(t) { return '<svg/>'; }",
            )
            .unwrap(),
        );
        assert_eq!(
            render(&Renderer::Plugin(svg), "", None),
            Rendered::Svg("<svg/>".into())
        );
    }

    #[test]
    fn plugin_mistakes_become_error_messages_not_crashes() {
        let run = |header: &str, body: &str| {
            let p = Arc::new(
                parse_plugin(
                    "p.js",
                    &format!("// @extensions x\n// @output {header}\n{body}"),
                )
                .unwrap(),
            );
            render(&Renderer::Plugin(p), "t", None)
        };
        assert!(matches!(
            run("table", "function preview() { return 5; }"),
            Rendered::Error(_)
        ));
        assert!(matches!(
            run(
                "table",
                "function preview() { return { header: [], rows: [1] }; }"
            ),
            Rendered::Error(_)
        ));
        assert!(matches!(
            run("markdown", "function preview() { return 5; }"),
            Rendered::Error(_)
        ));
        assert!(
            matches!(run("text", "function preview() { throw new Error('壞'); }"), Rendered::Error(e) if e.contains('壞'))
        );
        assert!(
            matches!(run("text", "var x = ;"), Rendered::Error(_)),
            "語法錯誤"
        );
    }

    #[test]
    fn extensions_pick_the_renderer_and_plugins_win_over_builtins() {
        let log = Arc::new(parse_plugin("log.js", LOG_PLUGIN).unwrap());
        let md_plugin = Arc::new(
            parse_plugin(
                "md.js",
                "// @extensions md\n// @output text\nfunction preview(t){return t}",
            )
            .unwrap(),
        );
        let plugins = vec![log, md_plugin];
        let label = |p: &str| by_path(Some(Path::new(p)), &plugins).map(|r| r.label());
        assert_eq!(label("a.LOG").as_deref(), Some("記錄表"));
        assert_eq!(
            label("README.md").as_deref(),
            Some("md"),
            "使用者的外掛蓋過內建的 Markdown"
        );
        assert_eq!(label("a.json").as_deref(), Some("JSON"));
        assert_eq!(label("a.YML").as_deref(), Some("YAML"));
        assert_eq!(label("x.svg").as_deref(), Some("SVG"));
        assert_eq!(label("x.mmd").as_deref(), Some("Mermaid"));
        assert_eq!(label("x.dot").as_deref(), Some("DOT"));
        assert_eq!(label("x.GV").as_deref(), Some("DOT"));
        assert_eq!(label("x.txt"), None);
        assert!(by_path(None, &plugins).is_none(), "沒存過檔、也猜不出類型的文件沒有預覽");
        assert!(by_path(Some(Path::new("noext")), &plugins).is_none());
        let md = by_path(Some(Path::new("a.md")), &[]).unwrap();
        assert_eq!(md.label(), "Markdown");
        assert_ne!(
            md.signature(),
            by_path(Some(Path::new("a.csv")), &[]).unwrap().signature()
        );
    }

    #[test]
    fn the_chosen_file_type_wins_over_the_extension() {
        let label = |choice, path: Option<&str>, head: &str, plugins: &[Arc<Plugin>]| {
            resolve(choice, None, path.map(Path::new), head, plugins).map(|r| r.label())
        };
        let of = |ext: &str| {
            LangChoice::Named(syntax::language_for_name(&format!("x.{ext}")).unwrap().name)
        };
        let builtin = |choice, path, head| label(choice, path, head, &[]);
        let some = |s: &str| Some(s.to_owned());
        // 還沒存檔、沒有副檔名、副檔名不對：都以選的類型為準
        for path in [None, Some("noext"), Some("a.txt"), Some("a.csv")] {
            assert_eq!(builtin(of("md"), path, ""), some("Markdown"), "{path:?}");
            assert_eq!(builtin(of("json"), path, ""), some("JSON"), "{path:?}");
        }
        for (ext, name) in [("csv", "CSV"), ("tsv", "TSV"), ("mmd", "Mermaid"), ("dot", "DOT")] {
            assert_eq!(builtin(of(ext), None, ""), some(name));
            assert_eq!(builtin(of(ext), Some("a.md"), ""), some(name));
        }
        // 選了沒有預覽的類型或純文字：不退回副檔名
        assert_eq!(builtin(of("py"), Some("a.md"), ""), None);
        assert_eq!(builtin(LangChoice::Plain, Some("a.md"), ""), None);
        // 一個類型有好幾種格式：副檔名分得出來就用副檔名，否則看內容
        assert_eq!(builtin(of("toml"), Some("a.yaml"), "a = 1"), some("YAML"));
        assert_eq!(builtin(of("toml"), None, "# 註解\n[a]\nb = 1"), some("TOML"));
        assert_eq!(builtin(of("toml"), None, "url = \"http://x\""), some("TOML"));
        assert_eq!(builtin(of("toml"), None, "# 註解\na: 1"), some("YAML"));
        assert_eq!(builtin(of("toml"), None, "- a\n- b"), some("YAML"));
        assert_eq!(builtin(of("toml"), None, "cmd: a=b"), some("YAML"));
        let svg = "<?xml version=\"1.0\"?>\n<!-- <p> -->\n<svg width=\"1\"/>";
        assert_eq!(builtin(of("html"), None, svg), some("SVG"));
        assert_eq!(builtin(of("html"), None, "<p><svg/></p>"), None);
        // 使用者的外掛一樣優先於內建的，也能處理沒有內建預覽的類型
        let plugin = |exts: &str| {
            let source = format!("// @name 外掛\n// @extensions {exts}\n// @output text\n");
            vec![Arc::new(parse_plugin("p.js", &source).unwrap())]
        };
        assert_eq!(label(of("md"), None, "", &plugin("md")), some("外掛"));
        assert_eq!(label(of("py"), None, "", &plugin("py")), some("外掛"));
        assert_eq!(label(of("md"), Some("a.log"), "", &plugin("log")), some("Markdown"));
    }

    #[test]
    fn diagram_files_become_one_diagram_block_with_the_source_untouched() {
        // 內容像 Markdown 的圍欄也不會把圖切斷
        let text = "digraph {\n  a [label=\"```\"];\n\n  a -> b\n}\n";
        for (kind, lang) in [(Kind::Mermaid, "mermaid"), (Kind::Dot, "dot")] {
            let r = render(&Renderer::Builtin(kind), &format!("\u{feff}{text}"), None);
            let block = Block::Code {
                lang: lang.into(),
                text: text.into(),
            };
            assert_eq!(r, Rendered::Markdown(vec![block], Vec::new()));
            let empty = render(&Renderer::Builtin(kind), " \n", None);
            assert_eq!(empty, Rendered::Markdown(Vec::new(), Vec::new()));
        }
    }

    #[test]
    fn mermaid_front_matter_becomes_a_title_above_the_diagram() {
        let show = |text: &str| match render(&Renderer::Builtin(Kind::Mermaid), text, None) {
            Rendered::Markdown(blocks, _) => blocks,
            r => panic!("{r:?}"),
        };
        let code = |text: &str| Block::Code {
            lang: "mermaid".into(),
            text: text.into(),
        };
        let body = "flowchart TD\r\n  A --> B\r\n";
        let blocks = show(&format!(
            "---\r\ntitle: 流程 *一*\r\nconfig:\r\n  theme: forest\r\n---\r\n{body}"
        ));
        assert!(matches!(&blocks[0], Block::Heading(3, s) if plain(s) == "流程 *一*"));
        assert_eq!(blocks[1..], [code(body)]);
        // 沒有標題就只有圖；沒有結尾的 --- 不是 front matter，照原文交給繪圖器回報錯誤
        assert_eq!(show(&format!("---\nconfig: {{}}\n---\n{body}")), [code(body)]);
        assert_eq!(show("---\ntitle: x\n"), [code("---\ntitle: x\n")]);
    }

    /// `examples/files/preview/` 每種可預覽的類型都要有測試檔，而且都能預覽、有中文也有英文。
    #[test]
    fn there_is_a_sample_file_for_every_previewable_type() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
        let (plugins, _) = load_plugins(Some(&examples.join("previews")));
        let mut previewed = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(examples.join("files/preview")).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let renderer = by_path(Some(&path), &plugins)
                .unwrap_or_else(|| panic!("{} 沒有預覽", path.display()));
            let rendered = render(&renderer, &text, Some(&path));
            assert!(
                !matches!(rendered, Rendered::Error(_)),
                "{}：{rendered:?}",
                path.display()
            );
            assert!(text.contains(|c| ('一'..='龥').contains(&c)), "{}", path.display());
            assert!(text.contains(|c: char| c.is_ascii_alphabetic()), "{}", path.display());
            previewed.insert(renderer.label());
        }
        let builtin = [
            Kind::Markdown,
            Kind::Csv,
            Kind::Tsv,
            Kind::Json,
            Kind::Toml,
            Kind::Yaml,
            Kind::Svg,
            Kind::Mermaid,
            Kind::Dot,
        ];
        let expected = builtin
            .iter()
            .map(|kind| kind.label().to_owned())
            .chain(plugins.iter().map(|plugin| plugin.name.clone()));
        for name in expected {
            assert!(previewed.contains(&name), "「{name}」沒有測試檔");
        }
    }

    #[test]
    fn the_shipped_example_plugins_load_and_work() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/previews");
        let (plugins, messages) = load_plugins(Some(&dir));
        assert!(messages.is_empty(), "{messages:?}");
        let by_file = |f: &str| {
            Renderer::Plugin(
                plugins
                    .iter()
                    .find(|p| p.file == f)
                    .unwrap_or_else(|| panic!("{f}"))
                    .clone(),
            )
        };
        // 記錄檔 → 表格
        let r = render(
            &by_file("log-table.js"),
            "2026-11-02 12:00:01 INFO 啟動\n\n2026-11-02 12:00:05 ERROR 出錯 了\n沒有格式的一行\n",
            None,
        );
        let Rendered::Table { header, rows, .. } = r else {
            panic!("{r:?}")
        };
        assert_eq!(header, ["時間", "等級", "訊息"]);
        assert_eq!(rows[0], ["2026-11-02 12:00:01", "INFO", "啟動"]);
        assert_eq!(rows[1], ["2026-11-02 12:00:05", "ERROR", "出錯 了"]);
        assert_eq!(rows[2], ["", "", "沒有格式的一行"]);
        // INI → 樹
        let r = render(
            &by_file("ini-tree.js"),
            "; 註解\nname = 全域\n[db]\nhost = localhost\nport=5432\n\n[ui]\ntheme = dark\n",
            None,
        );
        let Rendered::Tree(v) = r else {
            panic!("{r:?}")
        };
        assert_eq!(v["name"], "全域");
        assert_eq!(v["db"]["port"], "5432");
        assert_eq!(v["ui"]["theme"], "dark");
        // 待辦 → Markdown
        let r = render(
            &by_file("todo-markdown.js"),
            "# 今天\nx 買牛奶\n寫程式\n",
            None,
        );
        let Rendered::Markdown(blocks, _) = r else {
            panic!("{r:?}")
        };
        assert!(matches!(&blocks[0], Block::Heading(1, s) if plain(s) == "今天"));
        let Block::List { items, .. } = &blocks[1] else {
            panic!("{blocks:?}")
        };
        assert!(matches!(&items[0][0], Block::Paragraph(s) if plain(s) == "☑ 買牛奶"));
        assert!(matches!(&items[1][0], Block::Paragraph(s) if plain(s) == "☐ 寫程式"));
        // JSON Lines → 表格：欄位取所有物件的聯集，不是物件或格式錯誤的行整行保留
        let jsonl = by_file("jsonl-table.js");
        let r = render(
            &jsonl,
            "\u{feff}{\"id\":1,\"msg\":\"甲\"}\r\n\r\n{\"id\":2,\"tags\":[\"x\",{\"b\":1,\"a\":null}],\"ok\":false}\r\n[1,2]\r\n{壞掉\r\n",
            None,
        );
        let Rendered::Table { header, rows, .. } = r else {
            panic!("{r:?}")
        };
        assert_eq!(header, ["行", "id", "msg", "tags", "ok", "其他內容"]);
        assert_eq!(rows[0], ["1", "1", "甲", "", "", ""]);
        assert_eq!(rows[1], ["3", "2", "", r#"["x",{"b":1,"a":null}]"#, "false", ""]);
        assert_eq!(rows[2], ["4", "", "", "", "", "[1,2]"]);
        assert_eq!(rows[3], ["5", "", "", "", "", "{壞掉"]);
        // 每一行都是物件就沒有「其他內容」欄；超過列數上限會標示截斷
        let many = "{\"toString\":1}\n".repeat(MAX_ROWS + 10);
        let Rendered::Table { header, rows, truncated } = render(&jsonl, &many, None) else {
            panic!()
        };
        assert_eq!(header, ["行", "toString"]);
        assert!(truncated && rows.len() == MAX_ROWS);
        // 副檔名對得上
        assert!(by_path(Some(Path::new("a.jsonl")), &plugins).is_some());
        assert!(by_path(Some(Path::new("a.ndjson")), &plugins).is_some());
        assert!(by_path(Some(Path::new("a.cfg")), &plugins).is_some());
        assert!(by_path(Some(Path::new("t.todo")), &plugins).is_some());
    }

    #[test]
    fn too_big_files_are_not_previewed() {
        let big = "a".repeat(MAX_BYTES + 1);
        let r = render(&Renderer::Builtin(Kind::Markdown), &big, None);
        assert!(matches!(r, Rendered::Error(e) if e.contains("5")));
    }

    #[test]
    fn plugin_folders_load_in_name_order_and_bad_files_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("b.js"),
            "// @extensions bb\n// @output text\nfunction preview(t){return t}",
        )
        .unwrap();
        std::fs::write(dir.path().join("a.js"), LOG_PLUGIN).unwrap();
        std::fs::write(dir.path().join("bad.js"), "// @output text\n").unwrap();
        std::fs::write(
            dir.path().join("note.txt"),
            "// @extensions x\n// @output text",
        )
        .unwrap();
        let (plugins, messages) = load_plugins(Some(dir.path()));
        assert_eq!(
            plugins.iter().map(|p| p.file.as_str()).collect::<Vec<_>>(),
            ["a.js", "b.js"]
        );
        assert_eq!(messages.len(), 1);
        assert!(
            messages[0].contains("bad.js") && messages[0].contains("@extensions"),
            "{messages:?}"
        );
        let (none, msgs) = load_plugins(Some(&dir.path().join("不存在")));
        assert!(none.is_empty() && msgs.is_empty());
        assert!(load_plugins(None).0.is_empty());
    }
}
