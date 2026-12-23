//! 預覽的畫面：把 [`Rendered`] 畫出來。模型與轉換在 [`crate::preview`]。

use crate::preview::{Block, MAX_ROWS, Rendered, Span, SpanImage};
use crate::syntax::Kind as Tok;
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use feditor_core::i18n::t;
use feditor_core::tf;
use serde_json::Value;
use std::path::{Path, PathBuf};

// ───────── 搜尋命中的標示 ─────────
//
// 尋找面板開著、而且編輯區有「目前這一筆」時，預覽裡對應的那一處標上底色（和編輯區一樣只標這一筆）。
// 預覽沒有每個字在原文的位置，所以用「第幾筆」對應：目前這一筆所在的最上層區塊，
// 是那個區塊裡原文的第 k 筆，就標預覽這個區塊裡看得到的第 k 筆。
// 原文裡預覽看不到的地方（連結網址、參照式連結的定義、圍欄那一行）先排除再算；HTML 標籤與註解沒排除，
// 裡面剛好有命中時標的位置會差一筆。跨兩種樣式的命中（`foo**bar**` 搜 `foobar`）也找不到。

/// 一段文字最多找幾處命中（避免病態的搜尋拖慢畫面）。
const MAX_MATCHES: usize = 5000;
/// 目前這一筆的底色：半透明的黃，淺色與深色背景上都看得清楚字。
const HIGHLIGHT: egui::Color32 = egui::Color32::from_rgba_premultiplied(110, 85, 0, 110);

/// 目前這一筆：在第幾個最上層區塊、是那個區塊裡的第幾筆（從 0 算）。
/// 第三個值是 `true` 時，命中在連結的網址裡（預覽看不到網址）：第幾筆改成「第幾個連結」，標整個連結。
pub type HitTarget = (usize, usize, bool);

struct HighlightQuery {
    query: String,
    opts: feditor_core::search::SearchOptions,
    searcher: Option<std::sync::Arc<feditor_core::search::Searcher>>,
    target: Option<HitTarget>,
    /// 目標區塊裡到目前為止看過幾個連結，以及目前這個連結是不是目標。
    links_seen: std::sync::atomic::AtomicUsize,
    link_on: std::sync::atomic::AtomicBool,
    /// 正在畫的區塊就是目標所在的區塊。
    active: std::sync::atomic::AtomicBool,
    /// 目標區塊裡到目前為止看過幾筆。
    seen: std::sync::atomic::AtomicUsize,
}

fn highlight_id() -> egui::Id {
    egui::Id::unique("preview_search_highlight")
}

/// 每個畫面在畫預覽之前呼叫：`Some((搜尋字串, 選項))` 是搜尋面板開著，`target` 是目前這一筆（沒有就不標）。
/// 同一個搜尋條件只編譯一次規則表達式。
pub fn set_search_highlight(
    ctx: &egui::Context,
    search: Option<(&str, feditor_core::search::SearchOptions)>,
    target: Option<HitTarget>,
) {
    use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize}};
    let id = highlight_id();
    let Some((query, opts)) = search.filter(|(q, _)| !q.is_empty()) else {
        ctx.data_mut(|d| d.remove::<Arc<HighlightQuery>>(id));
        return;
    };
    let searcher = ctx
        .data(|d| d.get_temp::<Arc<HighlightQuery>>(id))
        .filter(|h| h.query == query && h.opts == opts)
        .map(|h| h.searcher.clone())
        .unwrap_or_else(|| feditor_core::search::Searcher::new(query, opts).ok().map(Arc::new));
    let h = Arc::new(HighlightQuery {
        query: query.to_owned(),
        opts,
        searcher,
        target,
        active: AtomicBool::new(false),
        seen: AtomicUsize::new(0),
        links_seen: AtomicUsize::new(0),
        link_on: AtomicBool::new(false),
    });
    ctx.data_mut(|d| d.insert_temp(id, h));
}

/// 開始畫最上層的第 `index` 個區塊。
fn begin_block(ctx: &egui::Context, index: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    if let Some(h) = ctx.data(|d| d.get_temp::<std::sync::Arc<HighlightQuery>>(highlight_id())) {
        h.active.store(h.target.is_some_and(|t| t.0 == index), Relaxed);
        h.seen.store(0, Relaxed);
        h.links_seen.store(0, Relaxed);
        h.link_on.store(false, Relaxed);
    }
}

/// 畫到一段連結文字：`new_run` 是它和前一段不是同一個連結（一個連結裡有粗體等樣式會切成好幾段）。
/// 回傳這個連結是不是目標（命中在它的網址裡），是的話整個連結都要標。
fn link_is_target(ui: &egui::Ui, new_run: bool) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let Some(h) = ui.ctx().data(|d| d.get_temp::<std::sync::Arc<HighlightQuery>>(highlight_id()))
    else {
        return false;
    };
    let (true, Some((_, k, true))) = (h.active.load(Relaxed), h.target) else {
        return false;
    };
    if new_run {
        h.link_on.store(h.links_seen.fetch_add(1, Relaxed) == k, Relaxed);
    }
    h.link_on.load(Relaxed)
}

/// 測試用：目前這個區塊到現在看過幾筆命中。
#[cfg(test)]
pub fn hits_seen(ctx: &egui::Context) -> Option<usize> {
    ctx.data(|d| d.get_temp::<std::sync::Arc<HighlightQuery>>(highlight_id()))
        .map(|h| h.seen.load(std::sync::atomic::Ordering::Relaxed))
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

/// 這一段文字裡，目前這一筆的位元組範圍（不是目標、或沒在標示就是空的）。
/// 不管是不是目標，都會把這段裡的命中算進「看過幾筆」，所以每一段可見的文字都要呼叫一次，順序和原文一樣。
fn take_hits(ui: &egui::Ui, text: &str) -> Vec<std::ops::Range<usize>> {
    use std::sync::atomic::Ordering::Relaxed;
    let Some(h) = ui.ctx().data(|d| d.get_temp::<std::sync::Arc<HighlightQuery>>(highlight_id()))
    else {
        return Vec::new();
    };
    let (Some(searcher), true, Some((_, k, false))) = (&h.searcher, h.active.load(Relaxed), h.target) else {
        return Vec::new();
    };
    let found = match_ranges(searcher, text);
    let first = h.seen.fetch_add(found.len(), Relaxed);
    found
        .into_iter()
        .enumerate()
        .filter(|(i, _)| first + i == k)
        .map(|(_, r)| r)
        .collect()
}
/// 依命中的範圍把 `text` 切成一段一段：`(文字, 是不是命中)`，接起來等於原文。
fn split_by_ranges<'a>(text: &'a str, ranges: &[std::ops::Range<usize>]) -> Vec<(&'a str, bool)> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in ranges {
        if r.start > at {
            out.push((&text[at..r.start], false));
        }
        out.push((&text[r.start..r.end], true));
        at = r.end;
    }
    if at < text.len() {
        out.push((&text[at..], false));
    }
    out
}

/// 位元組範圍換成字元範圍（排好的文字是用字元算位置的）。
fn to_char_ranges(text: &str, ranges: &[std::ops::Range<usize>]) -> Vec<std::ops::Range<usize>> {
    ranges
        .iter()
        .map(|r| {
            let a = text[..r.start].chars().count();
            a..a + text[r.start..r.end].chars().count()
        })
        .collect()
}

/// 在排好的文字（`galley`，左上角在 `origin`）裡替命中的字畫底色：每一列一塊，連續的字併成一塊。
/// 要在畫文字之前呼叫，底色才會在字的後面。
fn paint_highlights(
    painter: &egui::Painter,
    origin: egui::Pos2,
    galley: &egui::Galley,
    char_ranges: &[std::ops::Range<usize>],
) {
    if char_ranges.is_empty() {
        return;
    }
    let mut base = 0usize;
    for row in &galley.rows {
        let band = row.rect();
        let mut run: Option<(f32, f32)> = None;
        let mut flush = |run: &mut Option<(f32, f32)>| {
            if let Some((x0, x1)) = run.take() {
                let rect = egui::Rect::from_min_max(
                    egui::pos2(origin.x + x0, origin.y + band.min.y),
                    egui::pos2(origin.x + x1, origin.y + band.max.y),
                );
                painter.rect_filled(rect, 2.0, HIGHLIGHT);
            }
        };
        for (i, g) in row.glyphs.iter().enumerate() {
            let hit = char_ranges.iter().any(|r| r.contains(&(base + i)));
            if hit {
                let (x0, x1) = (row.pos.x + g.pos.x, row.pos.x + g.max_x());
                match run.as_mut() {
                    Some(r) => r.1 = x1,
                    None => run = Some((x0, x1)),
                }
            } else {
                flush(&mut run);
            }
        }
        flush(&mut run);
        base += row.glyphs.len() + usize::from(row.ends_with_newline);
    }
}

/// 樹裡一個陣列或物件最多展開幾個子項（其餘只顯示「還有 N 項」）。
const TREE_LIMIT: usize = 300;
/// 圖片檔太大就不顯示。
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// 預覽與編輯區同步捲動用的資料：預覽每一幀把自己的捲動狀態填進來，也從這裡接收「請捲到某處」的要求。
#[derive(Default, Clone, Debug)]
pub struct ScrollSync {
    /// 要求這一幀把預覽捲到這個位置（像素，從內容頂端算起）；畫面讀走之後清掉。
    pub set_offset: Option<f32>,
    /// 點了文件內的連結（#標題）之後，要捲到的位置；畫面讀走之後清掉，優先於同步捲動。
    pub anchor_jump: Option<f32>,
    /// 預覽目前的捲動位置（像素）。只有可以同步的預覽（原文的 Markdown）才會更新。
    pub offset: f32,
    /// 預覽可視區的高度（像素）。
    pub viewport_h: f32,
    /// 最上層每個區塊頂端的位置（像素，從內容頂端算起），最後一個是整份內容的高度；空的表示這個預覽沒辦法同步。
    pub tops: Vec<f32>,
}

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
            let mut area = egui::ScrollArea::vertical()
                .id_salt(("preview_md", salt))
                .auto_shrink([false, false]);
            if let Some(y) = sync.set_offset.take() {
                area = area.vertical_scroll_offset(y);
            }
            let mut tops = Vec::new();
            ui.ctx().data_mut(|d| d.insert_temp(heading_anchors_id(), HeadingAnchors::default()));
            let out = area.show(ui, |ui| {
                let origin = ui.cursor().top();
                ui.ctx().data_mut(|d| d.insert_temp(heading_anchors_id(), HeadingAnchors(Vec::new())));
                ui.ctx().data_mut(|d| d.insert_temp(content_top_id(), origin));
                ui.add_space(4.0);
                // 捲軸貼著窗格右邊，文字自己留右邊的空
                ui.set_max_width((ui.available_width() - 8.0).max(0.0));
                markdown(ui, blocks, base_dir, 0, Some((&mut tops, origin)));
                tops.push(ui.cursor().top() - origin); // 最後一個：整份內容的高度
            });
            sync.offset = out.state.clamped_offset().y;
            sync.viewport_h = out.inner_rect.height();
            sync.tops = tops;
            // 點了文件內的連結：找到對應的標題，下一幀捲過去
            if let Some(url) = ui.ctx().data_mut(|d| d.remove_temp::<String>(anchor_click_id())) {
                let anchors = ui.ctx().data(|d| d.get_temp::<HeadingAnchors>(heading_anchors_id())).unwrap_or_default();
                let top = ui.ctx().data(|d| d.get_temp::<f32>(content_top_id())).unwrap_or(0.0);
                if let Some(y) = find_heading(&anchors.0, &url) {
                    sync.anchor_jump = Some((y - top).max(0.0));
                    ui.ctx().request_repaint();
                }
            }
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

// ── Markdown ────────────────────────────────────────────────

fn markdown(
    ui: &mut egui::Ui,
    blocks: &[Block],
    base_dir: Option<&Path>,
    depth: usize,
    mut tops: Option<(&mut Vec<f32>, f32)>,
) {
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    for (i, block) in blocks.iter().enumerate() {
        // 最上層：記下每個區塊頂端的位置（相對內容頂端），同步捲動要用
        if let Some((tops, origin)) = tops.as_mut() {
            tops.push(ui.cursor().top() - *origin);
        }
        if depth == 0 {
            begin_block(ui.ctx(), i);
        }
        match block {
            Block::Heading(level, spans) => {
                let scale = [1.9, 1.6, 1.35, 1.2, 1.05, 1.0][usize::from(level.clamp(&1, &6) - 1)];
                // 標題前後都要留足空間：前面和上一段分開，後面不要黏著內容
                note_heading(ui, spans, ui.cursor().top());
                ui.add_space(if i == 0 { 4.0 } else { 14.0 });
                inline(ui, spans, Some(body * scale), true, base_dir);
                ui.add_space(4.0);
                if *level <= 2 {
                    ui.separator();
                }
                ui.add_space(8.0);
            }
            Block::Paragraph(spans) => {
                inline(ui, spans, None, false, base_dir);
                // 清單與引用裡的段落靠緊一點
                ui.add_space(if depth == 0 { 8.0 } else { 2.0 });
            }
            Block::Code { lang, text } if is_diagram(lang) => match crate::mermaid::render(ui.ctx(), &diagram_source(lang, text), ui.available_width(), diagram_scale(ui, lang), crate::mermaid::Look::from_visuals(ui.visuals())) {
                crate::mermaid::Drawn::Ready(diagram) => {
                    take_hits(ui, text); // 圖裡的字標不了，只算筆數
                    // 圖已經依這個寬度取樣成整數像素；貼在整數像素的位置，才不會被重新取樣而變糊
                    let (rect, response) = ui.allocate_exact_size(diagram.size, egui::Sense::click());
                    let rect = egui::emath::GuiRounding::round_to_pixels(rect, ui.pixels_per_point());
                    ui.painter().image(
                        diagram.texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                    diagram_menu(ui, rect, &response, lang, text);
                    ui.add_space(6.0);
                }
                crate::mermaid::Drawn::Busy(stale) => {
                    take_hits(ui, text);
                    // 還在背景畫：有之前的版本就先拿來頂著（縮到放得下），沒有就留一小塊空間寫「正在繪圖」
                    match stale {
                        Some(old) => {
                            let scale = (ui.available_width() / old.size.x).min(1.0);
                            let (rect, _) = ui.allocate_exact_size(old.size * scale, egui::Sense::hover());
                            ui.painter().image(
                                old.texture.id(),
                                rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                        }
                        None => {
                            ui.add_space(4.0);
                            ui.label(RichText::new(t("正在繪圖…")).weak());
                            ui.add_space(24.0);
                        }
                    }
                    ui.add_space(6.0);
                }
                crate::mermaid::Drawn::Failed(message) => {
                    // 畫不出來就顯示原文，並說明原因
                    code_block(ui, "", text);
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        if lang.eq_ignore_ascii_case("mermaid") { tf!("Mermaid 圖畫不出來：{}", message) } else { tf!("DOT 圖畫不出來：{}", message) },
                    );
                    ui.add_space(6.0);
                }
            },
            Block::Code { lang, text } => code_block(ui, lang, text),
            Block::Quote(inner) => {
                // 引用：前後空開，整塊淡底、左邊一條粗線，內容往右內縮，才一眼看得出是引用
                // 底色和左線都用強調色的淡色（不是灰），才不會和行內程式碼的灰底混在一起
                let (bar, fill) = {
                    let accent = ui.visuals().hyperlink_color;
                    (tint(accent, 150), tint(accent, 24))
                };
                ui.add_space(6.0);
                let background = ui.painter().add(egui::Shape::Noop);
                let r = ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        markdown(ui, inner, base_dir, depth + 1, None);
                        ui.add_space(2.0);
                    });
                });
                let rect = r.response.rect;
                ui.painter().set(
                    background,
                    egui::Shape::rect_filled(rect, egui::CornerRadius::same(4), fill),
                );
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(rect.min, egui::vec2(4.0, rect.height())),
                    egui::CornerRadius::same(2),
                    bar,
                );
                ui.add_space(10.0);
            }
            Block::List { start, items } => {
                for (n, item) in items.iter().enumerate() {
                    ui.horizontal_top(|ui| {
                        let marker = match start {
                            Some(s) => format!("{}.", s + n as u64),
                            None => "•".to_owned(),
                        };
                        ui.add_space(8.0 + 8.0 * depth.min(3) as f32);
                        // 符號的行高要和內文一樣（內文放寬了行距），不然兩者的位置會差一截
                        ui.label(RichText::new(marker).line_height(Some(body * LINE_SPACING)));
                        ui.vertical(|ui| markdown(ui, item, base_dir, depth + 1, None));
                    });
                    ui.add_space(2.0);
                }
                ui.add_space(4.0);
            }
            Block::Table { header, rows } => {
                md_table(ui, header, rows, depth, i, base_dir);
                ui.add_space(14.0);
            }
            Block::FrontMatter(fields) => {
                for (key, value) in fields {
                    take_hits(ui, key);
                    take_hits(ui, value);
                }
                front_matter(ui, fields)
            }
            Block::Math(tex) => display_math(ui, tex, i),
            Block::Rule => {
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
            }
            Block::Image(img) => {
                show_image(ui, img, base_dir, true);
                ui.add_space(6.0);
            }
        }
    }
}

/// 這個程式碼區塊的語言標籤是不是要畫成圖：`mermaid`，或 DOT（`dot`、`graphviz`、`gv`）。
fn is_diagram(lang: &str) -> bool {
    matches!(lang.to_ascii_lowercase().as_str(), "mermaid" | "dot" | "graphviz" | "gv")
}

/// 交給繪圖器的來源文字：DOT 帶上記號，繪圖器才知道要用哪一種轉換。
fn diagram_source(lang: &str, text: &str) -> String {
    if lang.eq_ignore_ascii_case("mermaid") {
        text.to_owned()
    } else {
        format!("{}{text}", crate::mermaid::DOT_PREFIX)
    }
}
/// 圖的放大倍率。圖的字級是固定的 14，跟著預覽字級放大縮小（Ctrl ＋／－ 時圖跟著變）；Mermaid 與 DOT 相同。
fn diagram_scale(ui: &egui::Ui, _lang: &str) -> f32 {
    egui::TextStyle::Body.resolve(ui.style()).size / 14.0
}

/// 一個段落的行內內容：每個樣式一段，接在一起自動換行。
fn inline(
    ui: &mut egui::Ui,
    spans: &[Span],
    size: Option<f32>,
    bold: bool,
    base_dir: Option<&Path>,
) {
    if spans.is_empty() {
        return;
    }
    // 行距：內文放寬一些，行內程式碼的灰底才不會上下黏在一起
    let em = size.unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()).size);
    let mut line_height = em * LINE_SPACING;
    if spans.iter().any(|s| s.math) {
        line_height += 2.0 * math_overhang(ui, spans, em, line_height);
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (si, s) in spans.iter().enumerate() {
            if s.math {
                inline_math(ui, &s.text, size, line_height);
                continue;
            }
            // 一段文字的樣式（命中標示時一段會切成好幾塊，每塊都要同樣的樣式）
            let styled = |text: &str| {
                let mut rich = RichText::new(text).line_height(Some(line_height));
                if let Some(size) = size {
                    rich = rich.size(size);
                }
                if bold || s.bold {
                    rich = rich.strong();
                }
                if s.italic {
                    rich = rich.italics();
                }
                if s.strike {
                    rich = rich.strikethrough();
                }
                rich
            };
            let mut rich = styled(&s.text);
            let hits = take_hits(ui, &s.text);
            let mut chip_h = 0.0;
            let mut marker_lh = 0.0;
            if s.code {
                // 標題裡的行內程式碼跟著標題的大小，其他的比內文略小
                // 灰底自己畫（圓角、只比字高一點），不用文字的底色（它會撐滿整個行高）
                let mono = size.map_or_else(|| mono_font(ui, 0.9), egui::FontId::monospace);
                chip_h = chip_height(&mono);
                marker_lh = line_height + 0.5;
                rich = rich.line_height(Some(marker_lh)).font(mono);
                if s.link.is_some() {
                    rich = rich.background_color(ui.visuals().code.bg_color);
                }
            }
            if let Some(img) = &s.image {
                show_image(ui, img, base_dir, false);
                continue;
            }
            if s.kbd {
                key_cap(ui, &s.text);
                continue;
            }
            let mut char_hits = to_char_ranges(&s.text, &hits);
            match &s.link {
                Some(url) => {
                    // 命中在這個連結的網址裡：整個連結都標
                    let prev = si.checked_sub(1).and_then(|p| spans[p].link.as_deref());
                    if link_is_target(ui, prev != Some(url.as_str())) {
                        char_hits = vec![0..s.text.chars().count()];
                    }
                    let link = link_label(ui, rich, &char_hits);
                    handle_link(ui, link, url, base_dir);
                }
                None if s.code => {
                    let fill = ui.visuals().code.bg_color;
                    let color = ui.visuals().text_color();
                    ui.add_space(CHIP_PAD_X);
                    let (pos, galley, response) = egui::Label::new(rich.color(color)).layout_in_ui(ui);
                    if ui.is_rect_visible(response.rect) {
                        // 一列一列畫（換行時前一列可能是空的，不能直接用整個標籤的範圍）
                        paint_chips(ui.painter(), pos, &galley, marker_lh, chip_h, fill);
                        paint_highlights(ui.painter(), pos, &galley, &char_hits);
                        ui.painter().galley(pos, galley, color);
                    }
                    ui.add_space(CHIP_PAD_X);
                }
                None if !hits.is_empty() => {
                    // 命中的字加底色：切成一塊一塊，接在一起照樣自動換行
                    for (piece, hit) in split_by_ranges(&s.text, &hits) {
                        let piece = styled(piece);
                        ui.label(if hit { piece.background_color(HIGHLIGHT) } else { piece });
                    }
                }
                None => {
                    ui.label(rich);
                }
            }
        }
    });
}

/// 畫一段連結文字（連結色加底線，可點）。底線自己畫：egui 的底線跟著每個字的字型基線走，
/// 中英文夾雜時（英文與備用的中文字型基線不同）底線會高低不齊，這裡每一列統一用同一個高度。
fn link_label(
    ui: &mut egui::Ui,
    rich: RichText,
    hits: &[std::ops::Range<usize>],
) -> egui::Response {
    let color = ui.visuals().hyperlink_color;
    let (pos, galley, response) = egui::Label::new(rich.color(color))
        .sense(egui::Sense::click())
        .layout_in_ui(ui);
    if ui.is_rect_visible(response.rect) {
        paint_highlights(ui.painter(), pos, &galley, hits);
        let stroke = egui::Stroke::new(1.0, color);
        for row in &galley.rows {
            let (Some(first), Some(last)) = (row.glyphs.first(), row.glyphs.last()) else {
                continue;
            };
            let base = row.glyphs.iter().map(|g| g.pos.y).fold(f32::MIN, f32::max);
            let y = pos.y + row.pos.y + base + 1.0;
            let x0 = pos.x + row.pos.x + first.pos.x;
            let x1 = pos.x + row.pos.x + last.max_x();
            ui.painter().hline(x0..=x1, y, stroke);
        }
        ui.painter().galley(pos, galley, color);
    }
    response
}

/// 在排好的文字裡替連結的字畫底線：每一列統一高度，連續的同一個連結畫成一條。
/// 回傳每一段連結的範圍與它是第幾個 `Span`（`cell_job` 一個 `Span` 一段文字），讓呼叫的人放上可以點的區域。
fn paint_link_underlines(
    painter: &egui::Painter,
    origin: egui::Pos2,
    galley: &egui::Galley,
    link_color: egui::Color32,
    spans: &[Span],
) -> Vec<(egui::Rect, usize)> {
    let stroke = egui::Stroke::new(1.0, link_color);
    // 每個字元屬於哪個連結（儲存格的文字沒有換行字元，字元順序與排好的字一一對應）
    let mut owner: Vec<Option<usize>> = Vec::new();
    for (k, section) in galley.job.sections.iter().enumerate() {
        let n = galley.job.text[section.byte_range.start.0..section.byte_range.end.0].chars().count();
        let is_link = spans.get(k).is_some_and(|s| s.link.is_some());
        owner.extend(std::iter::repeat(is_link.then_some(k)).take(n));
    }
    let mut runs = Vec::new();
    let mut index = 0;
    for row in &galley.rows {
        let start = index;
        index += row.glyphs.len();
        let link_of = |i: usize| owner.get(i).copied().flatten();
        let base = row
            .glyphs
            .iter()
            .enumerate()
            .filter(|(i, _)| link_of(start + i).is_some())
            .map(|(_, g)| g.pos.y)
            .fold(f32::MIN, f32::max);
        let y = origin.y + row.pos.y + base + 1.0;
        let shift = origin.to_vec2() + row.pos.to_vec2();
        let mut run: Option<(usize, egui::Rect)> = None;
        let mut flush = |run: &mut Option<(usize, egui::Rect)>| {
            if let Some((k, r)) = run.take() {
                painter.hline(r.left()..=r.right(), y, stroke);
                runs.push((r, k));
            }
        };
        for (i, g) in row.glyphs.iter().enumerate() {
            match link_of(start + i) {
                Some(k) => {
                    let r = g.logical_rect().translate(shift);
                    match run {
                        Some((cur, ref mut rect)) if cur == k => *rect = rect.union(r),
                        _ => {
                            flush(&mut run);
                            run = Some((k, r));
                        }
                    }
                }
                None => flush(&mut run),
            }
        }
        flush(&mut run);
    }
    runs
}
/// 數學式的圖畫在這個大小的字級上：獨立公式比內文略大。
const DISPLAY_MATH_SCALE: f32 = 1.2;

/// 獨立一行的數學式（`$$…$$`）：置中；太寬就左右捲動；有誤時顯示原文與原因。
fn display_math(ui: &mut egui::Ui, tex: &str, index: usize) {
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    let color = ui.visuals().text_color();
    // 公式是一張圖，標不到字：命中的是這個公式，就把整個公式墊上底色
    match crate::math::render(ui.ctx(), tex, true, body * DISPLAY_MATH_SCALE, color) {
        Ok(image) => {
            let hit = !take_hits(ui, tex).is_empty();
            ui.add_space(4.0);
            let draw = |ui: &mut egui::Ui| {
                let (rect, response) = ui.allocate_exact_size(image.size, egui::Sense::click());
                let rect = egui::emath::GuiRounding::round_to_pixels(rect, ui.pixels_per_point());
                if hit {
                    ui.painter().rect_filled(rect.expand(2.0), 3.0, HIGHLIGHT);
                }
                paint_math(ui.painter(), &image, rect);
                math_menu(ui, rect, &response, tex, true);
            };
            if image.size.x <= ui.available_width() {
                ui.vertical_centered(draw);
            } else {
                egui::ScrollArea::horizontal()
                    .id_salt(ui.scope_id().with(("display_math", index)))
                    .auto_shrink([false, true])
                    .show(ui, draw);
            }
            ui.add_space(8.0);
        }
        Err(message) => {
            code_block(ui, "", &format!("$$\n{tex}\n$$"));
            ui.colored_label(ui.visuals().error_fg_color, tf!("數學式有誤：{}", message));
            ui.add_space(6.0);
        }
    }
}

/// 這個字級的文字，在高 `line_height` 的一行裡，基線離行的上緣多遠（點）。
fn text_ascent(ui: &egui::Ui, em: f32, line_height: f32) -> f32 {
    let mut sample = egui::text::LayoutJob::default();
    sample.append(
        "x",
        0.0,
        egui::text::TextFormat {
            font_id: egui::FontId::new(em, egui::TextStyle::Body.resolve(ui.style()).family),
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(sample);
    galley.rows.first().map_or(em, |row| {
        row.pos.y + row.glyphs.first().map_or(em, |g| g.pos.y)
    })
}

/// 一段文字裡的行內公式比一行高時，每一行要加多高（上下各加這麼多），才放得下。
/// 一整段的每個項目（字和公式）都用同樣的行高，行內的字才不會因為某個項目比較高而錯開。
fn math_overhang(ui: &egui::Ui, spans: &[Span], em: f32, line_height: f32) -> f32 {
    let color = ui.visuals().text_color();
    let ascent = text_ascent(ui, em, line_height);
    let mut extra = 0.0_f32;
    for s in spans.iter().filter(|s| s.math) {
        if let Ok(image) = crate::math::render(ui.ctx(), &s.text, false, em, color) {
            let above = image.baseline - ascent;
            let below = (image.size.y - image.baseline) - (line_height - ascent);
            extra = extra.max(above).max(below);
        }
    }
    extra.max(0.0)
}

/// 行內公式往上提的量（字級的幾倍）。
const MATH_LIFT: f32 = 0.1;

/// 行內數學式（`$…$`）：圖放進一行文字裡，基線對齊旁邊的字。
/// `size` 是這段文字的字級（標題有自己的），`line_height` 是這一段統一的行高。
fn inline_math(ui: &mut egui::Ui, tex: &str, size: Option<f32>, line_height: f32) {
    let em = size.unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()).size);
    let color = ui.visuals().text_color();
    let image = match crate::math::render(ui.ctx(), tex, false, em, color) {
        Ok(image) => image,
        Err(message) => {
            // 畫不出來：照原文顯示（紅字），滑過去看原因
            let shown = ui.label(RichText::new(format!("${tex}$")).color(ui.visuals().error_fg_color));
            shown.on_hover_text(message.to_string());
            take_hits(ui, tex);
            return;
        }
    };
    let hit = !take_hits(ui, tex).is_empty();
    ui.add_space(2.0);
    // 項目的高度就是行高：和旁邊的字一樣高，排版時才會上緣對齊，基線位置因此是已知的
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(image.size.x, line_height),
        egui::Sense::click(),
    );
    // 實測比旁邊的字低一些（字型的上緣留白隨字級放大）：整體往上提
    let baseline_y = rect.top() + text_ascent(ui, em, line_height) - MATH_LIFT * em;
    let image_rect = egui::emath::GuiRounding::round_to_pixels(
        egui::Rect::from_min_size(egui::pos2(rect.left(), baseline_y - image.baseline), image.size),
        ui.pixels_per_point(),
    );
    if hit {
        ui.painter().rect_filled(image_rect.expand(1.0), 3.0, HIGHLIGHT);
    }
    paint_math(ui.painter(), &image, image_rect);
    math_menu(ui, image_rect, &response, tex, false);
    ui.add_space(2.0);
}
/// 把公式的圖畫在 rect。和一般圖片一樣用「帶貼圖的矩形」畫（不是直接丟網格）。
fn paint_math(painter: &egui::Painter, image: &crate::math::MathImage, rect: egui::Rect) {
    painter.add(egui::epaint::RectShape::filled(rect, egui::CornerRadius::ZERO, egui::Color32::WHITE).with_texture(image.texture.id(), image.uv));
}

/// 圖（Mermaid／DOT）的複製功能：滑鼠移到圖上時右上角出現複製按鈕，按一下展開清單，
/// 讓人看得出可以複製（右鍵仍然開得了同一份清單）。清單開著的時候按鈕一直留著。
fn diagram_menu(ui: &mut egui::Ui, rect: egui::Rect, response: &egui::Response, lang: &str, text: &str) {
    let copy_items = |ui: &mut egui::Ui| {
        if ui.button(if lang.eq_ignore_ascii_case("mermaid") { t("複製 Mermaid 原始碼") } else { t("複製 DOT 原始碼") }).clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.close();
        }
        if ui.button(t("複製文字")).clicked() {
            if let Some(plain) = crate::mermaid::plain_text(&diagram_source(lang, text)) {
                ui.ctx().copy_text(plain);
            }
            ui.close();
        }
        if ui.button(t("複製圖片")).clicked() {
            if let Some(image) = crate::mermaid::clipboard_image(&diagram_source(lang, text)) {
                ui.ctx().copy_image(image);
            }
            ui.close();
        }
        if ui.button(t("複製 SVG")).clicked() {
            if let Some(svg) = crate::mermaid::svg_text(&diagram_source(lang, text)) {
                ui.ctx().copy_text(svg);
            }
            ui.close();
        }
    };
    let save_items = |ui: &mut egui::Ui| {
        if ui.button(t("另存為 SVG…")).clicked() {
            ui.close();
            if let Some(svg) = crate::mermaid::svg_text(&diagram_source(lang, text)) {
                save_as(t("另存為 SVG"), "diagram.svg", t("SVG 圖檔"), "svg", svg.as_bytes());
            }
        }
        if ui.button(t("另存為 PNG…")).clicked() {
            ui.close();
            if let Some(png) = crate::mermaid::clipboard_image(&diagram_source(lang, text)).and_then(|i| png_bytes(&i)) {
                save_as(t("另存為 PNG"), "diagram.png", t("PNG 圖檔"), "png", &png);
            }
        }
    };
    // 右鍵：同一份清單，複製和另存放在一起
    response.context_menu(|ui| {
        copy_items(ui);
        ui.separator();
        save_items(ui);
    });
    // 圖的右上角並排兩個按鈕：左邊複製、右邊另存
    let (copy, save) = corner_buttons(ui, rect);
    hover_buttons(
        ui,
        rect,
        response.id,
        [
            HoverButton { key: "copy", rect: copy, icon: crate::icons::Icon::Copy, tip: t("複製這張圖（原始碼、文字、圖片、SVG）") },
            HoverButton { key: "save", rect: save, icon: crate::icons::Icon::Download, tip: t("另存這張圖（SVG、PNG 檔）") },
        ],
        [&copy_items, &save_items],
    );
}

/// 圖上的按鈕邊長與兩顆按鈕的間距。
const BUTTON_SIZE: f32 = 22.0;
const BUTTON_GAP: f32 = 4.0;

/// 按鈕外面那個半透明圓角框，比按鈕多出來的一圈。
const BUTTON_FRAME_PAD: f32 = 3.0;

/// 兩顆按鈕（左邊複製、右邊另存）的位置，圖、獨立公式、行內公式都用同一個規則：
/// - 右邊放得下：貼在 `rect`（圖或公式）的右上角外側，稍微往上提，跳出那一行；
/// - 右邊放不下（圖和窗格一樣寬，或被捲動切掉一截）：放在右上角的正上方，靠右對齊，整個框在圖外面。
fn corner_buttons(ui: &egui::Ui, rect: egui::Rect) -> (egui::Rect, egui::Rect) {
    let width = 2.0 * BUTTON_SIZE + BUTTON_GAP;
    let outside_x = rect.right() + 2.0 + BUTTON_FRAME_PAD;
    let limit = ui.clip_rect().right() - 4.0 - BUTTON_FRAME_PAD;
    let (x, y) = if outside_x + width <= limit {
        (outside_x, rect.top() - BUTTON_SIZE - BUTTON_FRAME_PAD + 4.0)
    } else {
        (rect.right().min(limit) - width, rect.top() - BUTTON_SIZE - BUTTON_FRAME_PAD - 1.0)
    };
    let copy = egui::Rect::from_min_size(egui::pos2(x, y), egui::Vec2::splat(BUTTON_SIZE));
    (copy, copy.translate(egui::vec2(BUTTON_SIZE + BUTTON_GAP, 0.0)))
}

/// 滑鼠移到圖上才出現的一顆按鈕。
struct HoverButton<'a> {
    /// 記「清單開著」用的名字，同一張圖上的按鈕不能重複。
    key: &'static str,
    rect: egui::Rect,
    icon: crate::icons::Icon,
    tip: &'a str,
}

/// 把像素圖編成 PNG 檔的內容。
fn png_bytes(image: &egui::ColorImage) -> Option<Vec<u8>> {
    let [w, h] = image.size();
    let raw: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let buffer = image::RgbaImage::from_raw(w as u32, h as u32, raw)?;
    let mut out = Vec::new();
    buffer.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

/// 跳出「另存新檔」交談窗，把內容寫進選的檔案。取消就什麼也不做；寫不進去時說明原因。
fn save_as(title: &str, default_name: &str, kind: &str, ext: &str, bytes: &[u8]) {
    let Some(path) = rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(default_name)
        .add_filter(kind, &[ext])
        .save_file()
    else {
        return;
    };
    if let Err(e) = std::fs::write(&path, bytes) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(title)
            .set_description(tf!("無法儲存檔案：{}", e))
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }
}

/// 滑鼠移到 `rect`（內容的範圍）上時，畫出 `buttons`；每顆按一下展開自己的清單（`items` 依序對應）。
/// 按鈕的範圍也算在「滑鼠在上面」裡，所以按鈕在內容外面時，滑鼠移過去的路上它們不會消失；
/// 任何一份清單開著的時候，按鈕一直留著。
fn hover_buttons<const N: usize>(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    buttons: [HoverButton; N],
    items: [&dyn Fn(&mut egui::Ui); N],
) {
    // 清單開著與否記在上一幀：按鈕要先畫出來才有 Response，所以只能看上一幀
    let open_key = |b: &HoverButton| id.with(("menu_open", b.key));
    let was_open = buttons
        .iter()
        .any(|b| ui.ctx().data(|d| d.get_temp::<bool>(open_key(b))).unwrap_or(false));
    let zone = rect.union(zone_of(&buttons));
    if !(was_open || ui.rect_contains_pointer(zone)) {
        return;
    }
    // 不透明的圓角框把按鈕包起來，底下的圖不會透出來和按鈕混在一起
    let frame = zone_of(&buttons).expand(BUTTON_FRAME_PAD);
    let visuals = ui.visuals();
    ui.painter().rect(
        frame,
        egui::CornerRadius::same(6),
        visuals.window_fill(),
        visuals.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    for (b, items) in buttons.iter().zip(items) {
        // 用 new_child 而不是 scope_builder：後者結束時會把按鈕占的空間算進版面，下面的內容會跟著往上跑
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(b.rect));
        let button = crate::icons::small_button(&mut child, b.icon, b.tip, true);
        let open = egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
            .show(|ui| items(ui))
            .is_some();
        ui.ctx().data_mut(|d| d.insert_temp(open_key(b), open));
    }
}

/// 這幾顆按鈕合起來的範圍。
fn zone_of(buttons: &[HoverButton]) -> egui::Rect {
    buttons.iter().fold(egui::Rect::NOTHING, |zone, b| zone.union(b.rect))
}

/// 數學式的複製與另存功能：滑鼠移到公式上時出現按鈕，按一下展開清單（右鍵仍然開得了同一份）。
/// `shown` 是公式實際畫出來的範圍；按鈕放在它的右上角外側，不蓋住公式。
/// 匯出的 SVG 與圖片是黑字（圖片白底），不跟著預覽的深淺色；`display` 是獨立公式。
fn math_menu(ui: &mut egui::Ui, shown: egui::Rect, response: &egui::Response, tex: &str, display: bool) {
    let copy_items = |ui: &mut egui::Ui| {
        if ui.button(t("複製 LaTeX 原始碼")).clicked() {
            ui.ctx().copy_text(tex.to_owned());
            ui.close();
        }
        if ui.button(t("複製圖片")).clicked() {
            if let Ok(image) = crate::math::export_image(tex, display) {
                ui.ctx().copy_image(image);
            }
            ui.close();
        }
        if ui.button(t("複製 SVG")).clicked() {
            if let Ok(svg) = crate::math::export_svg(tex, display) {
                ui.ctx().copy_text(svg);
            }
            ui.close();
        }
    };
    let save_items = |ui: &mut egui::Ui| {
        if ui.button(t("另存為 SVG…")).clicked() {
            ui.close();
            if let Ok(svg) = crate::math::export_svg(tex, display) {
                save_as(t("另存為 SVG"), "formula.svg", t("SVG 圖檔"), "svg", svg.as_bytes());
            }
        }
        if ui.button(t("另存為 PNG…")).clicked() {
            ui.close();
            if let Some(png) = crate::math::export_image(tex, display).ok().and_then(|i| png_bytes(&i)) {
                save_as(t("另存為 PNG"), "formula.png", t("PNG 圖檔"), "png", &png);
            }
        }
    };
    response.context_menu(|ui| {
        copy_items(ui);
        ui.separator();
        save_items(ui);
    });
    // 按鈕的位置和圖相同（見 `corner_buttons`）：左邊複製、右邊另存
    let (copy, save) = corner_buttons(ui, shown);
    hover_buttons(
        ui,
        shown,
        response.id,
        [
            HoverButton { key: "copy", rect: copy, icon: crate::icons::Icon::Copy, tip: t("複製這個公式（LaTeX、圖片、SVG）") },
            HoverButton { key: "save", rect: save, icon: crate::icons::Icon::Download, tip: t("另存這個公式（SVG、PNG 檔）") },
        ],
        [&copy_items, &save_items],
    );
}

/// 表格儲存格裡行內程式碼的行高：和一般文字一樣高（垂直位置才不會偏），多一點點用來辨認。
fn cell_marker_lh(body_size: f32) -> f32 {
    body_size * LINE_SPACING + 0.5
}

/// 行內程式碼灰底的左右多出來的寬度與圓角。
const CHIP_PAD_X: f32 = 3.0;
const CHIP_RADIUS: f32 = 3.0;

/// 行內程式碼的灰底高度：字型本身高度再多一點點。
fn chip_height(font: &egui::FontId) -> f32 {
    font.size * 1.25
}

/// 把排好的一段文字裡的「行內程式碼」畫上圓角灰底。這些字的行高被設成 `marker_lh`
/// （和一般文字的行高差一點點），靠這個認出來；灰底高度是 `chip_h`，不會撐滿整個行距。
fn paint_chips(
    painter: &egui::Painter,
    origin: egui::Pos2,
    galley: &egui::Galley,
    marker_lh: f32,
    chip_h: f32,
    fill: egui::Color32,
) {
    for row in &galley.rows {
        let mut run: Option<egui::Rect> = None;
        let mut flush = |run: &mut Option<egui::Rect>| {
            if let Some(r) = run.take() {
                painter.rect_filled(r.expand2(egui::vec2(CHIP_PAD_X, 0.0)), CHIP_RADIUS, fill);
            }
        };
        for g in &row.glyphs {
            if (g.line_height - marker_lh).abs() < 0.01 {
                let full = g.logical_rect().translate(origin.to_vec2() + row.pos.to_vec2());
                // 字在行高範圍的上半部（多出來的行距加在下面），所以灰底要對著字本身置中，
                // 不是對著整個行高置中（否則會往下掉）
                let center = egui::pos2(full.center().x, full.top() + g.font_height / 2.0);
                let r = egui::Rect::from_center_size(center, egui::vec2(full.width(), chip_h));
                run = Some(run.map_or(r, |a| a.union(r)));
            } else {
                flush(&mut run);
            }
        }
        flush(&mut run);
    }
}

/// 強調色加透明度（0–255），用在表格的斑馬紋與引用的底色。
fn tint(color: egui::Color32, alpha: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// 行高是字級的幾倍。
const LINE_SPACING: f32 = 1.6;

/// front matter：欄位名稱用顏色加粗，值和內文一樣大小。
fn front_matter(ui: &mut egui::Ui, fields: &[(String, String)]) {
    let colors = crate::theme::syntax_colors(ui.ctx(), ui.visuals().dark_mode);
    let key_color = colors[crate::syntax::Kind::Keyword as usize];
    let fill = ui.visuals().faint_bg_color;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let line_height = body.size * LINE_SPACING;
    egui::Frame::new()
        .fill(fill)
        .corner_radius(4)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (key, value) in fields {
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = ui.available_width();
                let text_color = ui.visuals().text_color();
                if !key.is_empty() {
                    job.append(
                        &format!("{key}:"),
                        0.0,
                        egui::TextFormat {
                            font_id: body.clone(),
                            color: key_color,
                            line_height: Some(line_height),
                            ..Default::default()
                        },
                    );
                }
                if !value.is_empty() {
                    let lead = if key.is_empty() { "" } else { " " };
                    job.append(
                        &format!("{lead}{value}"),
                        0.0,
                        egui::TextFormat {
                            font_id: body.clone(),
                            color: text_color,
                            line_height: Some(line_height),
                            ..Default::default()
                        },
                    );
                }
                ui.add(egui::Label::new(job));
            }
        });
    ui.add_space(10.0);
}

/// 預覽裡的等寬字型：大小依「內文」的字級換算（`scale` 倍），不用編輯器的字級——
/// 使用者把編輯器字級調大時，預覽裡的程式碼才不會比旁邊的內文大一截。
fn mono_font(ui: &egui::Ui, scale: f32) -> egui::FontId {
    egui::FontId::monospace(egui::TextStyle::Body.resolve(ui.style()).size * scale)
}

/// `<kbd>` 的文字：畫成一顆按鍵（小圓角框加淡底、等寬字）。
fn key_cap(ui: &mut egui::Ui, text: &str) {
    let (fill, stroke) = {
        let v = ui.visuals();
        (
            v.code.bg_color,
            egui::Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color),
        )
    };
    ui.add_space(2.0);
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(4)
        .inner_margin(egui::Margin {
            left: 5,
            right: 5,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            let mono = mono_font(ui, 0.8);
            ui.add(
                egui::Label::new(RichText::new(text).font(mono))
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
        });
    ui.add_space(2.0);
}

/// 表格儲存格的內容：全部串成一段排版文字，可以在指定的寬度裡自動換行
/// （連結只畫成連結的顏色，儲存格裡不能點）。
fn cell_job(ui: &egui::Ui, spans: &[Span], bold: bool, width: f32) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let (text_color, strong, link_color) = {
        let v = ui.visuals();
        (v.text_color(), v.strong_text_color(), v.hyperlink_color)
    };
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mono = mono_font(ui, 0.9);
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for s in spans {
        let mut format = TextFormat {
            font_id: if s.code || s.kbd {
                mono.clone()
            } else {
                body.clone()
            },
            color: if bold || s.bold { strong } else { text_color },
            italics: s.italic,
            line_height: Some(if s.code || s.kbd {
                cell_marker_lh(body.size)
            } else {
                body.size * LINE_SPACING
            }),
            ..Default::default()
        };
        if s.strike {
            format.strikethrough = egui::Stroke::new(1.0, format.color);
        }
        if s.link.is_some() {
            // 底線由 `paint_link_underlines` 畫（egui 的底線在中英夾雜時會高低不齊）
            format.color = link_color;
        }
        if s.math {
            job.append(&format!("${}$", s.text), 0.0, format);
        } else {
            job.append(&s.text, 0.0, format);
        }
    }
    job
}

/// 一個儲存格裡目前這一筆的字元範圍（`cell_job` 排出來的整段文字裡的位置；行內公式前後多了兩個 `$`）。
fn cell_hits(ui: &egui::Ui, spans: &[Span]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut offset = 0;
    for (si, s) in spans.iter().enumerate() {
        let lead = usize::from(s.math);
        for r in to_char_ranges(&s.text, &take_hits(ui, &s.text)) {
            out.push(offset + lead + r.start..offset + lead + r.end);
        }
        if let Some(url) = &s.link {
            let prev = si.checked_sub(1).and_then(|p| spans[p].link.as_deref());
            if link_is_target(ui, prev != Some(url.as_str())) {
                out.push(offset..offset + s.text.chars().count());
            }
        }
        offset += s.text.chars().count() + 2 * lead;
    }
    out
}

/// Markdown 表格。每一欄的寬度依內容決定（放得下就不換行），整張表放不下才把比較寬的欄按比例縮窄，
/// 超過的部分換行；再放不下就左右捲動。
fn md_table(
    ui: &mut egui::Ui,
    header: &[Vec<Span>],
    rows: &[Vec<Vec<Span>>],
    depth: usize,
    index: usize,
    base_dir: Option<&Path>,
) {
    let columns = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(header.len());
    if columns == 0 {
        return;
    }
    const PAD: f32 = 12.0;
    const MIN_COL: f32 = 64.0;
    let spacing = 16.0;
    // 每欄單行的寬度（取該欄所有儲存格最寬的）
    let font = egui::TextStyle::Body.resolve(ui.style());
    let natural_of = |ui: &egui::Ui, cell: &[Span]| -> f32 {
        let text: String = cell
            .iter()
            .filter(|s| !s.math)
            .map(|s| s.text.replace('\n', " "))
            .collect();
        // 數學式佔的寬度：畫出來的圖的寬度
        let text_color = ui.visuals().text_color();
        let formulas: f32 = cell
            .iter()
            .filter(|s| s.math)
            .filter_map(|s| crate::math::render(ui.ctx(), &s.text, false, font.size, text_color).ok())
            .map(|m| m.size.x + 4.0)
            .sum();
        // 圖片佔的寬度：有寫 width 就用它，沒寫就讀圖片檔頭的真實寬度
        let images: f32 = cell
            .iter()
            .filter_map(|s| s.image.as_ref())
            .map(|i| estimated_width(ui, i, base_dir) + 4.0)
            .sum();
        ui.painter()
            .layout_no_wrap(text, font.clone(), egui::Color32::WHITE)
            .size()
            .x
            + images
            + formulas
    };
    let mut widths: Vec<f32> = (0..columns)
        .map(|c| {
            let h = header.get(c).map_or(0.0, |cell| natural_of(ui, cell));
            let r = rows
                .iter()
                .filter_map(|row| row.get(c))
                .map(|cell| natural_of(ui, cell))
                .fold(0.0, f32::max);
            h.max(r) + PAD
        })
        .collect();
    let available = ui.available_width();
    let total = widths.iter().sum::<f32>() + spacing * (columns as f32 - 1.0);
    if total > available {
        // 只縮比最小欄寬還寬的部分，窄的欄（編號、短文字）保持原樣
        let excess: f32 = widths.iter().map(|w| (w - MIN_COL).max(0.0)).sum();
        let keep = if excess > 0.0 {
            (1.0 - (total - available) / excess).max(0.0)
        } else {
            1.0
        };
        for w in &mut widths {
            if *w > MIN_COL {
                *w = MIN_COL + (*w - MIN_COL) * keep;
            }
        }
    }
    // 每個儲存格的內容寬度（欄寬扣掉留白）與它在列裡的 x 位置：位置由欄寬算好，和內容無關，
    // 所以某個儲存格的內容再怎麼超出，也不會把同一列後面的欄位擠歪，各列的欄位永遠對齊
    let cell_widths: Vec<f32> = widths.iter().map(|w| w - PAD).collect();
    let mut cell_x = Vec::with_capacity(columns);
    let mut x = 0.0;
    for cw in &cell_widths {
        cell_x.push(x);
        x += cw + spacing;
    }
    let row_width = cell_widths.iter().sum::<f32>() + spacing * (columns as f32 - 1.0);
    // 斑馬紋要和行內程式碼的灰底分得出來：用強調色（連結色）加很淡的透明度，帶一點色調而不是灰
    let stripe = tint(ui.visuals().hyperlink_color, 22);
    // 表頭用明顯較深的底色，和下面的斑馬紋分得出來（斑馬紋從第二列開始，表頭下面的第一列不上色）
    let header_fill = tint(ui.visuals().hyperlink_color, 70);
    let code_bg = ui.visuals().code.bg_color;
    egui::ScrollArea::horizontal()
        .id_salt(ui.scope_id().with(("md_table_scroll", depth, index)))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            // 一列：每個儲存格放在固定的位置、固定的寬度、頂端對齊，列高就是最高的那一格；
            // 底色（斑馬紋）等排完才知道高度，事後補畫
            let draw_row = |ui: &mut egui::Ui, cells: &[&[Span]], row_id: usize, bold: bool, fill: Option<egui::Color32>| {
                let origin = ui.cursor().min;
                let background = ui.painter().add(egui::Shape::Noop);
                let mut height = 18.0_f32;
                // 儲存格內容上下留白：格線不會貼著字
                const CELL_PAD_Y: f32 = 4.0;
                // 左右留白：底色塊的邊緣不貼著文字
                const SIDE_PAD: f32 = 8.0;
                for (c, cw) in cell_widths.iter().enumerate() {
                    let cell = cells.get(c).copied().unwrap_or(&[]);
                    let top_left = egui::pos2(origin.x + SIDE_PAD + cell_x[c], origin.y + CELL_PAD_Y);
                    if cell.iter().any(|s| s.image.is_some() || s.math) {
                        // 有圖片的儲存格：用行內的排法（圖與字接在一起、放不下就換行），寬度固定
                        let rect = egui::Rect::from_min_size(top_left, egui::vec2(*cw, 10_000.0));
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        inline(&mut child, cell, None, bold, base_dir);
                        height = height.max(child.min_rect().height());
                    } else {
                        // 自己排好字（指定換行寬度）再畫在固定的位置：不靠標籤自己決定換行的位置
                        let galley = ui.painter().layout_job(cell_job(ui, cell, bold, *cw));
                        height = height.max(galley.size().y);
                        let body_size = egui::TextStyle::Body.resolve(ui.style()).size;
                        let chip_h = chip_height(&mono_font(ui, 0.9));
                        paint_chips(ui.painter(), top_left, &galley, cell_marker_lh(body_size), chip_h, code_bg);
                        paint_highlights(ui.painter(), top_left, &galley, &cell_hits(ui, cell));
                        let runs = paint_link_underlines(ui.painter(), top_left, &galley, ui.visuals().hyperlink_color, cell);
                        for (k, (rect, span)) in runs.into_iter().enumerate() {
                            if let Some(url) = &cell[span].link {
                                let id = ui.scope_id().with(("md_cell_link", depth, index, row_id, c, k));
                                let response = ui.interact(rect, id, egui::Sense::click());
                                handle_link(ui, response, url, base_dir);
                            }
                        }
                        ui.painter().galley(top_left, galley, egui::Color32::WHITE);
                    }
                }
                let (row_rect, _) = ui.allocate_exact_size(
                    egui::vec2(row_width + 2.0 * SIDE_PAD, height + 2.0 * CELL_PAD_Y),
                    egui::Sense::hover(),
                );
                // 欄與欄之間的短直線：每一列各畫各的、上下不相連（橫向已經有斑馬紋區分）
                let line = ui.visuals().widgets.noninteractive.bg_stroke.color.gamma_multiply(0.7);
                for x in cell_x.iter().skip(1) {
                    let x = row_rect.left() + SIDE_PAD + x - spacing / 2.0;
                    ui.painter().line_segment(
                        [egui::pos2(x, row_rect.top() + 3.0), egui::pos2(x, row_rect.bottom() - 3.0)],
                        egui::Stroke::new(1.0, line),
                    );
                }
                if let Some(fill) = fill {
                    ui.painter().set(
                        background,
                        egui::Shape::rect_filled(
                            row_rect.expand2(egui::vec2(0.0, 2.0)),
                            3.0,
                            fill,
                        ),
                    );
                }
            };
            let head: Vec<&[Span]> = header.iter().map(Vec::as_slice).collect();
            draw_row(ui, &head, 0, true, Some(header_fill));
            for (n, row) in rows.iter().enumerate() {
                let cells: Vec<&[Span]> = row.iter().map(Vec::as_slice).collect();
                draw_row(ui, &cells, n + 1, false, (n % 2 == 1).then_some(stripe));
            }
        });
}

/// 連結點下去要做什麼。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// 網址、信箱等：交給預設的瀏覽器（或作業系統對應的程式）。
    Browser,
    /// 本機的檔案或資料夾：在編輯器開啟。
    File(PathBuf),
    /// 同一份文件裡的段落（`#標題`）。
    Anchor,
}

fn anchor_click_id() -> egui::Id {
    egui::Id::unique("preview_anchor_click")
}

/// 標題的錨點名稱（比照 GitHub）：轉小寫，空白變成 -，只留文字、數字、-、_。
/// 連續的 - 併成一個、頭尾的去掉，所以 1.-標題 與 1--標題 都對得上。
fn heading_slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
        } else if c == '-' || c.is_whitespace() {
            if !out.ends_with('-') {
                out.push('-');
            }
        }
    }
    out.trim_matches('-').to_owned()
}

fn content_top_id() -> egui::Id {
    egui::Id::unique("preview_md_content_top")
}

fn heading_anchors_id() -> egui::Id {
    egui::Id::unique("preview_heading_anchors")
}

/// 這一幀畫出來的標題：（錨點名稱, 位置）。位置是畫面座標的 y，`show` 再換成從內容頂端算起的距離。
#[derive(Clone, Default)]
struct HeadingAnchors(Vec<(String, f32)>);

/// 記下一個標題的位置（引用、清單裡的標題也算）。
fn note_heading(ui: &egui::Ui, spans: &[Span], y: f32) {
    let text: String = spans.iter().filter(|s| s.image.is_none()).map(|s| s.text.as_str()).collect();
    let slug = heading_slug(&text);
    ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<HeadingAnchors>(heading_anchors_id()).0.push((slug, y)));
}

/// 連結（`#錨點`）指到的標題位置；同名的標題依序是 `名稱`、`名稱-1`、`名稱-2`…
fn find_heading(anchors: &[(String, f32)], url: &str) -> Option<f32> {
    let wanted = heading_slug(&percent_decode(url.trim().trim_start_matches('#')));
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (slug, y) in anchors {
        let n = seen.entry(slug.as_str()).or_insert(0);
        let unique = if *n == 0 { slug.clone() } else { format!("{slug}-{n}") };
        *n += 1;
        if unique == wanted {
            return Some(*y);
        }
    }
    None
}

/// 連結的互動：游標、提示，以及點下去要做什麼（網址交給瀏覽器、本機檔案與文件內的連結交給預覽窗格處理）。
fn handle_link(ui: &egui::Ui, link: egui::Response, url: &str, base_dir: Option<&Path>) {
    let target = classify_link(url, base_dir);
    let link = link.on_hover_cursor(egui::CursorIcon::PointingHand);
    let link = match &target {
        LinkTarget::Browser => link.on_hover_text(url),
        LinkTarget::File(path) => link.on_hover_text(path.display().to_string()),
        LinkTarget::Anchor => link,
    };
    match target {
        LinkTarget::Browser => {
            if link.clicked() || link.middle_clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
        LinkTarget::File(_) => {
            if link.clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(link_click_id(), url.to_owned()));
            }
        }
        LinkTarget::Anchor => {
            if link.clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(anchor_click_id(), url.to_owned()));
            }
        }
    }
}
fn link_click_id() -> egui::Id {
    egui::Id::unique("preview_link_click")
}

/// 這一幀有沒有點到「要在編輯器開啟的」連結；有的話回傳連結文字，並清掉記錄。
pub fn take_clicked_link(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(link_click_id()))
}

/// 百分號編碼還原（`%20` → 空白、`%E4%B8%AD` → 中）。
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len() + 0
            && hex(bytes[i + 1]).is_some()
            && hex(bytes[i + 2]).is_some()
        {
            out.push((hex(bytes[i + 1]).unwrap() * 16 + hex(bytes[i + 2]).unwrap()) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 判斷連結點下去該做什麼：`http`、`https`、`mailto` 與其他有協定的連結交給瀏覽器；`file://`、
/// 絕對路徑與相對路徑（以文件所在資料夾為準，去掉 `#段落` 與 `?查詢`）是本機檔案；只有 `#段落` 的是文件內的連結。
pub fn classify_link(url: &str, base_dir: Option<&Path>) -> LinkTarget {
    let url = url.trim();
    if url.is_empty() || url.starts_with('#') {
        return LinkTarget::Anchor;
    }
    let lower = url.to_ascii_lowercase();
    let path_text = if let Some(rest) = lower.strip_prefix("file://") {
        // file:///C:/a/b.txt → C:/a/b.txt；file:///home/a → /home/a；file://host/share 不處理（當成本機路徑的一部分）
        let rest = &url[url.len() - rest.len()..];
        let rest = rest
            .strip_prefix('/')
            .filter(|r| r.chars().nth(1) == Some(':'))
            .unwrap_or(rest);
        rest.to_owned()
    } else {
        // 協定：兩個以上的字母加冒號（排除 Windows 的磁碟機代號 C:\ 或 C:/）
        let scheme_len = url.find(':').filter(|&i| {
            i >= 2
                && url[..i]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        });
        if scheme_len.is_some() {
            return LinkTarget::Browser;
        }
        url.to_owned()
    };
    let without_extras = path_text.split(['#', '?']).next().unwrap_or("");
    if without_extras.is_empty() {
        return LinkTarget::Anchor;
    }
    let p = PathBuf::from(percent_decode(without_extras));
    LinkTarget::File(if p.is_absolute() {
        p
    } else {
        base_dir.map(|d| d.join(&p)).unwrap_or(p)
    })
}
/// 圖片在檔案系統上的位置：相對路徑以文件所在資料夾為準；遠端網址（`http(s)`、`data:`）不讀，回傳 `None`。
fn local_path(url: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:") {
        return None;
    }
    let p = PathBuf::from(url.replace("%20", " "));
    Some(if p.is_absolute() {
        p
    } else {
        base_dir.map(|d| d.join(&p)).unwrap_or(p)
    })
}

/// 圖片檔的像素寬度（只讀檔頭，結果快取；SVG 等讀不出來的回傳 `None`）。
fn pixel_width(ctx: &egui::Context, path: &Path) -> Option<f32> {
    let key = egui::Id::unique(("preview_image_width", path.to_path_buf()));
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<u32>>(key)) {
        return cached.map(|w| w as f32);
    }
    let width = image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.into_dimensions().ok())
        .map(|(w, _)| w);
    ctx.data_mut(|d| d.insert_temp(key, width));
    width.map(|w| w as f32)
}

/// 估計一張圖放進表格欄位時佔多寬（用來決定欄寬）：`<img>` 有寫 `width` 就用它，
/// 否則用圖片檔真實的寬度（最多 240），讀不到的先當 64。
fn estimated_width(ui: &egui::Ui, img: &SpanImage, base_dir: Option<&Path>) -> f32 {
    if let Some(w) = img.width {
        return w;
    }
    let path = local_path(img.url_for(ui.visuals().dark_mode), base_dir);
    path.and_then(|p| pixel_width(ui.ctx(), &p))
        .map_or(64.0, |w| w.min(240.0))
}

/// 畫一張圖片（獨立成段的或行內的）。只讀本機檔案（相對路徑以文件所在資料夾為準），不連網路；
/// `<picture>` 依目前是深色還是淺色主題挑圖（和 GitHub 一樣）；`<img>` 的 `width`／`height` 有寫就照著縮放
///（常見的 24 像素圖示），沒寫就用原本的大小。**最寬不會超過所在的版面寬度**（表格儲存格裡就是欄寬）：
/// 圖片比儲存格寬的話，那一列後面的欄位會被擠歪，各列的欄位就對不齊。讀不到的圖顯示成「[圖片] 說明」。
fn show_image(ui: &mut egui::Ui, img: &SpanImage, base_dir: Option<&Path>, block: bool) {
    let url = img.url_for(ui.visuals().dark_mode);
    let uri = local_path(url, base_dir).and_then(|p| include_file(ui.ctx(), &p));
    match uri {
        Some(uri) => {
            // 行內圖片不能用 available_width（那是這一行剩下的寬度，接近行尾時很小），要用整個版面的寬度
            let avail = if block {
                ui.available_width()
            } else {
                ui.max_rect().width()
            }
            .max(8.0);
            let image = egui::Image::new(uri);
            let image = match (img.width, img.height) {
                (Some(w), Some(h)) => {
                    let k = (avail / w).min(1.0);
                    image.fit_to_exact_size(egui::vec2(w * k, h * k))
                }
                (Some(w), None) => image.fit_to_exact_size(egui::vec2(w.min(avail), 4096.0)),
                (None, Some(h)) => image.fit_to_exact_size(egui::vec2(avail.min(4096.0), h)),
                (None, None) => image.max_width(avail).max_height(480.0),
            };
            ui.add(image);
        }
        None => {
            let label = if img.alt.is_empty() {
                url
            } else {
                img.alt.as_str()
            };
            ui.label(RichText::new(tf!("[圖片] {}", label)).weak());
        }
    }
}
/// 把本機圖片檔讀進 egui 的圖片快取（只讀一次），回傳可以給 `Image` 用的位址。
fn include_file(ctx: &egui::Context, path: &Path) -> Option<String> {
    let uri = format!(
        "bytes://preview-file/{}",
        path.to_string_lossy().replace('\\', "/")
    );
    let flag = egui::Id::unique(("preview_file_loaded", &uri));
    if ctx.data(|d| d.get_temp::<bool>(flag)).is_none() {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > MAX_IMAGE_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        ctx.include_bytes(uri.clone(), bytes);
        ctx.data_mut(|d| d.insert_temp(flag, true));
    }
    Some(uri)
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
    match v {
        Value::Object(map) => {
            total = map.len();
            for (k, c) in map.iter().take(TREE_LIMIT) {
                node(ui, k, c, &format!("{path}/{k}"), depth, salt, colors);
                shown += 1;
            }
        }
        Value::Array(items) => {
            total = items.len();
            for (i, c) in items.iter().take(TREE_LIMIT).enumerate() {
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
        ui.label(RichText::new(tf!("…還有 {} 項", total - shown)).weak());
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

/// 程式碼區塊：灰底、等寬字。
/// `lang` 是圍欄後面標的語言（```rust）；認得的話依編輯區的配色上色。
fn code_block(ui: &mut egui::Ui, lang: &str, text: &str) {
    let fill = ui.visuals().code.bg_color;
    let language = fence_language(lang);
    egui::Frame::new()
        .fill(fill)
        .corner_radius(4)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mono = mono_font(ui, 0.9);
            let plain = ui.visuals().text_color();
            let hits = to_char_ranges(text, &take_hits(ui, text));
            // 有要標的才自己畫（要先畫底色）；平常用標籤，才選得到字、複製得到
            let show = |ui: &mut egui::Ui, label: egui::Label| {
                if hits.is_empty() {
                    ui.add(label);
                } else {
                    let (pos, galley, response) = label.layout_in_ui(ui);
                    if ui.is_rect_visible(response.rect) {
                        paint_highlights(ui.painter(), pos, &galley, &hits);
                        ui.painter().galley(pos, galley, plain);
                    }
                }
            };
            match language {
                Some(language) => {
                    let colors = crate::theme::syntax_colors(ui.ctx(), ui.visuals().dark_mode);
                    let job = highlighted_job(language, text, &mono, plain, &colors);
                    show(ui, egui::Label::new(job));
                }
                None => show(ui, egui::Label::new(RichText::new(text).font(mono))),
            }
        });
    ui.add_space(6.0);
}

/// 圍欄標的語言名稱 → 語法：先比對語言名稱（不分大小寫），再當副檔名／別名找（rs、py、js、sh…）。
fn fence_language(lang: &str) -> Option<&'static crate::syntax::Language> {
    // 圍欄的資訊字串可能帶其他東西（```rust,ignore、```js {1,3}）：只取第一個字
    let word = lang
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
        .next()
        .unwrap_or("")
        .trim();
    if word.is_empty() {
        return None;
    }
    crate::syntax::all_languages()
        .into_iter()
        .find(|l| l.name.eq_ignore_ascii_case(word))
        .or_else(|| crate::syntax::language_for_name(word))
        .or_else(|| {
            // 圍欄常寫全名或別名（```powershell、```typescript、```csharp），換成對應的副檔名再找
            let ext = match word.to_ascii_lowercase().as_str() {
                "powershell" | "pwsh" | "shell" | "console" | "terminal" | "shellscript" => "sh",
                "typescript" => "ts",
                "javascript" | "node" => "js",
                "python" | "python3" => "py",
                "csharp" | "c#" => "cs",
                "c++" => "cpp",
                "golang" => "go",
                "kotlin" => "kt",
                "yaml" => "yml",
                "xhtml" => "html",
                "markdown" => "md",
                _ => return None,
            };
            crate::syntax::language_for_name(&format!("x.{ext}"))
        })
}

/// 把程式碼依語法上色，排成一份可以直接顯示的文字。
fn highlighted_job(
    language: &crate::syntax::Language,
    text: &str,
    font: &egui::FontId,
    plain: egui::Color32,
    colors: &[egui::Color32; 7],
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut state = crate::syntax::State::default();
    let body = text.strip_suffix('\n').unwrap_or(text);
    for (n, line) in body.split('\n').enumerate() {
        if n > 0 {
            job.append("\n", 0.0, egui::TextFormat::simple(font.clone(), plain));
        }
        let (spans, end) = crate::syntax::highlight_line(language, line, state);
        state = end;
        let chars: Vec<char> = line.chars().collect();
        let mut kinds = vec![crate::syntax::Kind::Plain; chars.len()];
        for (range, kind) in spans {
            for k in kinds.iter_mut().take(range.end).skip(range.start) {
                *k = kind;
            }
        }
        // 同一種顏色連續的字合成一段
        let mut i = 0;
        while i < chars.len() {
            let kind = kinds[i];
            let mut j = i;
            while j < chars.len() && kinds[j] == kind {
                j += 1;
            }
            let color = match kind {
                crate::syntax::Kind::Plain => plain,
                k => colors[k as usize],
            };
            let piece: String = chars[i..j].iter().collect();
            job.append(&piece, 0.0, egui::TextFormat::simple(font.clone(), color));
            i = j;
        }
    }
    job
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
    use feditor_core::search::{SearchOptions, Searcher};

    fn searcher(q: &str, opts: SearchOptions) -> Searcher {
        Searcher::new(q, opts).unwrap()
    }

    #[test]
    fn search_hits_are_found_split_and_converted_to_char_positions() {
        let s = searcher("repdf", SearchOptions::default());
        let text = "see [REPDF] and repdf, 再來一個 repdf。";
        let hits = match_ranges(&s, text);
        assert_eq!(hits.len(), 3, "不分大小寫");
        let pieces = split_by_ranges(text, &hits);
        assert_eq!(pieces.iter().map(|p| p.0).collect::<String>(), text, "接起來等於原文");
        assert_eq!(
            pieces.iter().filter(|p| p.1).map(|p| p.0).collect::<Vec<_>>(),
            ["REPDF", "repdf", "repdf"]
        );
        // 中文在前面：字元位置不是位元組位置
        let chars = to_char_ranges(text, &hits);
        let all: Vec<char> = text.chars().collect();
        for r in chars {
            assert_eq!(
                all[r].iter().collect::<String>().to_lowercase(),
                "repdf",
                "字元範圍對得上"
            );
        }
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
    fn code_fence_languages_are_found_and_colored() {
        for name in ["rust", "Rust", "rs", "python", "py", "js", "rust,ignore"] {
            assert!(fence_language(name).is_some(), "{name}");
        }
        assert!(fence_language("").is_none());
        assert!(fence_language("no-such-language").is_none());
        let lang = fence_language("rust").unwrap();
        let colors = [
            egui::Color32::GRAY,
            egui::Color32::GREEN,
            egui::Color32::YELLOW,
            egui::Color32::BLUE,
            egui::Color32::RED,
            egui::Color32::WHITE,
            egui::Color32::BLACK,
        ];
        let font = egui::FontId::monospace(12.0);
        let job = highlighted_job(lang, "fn main() {}\n// 註解\n", &font, egui::Color32::LIGHT_GRAY, &colors);
        assert_eq!(job.text, "fn main() {}\n// 註解", "文字不能增減（尾端換行除外）");
        let has = |c| job.sections.iter().any(|s| s.format.color == c);
        assert!(has(egui::Color32::RED), "fn 是關鍵字");
        assert!(has(egui::Color32::GREEN), "註解有顏色");
    }

    fn png(dir: &Path, name: &str, w: u32, h: u32) -> PathBuf {
        let path = dir.join(name);
        image::RgbaImage::new(w, h).save(&path).unwrap();
        path
    }

    #[test]
    fn image_widths_are_read_from_the_file_header_and_cached() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let slider = png(dir.path(), "slider.png", 130, 20);
        assert_eq!(pixel_width(&ctx, &slider), Some(130.0));
        std::fs::remove_file(&slider).unwrap();
        assert_eq!(
            pixel_width(&ctx, &slider),
            Some(130.0),
            "第二次用快取，不再讀檔"
        );
        assert_eq!(pixel_width(&ctx, &dir.path().join("沒有這個檔.png")), None);
        std::fs::write(dir.path().join("a.svg"), "<svg/>").unwrap();
        assert_eq!(
            pixel_width(&ctx, &dir.path().join("a.svg")),
            None,
            "SVG 讀不出像素寬度"
        );
    }

    #[test]
    fn table_column_width_estimates_follow_width_attributes_then_real_sizes_with_a_cap() {
        let dir = tempfile::tempdir().unwrap();
        png(dir.path(), "icon.png", 24, 24);
        png(dir.path(), "wide.png", 900, 40);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let img = |url: &str, width: Option<f32>| SpanImage {
                url: url.into(),
                width,
                ..Default::default()
            };
            let base = Some(dir.path());
            assert_eq!(
                estimated_width(ui, &img("icon.png", Some(16.0)), base),
                16.0,
                "寫了 width 就用它"
            );
            assert_eq!(
                estimated_width(ui, &img("icon.png", None), base),
                24.0,
                "沒寫就用真實的寬度"
            );
            assert_eq!(
                estimated_width(ui, &img("wide.png", None), base),
                240.0,
                "太寬的最多算 240"
            );
            assert_eq!(
                estimated_width(ui, &img("nope.png", None), base),
                64.0,
                "讀不到的先當 64"
            );
            assert_eq!(
                estimated_width(ui, &img("https://x.y/a.png", None), base),
                64.0,
                "遠端圖片不讀"
            );
        });
        output.textures_delta.clear();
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

    #[test]
    fn local_paths_resolve_against_the_document_folder_and_remote_urls_do_not() {
        let base = Path::new("C:/docs");
        assert_eq!(
            local_path("img/a%20b.png", Some(base)),
            Some(base.join("img/a b.png"))
        );
        assert_eq!(local_path("https://example.com/a.png", Some(base)), None);
        assert_eq!(local_path("HTTP://example.com/a.png", Some(base)), None);
        assert_eq!(local_path("data:image/png;base64,AAAA", Some(base)), None);
        assert_eq!(local_path("a.png", None), Some(PathBuf::from("a.png")));
    }
}
