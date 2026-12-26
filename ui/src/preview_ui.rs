//! 預覽的畫面：把 [`Rendered`] 畫出來。模型與轉換在 [`crate::preview`]。

use crate::preview::{MAX_ROWS, Rendered};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use egui_kit_syntax::Kind as Tok;
use egui_kit_markdown::mono_font;
use feditor_core::i18n::t;
use feditor_core::tf;
use serde_json::Value;
use std::path::Path;

// Markdown 的畫面在共用的 `egui-kit-markdown`；這裡是 FEditor 自己的部分：
// 表格、樹、SVG，以及用編輯區的游標算出搜尋命中對應到預覽的哪裡。
pub use egui_kit_markdown::{HitTarget, LinkTarget, ScrollSync, classify_link, take_clicked_link};
#[cfg(test)]
pub use egui_kit_markdown::hits_seen;

/// 一段文字最多找幾處命中（避免病態的搜尋拖慢畫面）。
const MAX_MATCHES: usize = 5000;

/// 每個畫面在畫預覽之前呼叫：`Some((搜尋字串, 選項))` 是搜尋面板開著，`target` 是目前這一筆（沒有就不標）。
/// 同一個搜尋條件只編譯一次規則表達式。
pub fn set_search_highlight(
    ctx: &egui::Context,
    search: Option<(&str, feditor_core::search::SearchOptions)>,
    target: Option<HitTarget>,
) {
    type Cached = (String, feditor_core::search::SearchOptions, egui_kit_markdown::Matcher);
    let id = egui::Id::unique("preview_search_matcher");
    let matcher = search.filter(|(q, _)| !q.is_empty()).map(|(query, opts)| {
        if let Some((_, _, matcher)) = ctx
            .data(|d| d.get_temp::<Cached>(id))
            .filter(|c| c.0 == query && c.1 == opts)
        {
            return matcher;
        }
        let searcher = feditor_core::search::Searcher::new(query, opts).ok();
        let matcher: egui_kit_markdown::Matcher = std::sync::Arc::new(move |text: &str| {
            searcher.as_ref().map_or_else(Vec::new, |s| match_ranges(s, text))
        });
        ctx.data_mut(|d| d.insert_temp::<Cached>(id, (query.to_owned(), opts, matcher.clone())));
        matcher
    });
    egui_kit_markdown::set_search_highlight(ctx, matcher, target);
}

/// `text` 裡所有命中的位元組範圍（空的命中不算）。
fn match_ranges(searcher: &feditor_core::search::Searcher, text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while out.len() < MAX_MATCHES && pos <= text.len() {
        let Some(m) = searcher.find_next(text, pos) else {
            break;
        };
        if m.is_empty() {
            // 空的命中（例如規則 `a*`）：跳過它所在的那個字
            let step = text[m.end..].chars().next().map_or(1, char::len_utf8);
            pos = m.end + step;
            continue;
        }
        pos = m.end;
        out.push(m);
    }
    out
}

/// 目前這一區塊裡，第幾筆命中是目標（從 0 算）：`text` 是這個區塊的原文，`before` 是目前這一筆的起點（位元組）。
pub fn hit_index_in(searcher: &feditor_core::search::Searcher, text: &str, before: usize) -> usize {
    match_ranges(searcher, text).iter().take_while(|m| m.start < before).count()
}

/// 算出目前這一筆在預覽裡的位置。`lines` 是每個最上層區塊在原文的起始行（從 0 算）；
/// `current` 是編輯區目前這一筆（字元範圍）；沒有可對應的區塊（外掛轉出的預覽）回傳 `None`。
pub fn hit_target(
    buffer: &feditor_core::Buffer,
    lines: &[usize],
    current: &std::ops::Range<usize>,
    query: &str,
    opts: feditor_core::search::SearchOptions,
) -> Option<HitTarget> {
    if lines.is_empty() || current.start >= buffer.len_chars().max(1) {
        return None;
    }
    // 目前這一筆在第幾行：最後一個起點 <= 它的行
    let (mut lo, mut hi) = (0usize, buffer.line_count());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if buffer.line_start(mid) <= current.start {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let block = lines.partition_point(|&l| l <= lo).checked_sub(1)?;
    let from = buffer.line_start(lines[block].min(buffer.line_count().saturating_sub(1)));
    let to = lines
        .get(block + 1)
        .map_or(buffer.len_chars(), |&l| buffer.line_start(l.min(buffer.line_count())));
    if current.start < from || current.start > to.max(from) {
        return None;
    }
    let text = buffer.slice(from..to.max(from));
    let searcher = feditor_core::search::Searcher::new(query, opts).ok()?;
    let at = text.char_indices().nth(current.start - from).map_or(text.len(), |(b, _)| b);
    // 只算預覽看得到的字：網址之類在預覽裡沒有，不能算一筆
    let (flags, dests) = visible_flags(&text);
    if flags.get(at) == Some(&false) {
        // 命中在連結的網址裡：預覽看不到網址，改標整個連結（圖片的網址沒有對應的文字，不標）
        let links = dests.iter().filter(|d| !d.2);
        let n = links.clone().position(|d| d.0 <= at && at < d.1)?;
        return Some((block, n, true));
    }
    let (visible, before) = visible_text(&text, &flags, at);
    Some((block, hit_index_in(&searcher, &visible, before), false))
}

/// 原文裡預覽看不到的位元組（連結網址、參照式連結的定義、圍欄那一行）標成 `false`。
/// 另外回傳每個 `](網址)` 的範圍，以及它是不是圖片（`![](…)`）。
fn visible_flags(text: &str) -> (Vec<bool>, Vec<(usize, usize, bool)>) {
    let mut flags = vec![true; text.len()];
    let mut dests = Vec::new();
    let mut fence: Option<u8> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let trimmed = line.trim_start();
        let marker = trimmed.bytes().next().filter(|b| matches!(b, b'`' | b'~'));
        let is_fence = marker.is_some_and(|m| trimmed.bytes().take_while(|&b| b == m).count() >= 3);
        match (fence, marker) {
            (Some(open), Some(m)) if is_fence && open == m => {
                fence = None;
                flags[start..offset].fill(false);
                continue;
            }
            (Some(_), _) => continue, // 程式碼區塊裡的字都看得到
            (None, Some(m)) if is_fence => {
                fence = Some(m);
                flags[start..offset].fill(false);
                continue;
            }
            _ => {}
        }
        if trimmed.starts_with('[') && trimmed.contains("]:") {
            flags[start..offset].fill(false); // `[名稱]: 網址`
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        let mut brackets: Vec<bool> = Vec::new(); // 每個還沒關的 `[` 前面是不是 `!`
        while i < bytes.len() {
            match bytes[i] {
                b'[' => {
                    brackets.push(i > 0 && bytes[i - 1] == b'!');
                    i += 1;
                }
                b']' if bytes.get(i + 1) != Some(&b'(') => {
                    brackets.pop();
                    i += 1;
                }
                b'`' => {
                    // 行內程式碼：裡面的 `](` 是字，跳過整段
                    let n = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                    let mut j = i + n;
                    let mut closed = None;
                    while j < bytes.len() {
                        if bytes[j] == b'`' {
                            let m = bytes[j..].iter().take_while(|&&b| b == b'`').count();
                            if m == n {
                                closed = Some(j + m);
                                break;
                            }
                            j += m;
                        } else {
                            j += 1;
                        }
                    }
                    i = closed.unwrap_or(i + n);
                }
                b']' if bytes.get(i + 1) == Some(&b'(') => {
                    // `](網址 "標題")`：括號可以巢狀一層
                    let mut depth = 0;
                    let mut end = None;
                    for (k, &b) in bytes.iter().enumerate().skip(i + 1) {
                        match b {
                            b'(' => depth += 1,
                            b')' => {
                                depth -= 1;
                                if depth == 0 {
                                    end = Some(k + 1);
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    match end {
                        Some(e) => {
                            flags[start + i..start + e].fill(false);
                            dests.push((start + i, start + e, brackets.pop().unwrap_or(false)));
                            i = e;
                        }
                        None => i += 1,
                    }
                }
                _ => i += 1,
            }
        }
    }
    (flags, dests)
}

/// 原文裡預覽看得到的部分（看不到的地方換成一個分隔字元，命中不會跨過去），
/// 以及原文位元組位置 `at`（必須是看得到的）在這份文字裡的位置。
fn visible_text(text: &str, flags: &[bool], at: usize) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut mapped = None;
    let mut hidden = false;
    for (i, c) in text.char_indices() {
        if i == at {
            mapped = Some(out.len() + usize::from(hidden));
        }
        if flags[i] {
            if hidden {
                out.push('\u{1}');
                hidden = false;
            }
            out.push(c);
        } else {
            hidden = true;
        }
    }
    let mapped = mapped.unwrap_or(out.len());
    (out, mapped)
}

/// 樹裡一個陣列或物件一次畫幾個子項；其餘按「還有 N 項」再多顯示這麼多。
const TREE_LIMIT: usize = 300;
/// 畫出預覽內容。`base_dir` 是來源檔案所在的資料夾（Markdown 的圖片相對路徑以它為準），
/// `salt` 讓同時開著的多個預覽窗格互不干擾。
pub fn show(
    ui: &mut egui::Ui,
    rendered: &Rendered,
    base_dir: Option<&Path>,
    salt: u32,
    sync: &mut ScrollSync,
) {
    match rendered {
        Rendered::Markdown(blocks, _) => {
            egui_kit_markdown::show(ui, blocks, base_dir, salt, sync);
        }
        Rendered::Table {
            header,
            rows,
            truncated,
        } => table(ui, header, rows, *truncated, salt),
        Rendered::Tree(value) => {
            egui::ScrollArea::both()
                .id_salt(("preview_tree", salt))
                .auto_shrink([false, false])
                .show(ui, |ui| tree(ui, value, salt));
        }
        Rendered::Svg(svg) => svg_image(ui, svg, salt),
        Rendered::Text(text) => {
            egui::ScrollArea::both()
                .id_salt(("preview_text", salt))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mono = mono_font(ui, 0.9);
                    ui.add(
                        egui::Label::new(RichText::new(text).font(mono))
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                });
        }
        Rendered::Error(message) => {
            ui.add_space(8.0);
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
    }
}

// ── 表格 ────────────────────────────────────────────────────

fn table(ui: &mut egui::Ui, header: &[String], rows: &[Vec<String>], truncated: bool, salt: u32) {
    let columns = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(header.len());
    if columns == 0 {
        ui.label(RichText::new(t("（空的）")).weak());
        return;
    }
    egui::ScrollArea::horizontal()
        .id_salt(("preview_table_h", salt))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let note_h = if truncated { 22.0 } else { 0.0 };
            let max_h = (ui.available_height() - note_h).max(40.0);
            TableBuilder::new(ui)
                .id_salt(("preview_table", salt))
                .striped(true)
                .resizable(true)
                .max_scroll_height(max_h)
                .columns(Column::initial(140.0).at_least(40.0).clip(true), columns)
                .header(24.0, |mut h| {
                    for i in 0..columns {
                        h.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(header.get(i).map_or("", String::as_str))
                                        .strong(),
                                )
                                .truncate(),
                            );
                        });
                    }
                })
                .body(|body| {
                    body.rows(22.0, rows.len(), |mut row| {
                        let r = &rows[row.index()];
                        for i in 0..columns {
                            row.col(|ui| {
                                ui.add(
                                    egui::Label::new(r.get(i).map_or("", String::as_str))
                                        .truncate(),
                                );
                            });
                        }
                    });
                });
            if truncated {
                ui.label(RichText::new(tf!("只顯示前 {} 列", MAX_ROWS)).weak());
            }
        });
}

// ── 樹 ──────────────────────────────────────────────────────

fn tree(ui: &mut egui::Ui, root: &Value, salt: u32) {
    let colors = crate::theme::syntax_colors(ui.ctx(), ui.visuals().dark_mode);
    match root {
        Value::Object(_) | Value::Array(_) => children(ui, root, "", 0, salt, &colors),
        leaf => {
            leaf_row(ui, None, leaf, &colors);
        }
    }
}

fn children(
    ui: &mut egui::Ui,
    v: &Value,
    path: &str,
    depth: usize,
    salt: u32,
    colors: &[egui::Color32; 7],
) {
    let mut shown = 0;
    let total;
    // 使用者按過「還有 N 項」：這一層顯示到第幾項
    let limit_id = ui.scope_id().with(("preview_tree_limit", salt, path));
    let limit = ui.data(|d| d.get_temp::<usize>(limit_id)).unwrap_or(TREE_LIMIT);
    match v {
        Value::Object(map) => {
            total = map.len();
            for (k, c) in map.iter().take(limit) {
                node(ui, k, c, &format!("{path}/{k}"), depth, salt, colors);
                shown += 1;
            }
        }
        Value::Array(items) => {
            total = items.len();
            for (i, c) in items.iter().take(limit).enumerate() {
                node(
                    ui,
                    &i.to_string(),
                    c,
                    &format!("{path}/{i}"),
                    depth,
                    salt,
                    colors,
                );
                shown += 1;
            }
        }
        _ => return,
    }
    if total > shown {
        let more = RichText::new(tf!("…還有 {} 項", total - shown)).weak();
        if ui
            .add(egui::Label::new(more).sense(egui::Sense::click()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(t("按一下再多顯示一些"))
            .clicked()
        {
            ui.data_mut(|d| d.insert_temp(limit_id, limit + TREE_LIMIT));
        }
    }
}

fn node(
    ui: &mut egui::Ui,
    key: &str,
    v: &Value,
    path: &str,
    depth: usize,
    salt: u32,
    colors: &[egui::Color32; 7],
) {
    match v {
        Value::Object(map) => container(
            ui,
            key,
            &format!("{{{}}}", map.len()),
            v,
            path,
            depth,
            salt,
            colors,
        ),
        Value::Array(items) => container(
            ui,
            key,
            &format!("[{}]", items.len()),
            v,
            path,
            depth,
            salt,
            colors,
        ),
        leaf => leaf_row(ui, Some(key), leaf, colors),
    }
}

#[allow(clippy::too_many_arguments)]
fn container(
    ui: &mut egui::Ui,
    key: &str,
    size: &str,
    v: &Value,
    path: &str,
    depth: usize,
    salt: u32,
    colors: &[egui::Color32; 7],
) {
    let title = RichText::new(format!("{key}  {size}")).strong();
    egui::CollapsingHeader::new(title)
        .id_salt((salt, path))
        .default_open(depth < 1)
        .show(ui, |ui| children(ui, v, path, depth + 1, salt, colors));
}

fn leaf_row(ui: &mut egui::Ui, key: Option<&str>, v: &Value, colors: &[egui::Color32; 7]) {
    ui.horizontal(|ui| {
        if let Some(key) = key {
            ui.label(RichText::new(format!("{key}:")).strong());
        }
        let (text, tok) = match v {
            Value::String(s) => (clip(s), Tok::String),
            Value::Number(n) => (n.to_string(), Tok::Number),
            Value::Bool(b) => (b.to_string(), Tok::Keyword),
            _ => ("null".to_owned(), Tok::Keyword),
        };
        let mono = mono_font(ui, 0.9);
        ui.label(RichText::new(text).font(mono).color(colors[tok as usize]));
    });
}

/// 太長的字串只顯示前面一段（樹裡一行放不下整篇文章）。
fn clip(s: &str) -> String {
    let mut it = s.chars();
    let head: String = it.by_ref().take(200).collect();
    if it.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

// ── SVG ─────────────────────────────────────────────────────

fn svg_image(ui: &mut egui::Ui, svg: &str, salt: u32) {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    svg.hash(&mut hasher);
    let uri = format!("bytes://preview-svg-{salt}-{:016x}.svg", hasher.finish());
    let ctx = ui.ctx().clone();
    let current = egui::Id::unique(("preview_svg_uri", salt));
    let previous = ctx.data(|d| d.get_temp::<String>(current));
    if previous.as_deref() != Some(uri.as_str()) {
        // 內容換了：舊的圖從快取清掉，新的放進去
        if let Some(old) = previous {
            ctx.forget_image(&old);
        }
        ctx.include_bytes(uri.clone(), svg.as_bytes().to_vec());
        ctx.data_mut(|d| d.insert_temp(current, uri.clone()));
    }
    egui::ScrollArea::both()
        .id_salt(("preview_svg", salt))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail = ui.available_size();
            // 預設字級時縮到放得下窗格；Ctrl＋／－ 時依字級比例放大縮小，放大後超出的部分用捲軸看
            let ratio = egui::TextStyle::Body.resolve(ui.style()).size / crate::settings::DEFAULT_PREVIEW_FONT_SIZE;
            let fitted = egui::Image::new(uri.clone())
                .max_size(avail)
                .maintain_aspect_ratio(true)
                .load_and_calc_size(ui, avail);
            match fitted {
                Some(size) => {
                    ui.add(egui::Image::new(uri).fit_to_exact_size(size * ratio));
                }
                None => {
                    // 還在載入：先用原本的方式放著
                    ui.add(egui::Image::new(uri).max_size(avail).maintain_aspect_ratio(true));
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use feditor_core::search::{SearchOptions, Searcher};

    fn searcher(q: &str, opts: SearchOptions) -> Searcher {
        Searcher::new(q, opts).unwrap()
    }

    #[test]
    fn search_hits_are_found() {
        let s = searcher("repdf", SearchOptions::default());
        let text = "see [REPDF] and repdf, 再來一個 repdf。";
        let hits = match_ranges(&s, text);
        assert_eq!(hits.len(), 3, "不分大小寫");
        // 區分大小寫、完整單字
        let cs = SearchOptions { case_sensitive: true, ..Default::default() };
        assert_eq!(match_ranges(&searcher("repdf", cs), text).len(), 2);
        let ww = SearchOptions { whole_word: true, ..Default::default() };
        assert_eq!(match_ranges(&searcher("rep", ww), "rep repdf rep"), [0..3, 10..13]);
        // 空的命中（規則 a*）不算，也不會卡住
        let re = SearchOptions { regex: true, ..Default::default() };
        assert_eq!(match_ranges(&searcher("a*", re), "bbabb"), [2..3]);
        assert!(match_ranges(&searcher("x", SearchOptions::default()), "").is_empty());
    }

    #[test]
    fn the_current_hit_is_the_nth_match_inside_its_top_level_block() {
        use feditor_core::Buffer;
        let text = "foo\n\nbar foo\nbaz foo\n\nlast foo\n";
        let buf = Buffer::from_text(text);
        // 三個區塊：第 0 行、第 2 行、第 5 行開始
        let lines = [0usize, 2, 5];
        let opts = SearchOptions::default();
        let at = |needle: &str, nth: usize| {
            let start = text.match_indices(needle).nth(nth).unwrap().0;
            let c = text[..start].chars().count();
            c..c + needle.chars().count()
        };
        // foo 依序出現在：第 0 區塊 #0、第 1 區塊 #0 與 #1、第 2 區塊 #0
        assert_eq!(hit_target(&buf, &lines, &at("foo", 0), "foo", opts), Some((0, 0, false)));
        assert_eq!(hit_target(&buf, &lines, &at("foo", 1), "foo", opts), Some((1, 0, false)));
        assert_eq!(hit_target(&buf, &lines, &at("foo", 2), "foo", opts), Some((1, 1, false)));
        assert_eq!(hit_target(&buf, &lines, &at("foo", 3), "foo", opts), Some((2, 0, false)));
        // 沒有區塊資訊（外掛轉出的預覽）：不標
        assert_eq!(hit_target(&buf, &[], &at("foo", 0), "foo", opts), None);
    }

    #[test]
    fn text_the_preview_does_not_show_is_not_counted_as_a_hit() {
        use feditor_core::Buffer;
        // 連結網址裡也有 repdf：預覽只有「連結文字」和「行內程式碼」兩處
        let text = "[repdf](https://github.com/codemee/repdf), see `src/repdf/a.py` and (repdf)\n";
        let buf = Buffer::from_text(text);
        let opts = SearchOptions::default();
        let at = |nth: usize| {
            let start = text.match_indices("repdf").nth(nth).unwrap().0;
            start..start + 5
        };
        assert_eq!(hit_target(&buf, &[0], &at(0), "repdf", opts), Some((0, 0, false)));
        assert_eq!(hit_target(&buf, &[0], &at(1), "repdf", opts), Some((0, 0, true)), "網址裡的：改標第 0 個連結");
        assert_eq!(hit_target(&buf, &[0], &at(2), "repdf", opts), Some((0, 1, false)));
        assert_eq!(hit_target(&buf, &[0], &at(3), "repdf", opts), Some((0, 2, false)));
        // 程式碼區塊裡的 `](` 是字，不能被當成連結；參照式定義那一行預覽沒有
        let text = "```\n[a](x repdf)\n```\n";
        let buf = Buffer::from_text(text);
        let start = text.find("repdf").unwrap();
        assert_eq!(hit_target(&buf, &[0], &(start..start + 5), "repdf", opts), Some((0, 0, false)));
        let (flags, _) = visible_flags("[x]: https://repdf.example\nrepdf\n");
        assert!(!flags[8] && flags[28]);
    }

    #[test]
    fn links_go_to_the_browser_or_to_a_local_file_in_the_editor() {
        let base = Path::new("C:/docs");
        let kind = |u: &str| classify_link(u, Some(base));
        // 網址、信箱、其他協定：瀏覽器
        for u in [
            "https://example.com/a",
            "HTTP://EXAMPLE.COM",
            "mailto:me@x.org",
            "ftp://host/f",
            "tel:+886123",
            "vscode://file/x",
        ] {
            assert_eq!(kind(u), LinkTarget::Browser, "{u}");
        }
        // 相對路徑：以文件所在資料夾為準；去掉 #段落 與 ?查詢，還原 %20
        assert_eq!(kind("other.md"), LinkTarget::File(base.join("other.md")));
        assert_eq!(
            kind("sub/a%20b.md#section"),
            LinkTarget::File(base.join("sub/a b.md"))
        );
        assert_eq!(
            kind("./x.txt?raw=1"),
            LinkTarget::File(base.join("./x.txt"))
        );
        assert_eq!(kind("%E4%B8%AD.md"), LinkTarget::File(base.join("中.md")));
        // 絕對路徑與 file:// 網址：Windows 的磁碟機代號只在 Windows 上算絕對路徑，其他系統看 / 開頭的
        if cfg!(windows) {
            assert_eq!(
                kind("C:/data/n.txt"),
                LinkTarget::File(PathBuf::from("C:/data/n.txt"))
            );
            assert_eq!(
                kind("C:\\data\\n.txt"),
                LinkTarget::File(PathBuf::from("C:\\data\\n.txt"))
            );
            assert_eq!(
                kind("file:///C:/data/a%20b.txt"),
                LinkTarget::File(PathBuf::from("C:/data/a b.txt"))
            );
        } else {
            assert_eq!(
                kind("/etc/hosts"),
                LinkTarget::File(PathBuf::from("/etc/hosts"))
            );
            assert_eq!(
                kind("file:///home/me/a%20b.txt"),
                LinkTarget::File(PathBuf::from("/home/me/a b.txt"))
            );
        }
        // 文件內的段落連結與空連結
        assert_eq!(kind("#top"), LinkTarget::Anchor);
        assert_eq!(kind(""), LinkTarget::Anchor);
        assert_eq!(kind("#"), LinkTarget::Anchor);
        // 沒有文件所在資料夾（還沒存檔）：相對路徑原樣當成路徑
        assert_eq!(
            classify_link("a.md", None),
            LinkTarget::File(PathBuf::from("a.md"))
        );
    }

}
