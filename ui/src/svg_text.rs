//! 畫「含有文字的 SVG」：SVG 預覽、回傳 SVG 的預覽外掛，以及 Markdown 裡的 SVG 圖片。
//!
//! `egui_extras` 內建的 SVG 載入器沒有字型可用，`<text>` 會整個消失。它有個 `svg_text` 功能可以開，
//! 但會在程式啟動時就掃描所有系統字型，補中文字時也只挑「第一個有這個字的字型」（常常是日文字形）。
//! 所以這裡另外裝一個載入器：只處理含文字的 SVG，第一次遇到時才在背景掃描字型，其他 SVG 照舊交給內建的。

use crate::fonts;
use eframe::egui;
use egui::load::{BytesPoll, ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint};
use egui::mutex::Mutex;
use resvg::usvg::{self, fontdb};
use std::collections::HashMap;
use std::sync::{Arc, Once, OnceLock};

/// 裝上載入器。要在 `egui_extras::install_image_loaders` 之後呼叫：egui 先問後裝的。
pub fn install(ctx: &egui::Context) {
    if !ctx.is_loader_installed(SvgTextLoader::ID) {
        ctx.add_image_loader(Arc::new(SvgTextLoader::default()));
    }
}

/// 解析 SVG 用的選項（含字型資料庫）。整個程式共用一份。
static OPTIONS: OnceLock<usvg::Options<'static>> = OnceLock::new();

/// 取得選項；還沒準備好就在背景開始掃描字型，好了再重畫。
fn options(ctx: &egui::Context) -> Option<&'static usvg::Options<'static>> {
    static START: Once = Once::new();
    if OPTIONS.get().is_none() {
        START.call_once(|| {
            let ctx = ctx.clone();
            let work = move || {
                OPTIONS.get_or_init(build_options);
                ctx.request_repaint();
            };
            let spawned = std::thread::Builder::new()
                .name("svg-fonts".into())
                .spawn(work.clone());
            if spawned.is_err() {
                work();
            }
        });
    }
    OPTIONS.get()
}

fn build_options() -> usvg::Options<'static> {
    let mut options = usvg::Options::default();
    let db = options.fontdb_mut();
    db.load_system_fonts();
    // `sans-serif` 這類通用名稱實際是哪個字型，問系統最準；fontdb 自己猜的可能根本沒安裝
    let generic = fonts::generic_family_names();
    let installed = |db: &fontdb::Database, name: &str| {
        db.faces()
            .any(|face| face.families.iter().any(|(family, _)| family == name))
    };
    if let Some(name) = generic.serif.filter(|name| installed(db, name)) {
        db.set_serif_family(name);
    }
    if let Some(name) = generic.sans_serif.filter(|name| installed(db, name)) {
        db.set_sans_serif_family(name);
    }
    if let Some(name) = generic.monospace.filter(|name| installed(db, name)) {
        db.set_monospace_family(name);
    }

    let cjk = fonts::cjk_family_names();
    options.font_resolver = usvg::FontResolver {
        select_font: Box::new(|font, db| select_font(font, db)),
        select_fallback: Box::new(move |ch, used, db| select_fallback(ch, used, db, &cjk)),
    };
    options
}

/// 選 SVG 指定的字型。指定的都沒有時用同類的代替，只要系統有任何字型就不會讓文字消失。
fn select_font(font: &usvg::Font, db: &fontdb::Database) -> Option<fontdb::ID> {
    use fontdb::Family;
    let query = |family: Family<'_>| {
        db.query(&fontdb::Query {
            families: &[family],
            weight: fontdb::Weight(font.weight()),
            stretch: stretch(font.stretch()),
            style: match font.style() {
                usvg::FontStyle::Normal => fontdb::Style::Normal,
                usvg::FontStyle::Italic => fontdb::Style::Italic,
                usvg::FontStyle::Oblique => fontdb::Style::Oblique,
            },
        })
        // 有這個字、卻沒有外框可畫的字型（新版 macOS 的蘋方）不能用，選了會是一片空白
        .filter(|id| !['A', '中'].iter().any(|ch| draws(db, *id, *ch) == Some(false)))
    };
    let wanted = font.families().iter().find_map(|family| {
        query(match family {
            usvg::FontFamily::Serif => Family::Serif,
            usvg::FontFamily::SansSerif => Family::SansSerif,
            usvg::FontFamily::Cursive => Family::Cursive,
            usvg::FontFamily::Fantasy => Family::Fantasy,
            usvg::FontFamily::Monospace => Family::Monospace,
            usvg::FontFamily::Named(name) => Family::Name(name),
        })
    });
    let similar = match font.families().first() {
        Some(usvg::FontFamily::Named(name)) => similar_generic(name),
        _ => Family::Serif,
    };
    wanted
        .or_else(|| query(similar))
        .or_else(|| query(Family::SansSerif))
        .or_else(|| query(Family::Serif))
        .or_else(|| {
            db.faces()
                .map(|face| face.id)
                .find(|id| draws(db, *id, 'A') == Some(true))
        })
}

/// 沒安裝的字型用哪一類代替，例如 Linux 沒有 Arial 就用無襯線字型。
fn similar_generic(name: &str) -> fontdb::Family<'static> {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["mono", "courier", "consolas", "menlo", "code"]) {
        fontdb::Family::Monospace
    } else if has(&["times", "georgia", "garamond", "palatino", "cambria"]) {
        fontdb::Family::Serif
    } else {
        fontdb::Family::SansSerif
    }
}

fn stretch(stretch: usvg::FontStretch) -> fontdb::Stretch {
    use fontdb::Stretch as To;
    use usvg::FontStretch as From;
    match stretch {
        From::UltraCondensed => To::UltraCondensed,
        From::ExtraCondensed => To::ExtraCondensed,
        From::Condensed => To::Condensed,
        From::SemiCondensed => To::SemiCondensed,
        From::Normal => To::Normal,
        From::SemiExpanded => To::SemiExpanded,
        From::Expanded => To::Expanded,
        From::ExtraExpanded => To::ExtraExpanded,
        From::UltraExpanded => To::UltraExpanded,
    }
}

/// 等寬的繁體中文字型（英文半形、中文全形）。
const CJK_MONOSPACE: [&str; 2] = ["Noto Sans Mono CJK TC", "Source Han Mono TC"];

/// 選定的字型缺字時補哪一個字型：中日韓文字先用繁體中文字型，其餘挑樣式最接近的。
///
/// 補的字型如果整段文字都有，usvg 會把整段（包括英文）都換成它。所以等寬文字要先找等寬的中文字型，
/// 不然一行程式碼只要有中文註解，英文就不再對齊。系統沒有這種字型時（例如 Windows）只能接受。
fn select_fallback(
    ch: char,
    used: &[fontdb::ID],
    db: &fontdb::Database,
    cjk: &[String],
) -> Option<fontdb::ID> {
    let base = db.face(*used.first()?)?;
    if is_cjk(ch) {
        let monospace = CJK_MONOSPACE.iter().filter(|_| base.monospaced).copied();
        let names = monospace.chain(cjk.iter().map(String::as_str));
        let found = names.into_iter().find_map(|name| {
            db.query(&fontdb::Query {
                families: &[fontdb::Family::Name(name)],
                weight: base.weight,
                stretch: base.stretch,
                style: base.style,
            })
            .filter(|id| !used.contains(id) && draws(db, *id, ch) == Some(true))
        });
        if found.is_some() {
            return found;
        }
    }
    let mut faces: Vec<_> = db
        .faces()
        .filter(|face| !used.contains(&face.id))
        // macOS 的 LastResort 每個字都有，但畫出來全是方框
        .filter(|face| !face.post_script_name.contains("LastResort"))
        .collect();
    faces.sort_by_key(|face| {
        (
            face.style != base.style,
            face.stretch != base.stretch,
            face.weight.0.abs_diff(base.weight.0),
        )
    });
    // 沒有外框的留到最後：可能是彩色表情符號，也可能是畫不出來的字型
    let mut without_outline = None;
    for face in faces {
        match draws(db, face.id, ch) {
            Some(true) => return Some(face.id),
            Some(false) => without_outline = without_outline.or(Some(face.id)),
            None => {}
        }
    }
    without_outline
}

/// 中日韓的文字、標點與全形符號。
fn is_cjk(ch: char) -> bool {
    matches!(ch as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// 見 [`fonts::has_outline`]。
fn draws(db: &fontdb::Database, id: fontdb::ID, ch: char) -> Option<bool> {
    db.with_face_data(id, |bytes, index| fonts::has_outline(bytes, index, ch))?
}

/// 這份 SVG 有沒有 `<text>`（也認 `<svg:text>`）。寧可多認：誤判只是改由這裡畫，結果一樣。
fn has_text(svg: &[u8]) -> bool {
    svg.windows(5).any(|w| w == b"<text" || w == b":text")
}

struct Entry {
    last_used: u64,
    result: Result<Arc<egui::ColorImage>, String>,
}

#[derive(Default)]
struct State {
    pass: u64,
    images: HashMap<String, HashMap<SizeHint, Entry>>,
}

#[derive(Default)]
struct SvgTextLoader {
    state: Mutex<State>,
}

impl SvgTextLoader {
    const ID: &'static str = egui::generate_loader_id!(SvgTextLoader);
}

impl ImageLoader for SvgTextLoader {
    fn id(&self) -> &str {
        Self::ID
    }

    fn load(&self, ctx: &egui::Context, uri: &str, size_hint: SizeHint) -> ImageLoadResult {
        if !egui::load::has_extension(uri, "svg") {
            return Err(LoadError::NotSupported);
        }
        let mut state = self.state.lock();
        let pass = state.pass;
        let cached = state
            .images
            .get_mut(uri)
            .and_then(|sizes| sizes.get_mut(&size_hint));
        let result = if let Some(entry) = cached {
            entry.last_used = pass;
            entry.result.clone()
        } else {
            let bytes = match ctx.try_load_bytes(uri)? {
                BytesPoll::Ready { bytes, .. } => bytes,
                BytesPoll::Pending { size } => return Ok(ImagePoll::Pending { size }),
            };
            if !has_text(&bytes) {
                return Err(LoadError::NotSupported); // 交給內建的載入器
            }
            let Some(options) = options(ctx) else {
                return Ok(ImagePoll::Pending { size: None });
            };
            let result = egui_extras::image::load_svg_bytes_with_size(&bytes, size_hint, options)
                .map(Arc::new);
            state.images.entry(uri.to_owned()).or_default().insert(
                size_hint,
                Entry {
                    last_used: pass,
                    result: result.clone(),
                },
            );
            result
        };
        match result {
            Ok(image) => Ok(ImagePoll::Ready { image }),
            Err(error) => Err(LoadError::Loading(error)),
        }
    }

    fn forget(&self, uri: &str) {
        self.state.lock().images.remove(uri);
    }

    fn forget_all(&self) {
        self.state.lock().images.clear();
    }

    fn byte_size(&self) -> usize {
        self.state
            .lock()
            .images
            .values()
            .flat_map(HashMap::values)
            .map(|entry| match &entry.result {
                Ok(image) => size_of_val(image.pixels()),
                Err(error) => error.len(),
            })
            .sum()
    }

    /// 同一張圖有好幾種大小時（縮放、拉動窗格），丟掉這一輪沒用到的。
    fn end_pass(&self, pass: u64) {
        let mut state = self.state.lock();
        state.pass = pass;
        for sizes in state.images.values_mut().filter(|sizes| sizes.len() > 1) {
            sizes.retain(|_, entry| pass <= entry.last_used + 1);
        }
        state.images.retain(|_, sizes| !sizes.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(attributes: &str, text: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="40"><text x="4" y="28" font-size="24" {attributes}>{text}</text></svg>"#
        )
    }

    /// 走和預覽一樣的路徑（egui 的圖片載入）畫出來，回傳有顏色的像素數。
    fn painted(svg: &str) -> usize {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        install(&ctx);
        ctx.include_bytes("bytes://test.svg", svg.as_bytes().to_vec());
        let start = std::time::Instant::now();
        loop {
            match ctx.try_load_image("bytes://test.svg", SizeHint::default()) {
                Ok(ImagePoll::Ready { image }) => {
                    return image.pixels().iter().filter(|p| p.a() > 0).count();
                }
                Ok(ImagePoll::Pending { .. }) => {
                    assert!(start.elapsed().as_secs() < 60, "字型一直沒有準備好");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(error) => panic!("{error}"),
            }
        }
    }

    /// 不管有沒有指定字型、指定的有沒有安裝，英文都要畫得出來。
    #[test]
    fn latin_text_is_drawn_whatever_the_font() {
        for attributes in [
            "",
            r#"font-family="sans-serif""#,
            r#"font-family="monospace" font-weight="bold""#,
            r#"font-family="No Such Font""#,
            r#"font-family="PingFang TC""#,
        ] {
            assert!(painted(&svg(attributes, "Hello")) > 100, "{attributes}");
        }
    }

    /// 中文要畫得出來，用的是系統的繁體中文字型。Linux 沒裝中文字型（CI）就跳過。
    #[test]
    fn chinese_text_is_drawn_with_the_traditional_font() {
        if fonts::diagram_cjk_font().is_none() {
            assert!(!cfg!(any(windows, target_os = "macos")), "應該有中文字型");
            eprintln!("這台機器沒有中文字型，跳過");
            return;
        }
        for attributes in ["", r#"font-family="Arial" font-weight="bold""#] {
            assert!(painted(&svg(attributes, "中文圖體")) > 200, "{attributes}");
        }

        let options = OPTIONS.get().unwrap();
        let tree = usvg::Tree::from_str(&svg("", "A骨"), options).unwrap();
        let usvg::Node::Text(text) = &tree.root().children()[0] else {
            panic!("應該是文字");
        };
        let glyphs = &text.layouted()[0].positioned_glyphs;
        if glyphs[0].font == glyphs[1].font {
            return; // 中文語系的 Linux 預設字型本身就有中文，沒有用到補字
        }
        let families = &options.fontdb.face(glyphs[1].font).unwrap().families;
        eprintln!("中文用 {families:?}");
        let expected = fonts::cjk_family_names();
        assert!(
            families.iter().any(|(name, _)| expected.contains(name)),
            "{families:?} 不在 {expected:?}"
        );
    }

    /// 等寬文字混有中文時，英文仍要等寬。沒有等寬中文字型的機器跳過。
    #[test]
    fn monospace_text_stays_monospace_next_to_chinese() {
        let options = build_options();
        let installed = |name: &str| {
            let query = fontdb::Query {
                families: &[fontdb::Family::Name(name)],
                ..Default::default()
            };
            options.fontdb.query(&query).is_some()
        };
        if !CJK_MONOSPACE.iter().any(|name| installed(name)) {
            eprintln!("這台機器沒有等寬的中文字型，跳過");
            return;
        }
        let attributes = r#"font-family="DejaVu Sans Mono, monospace""#;
        let start_of_chinese = |latin: &str| {
            let source = svg(attributes, &format!("{latin}中"));
            let tree = usvg::Tree::from_str(&source, &options).unwrap();
            let usvg::Node::Text(text) = &tree.root().children()[0] else {
                panic!("應該是文字");
            };
            let glyphs = &text.layouted()[0].positioned_glyphs;
            glyphs.last().unwrap().outline_transform().tx
        };
        let (narrow, wide) = (start_of_chinese("iiii"), start_of_chinese("WWWW"));
        assert!((narrow - wide).abs() < 0.1, "{narrow} 和 {wide} 應該一樣");
    }

    /// 沒有文字的 SVG 不經過這裡，不必為它掃描字型。
    #[test]
    fn only_svgs_with_text_are_handled_here() {
        assert!(has_text(svg("", "x").as_bytes()));
        assert!(has_text(b"<svg:svg><svg:text>x</svg:text></svg:svg>"));
        let shape = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#;
        assert!(!has_text(shape.as_bytes()));
        assert_eq!(painted(shape), 64, "內建的載入器要接手");
    }
}
