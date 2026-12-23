//! Markdown 預覽裡的數學式：`$…$`（行內）與 `$$…$$`（獨立一行）。
//!
//! 流程：LaTeX →（RaTeX，純 Rust）排版 → SVG（字形是路徑，字型內嵌在程式裡）→（resvg）依顯示像素取樣
//! → egui 貼圖。RaTeX 排一條公式不到 1 毫秒，所以不需要背景執行緒，直接在畫面執行緒做並快取。
//!
//! 行內公式要排進一行文字裡，所以除了圖還要知道**基線**在圖的哪裡，才能和旁邊的字對齊。

use eframe::egui;
use feditor_core::i18n::t;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// 最多快取幾張貼圖；超過就全部清掉重來。
const MAX_CACHED: usize = 512;
/// 點陣圖任一邊最多幾個像素。
const MAX_SIDE_PX: f32 = 4096.0;
/// 圖四周多留的空白（點）：斜體字、根號的邊緣會稍微超出排版的方框。
const PAD: f64 = 2.0;
/// SVG 的 `pt` 換成像素的倒數（resvg 把 1pt 當 4/3 像素）。
const UNIT: f64 = 0.75;

/// 畫好的公式。
pub struct MathImage {
    pub texture: egui::TextureHandle,
    /// 顯示大小（egui 的點；乘上螢幕縮放剛好是整數像素）。
    pub size: egui::Vec2,
    /// 基線在圖裡的位置：從圖的上緣往下幾點。
    pub baseline: f32,
    /// 這張圖在貼圖裡的範圍（小圖共用一張大貼圖）。
    pub uv: egui::Rect,
}

/// 結果；失敗時是錯誤訊息。
pub type Entry = Result<Rc<MathImage>, Rc<str>>;

thread_local! {
    // 只在畫面執行緒使用
    static CACHE: RefCell<HashMap<u64, Entry>> = RefCell::new(HashMap::new());
}

fn hash_of(parts: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// 取得一條公式的圖。`em` 是一個 em 的大小（點，通常是內文字級）；`display` 是獨立公式
/// （分數、求和的上下限用大的排法）；`color` 是文字顏色。
pub fn render(ctx: &egui::Context, tex: &str, display: bool, em: f32, color: egui::Color32) -> Entry {
    let ppp = ctx.pixels_per_point();
    let key = hash_of((tex, display, color.to_array(), em.to_bits(), ppp.to_bits()));
    if let Some(entry) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return entry;
    }
    let entry = build(ctx, key, tex, display, em, color, ppp);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= MAX_CACHED {
            c.clear();
            ATLASES.with(|a| a.borrow_mut().clear());
        }
        c.insert(key, entry.clone());
    });
    entry
}

fn build(
    ctx: &egui::Context,
    key: u64,
    tex: &str,
    display: bool,
    em: f32,
    color: egui::Color32,
    ppp: f32,
) -> Entry {
    // 第三方排版程式：就算遇到沒想到的輸入而 panic，也只是這一條公式畫不出來
    let drawn = std::panic::catch_unwind(|| to_svg(tex, display, em, color))
        .map_err(|_| "layout panicked".to_owned())
        .and_then(|r| r)
        .map_err(Rc::<str>::from)?;
    let (svg, baseline_ratio) = drawn;

    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
        .map_err(|e| Rc::<str>::from(e.to_string()))?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w >= 1.0 && h >= 1.0) {
        return Err(Rc::from(t("圖的大小不正確")));
    }
    // 換成整數像素，再換回點
    let (px_w, px_h) = ((w * ppp).ceil(), (h * ppp).ceil());
    if px_w > MAX_SIDE_PX || px_h > MAX_SIDE_PX {
        return Err(Rc::from(t("圖太大")));
    }
    let (pw, ph) = (px_w as u32, px_h as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| Rc::<str>::from(t("圖太大")))?;
    let transform = resvg::tiny_skia::Transform::from_scale(px_w / w, px_h / h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let (texture, uv) = upload(ctx, key, pixmap.data(), pw, ph);
    let size = egui::vec2(px_w / ppp, px_h / ppp);
    Ok(Rc::new(MathImage {
        texture,
        size,
        baseline: baseline_ratio * size.y,
        uv,
    }))
}

/// 共用貼圖的邊長（像素）。
const ATLAS_SIDE: u32 = 1024;

/// 一張共用的大貼圖，小公式一張一張排進去（像字型的貼圖那樣局部更新），縮放時不必一直新建貼圖。
struct Atlas {
    texture: egui::TextureHandle,
    /// 一排一排放：每排 (上緣, 高度, 下一個可放的 x)。
    shelves: Vec<(u32, u32, u32)>,
    next_y: u32,
}

impl Atlas {
    fn new(ctx: &egui::Context, serial: usize) -> Self {
        let blank = egui::ColorImage::filled([ATLAS_SIDE as usize; 2], egui::Color32::TRANSPARENT);
        Self {
            texture: ctx.load_texture(format!("math-atlas-{serial}"), blank, egui::TextureOptions::LINEAR),
            shelves: Vec::new(),
            next_y: 0,
        }
    }

    /// 找一塊 `w`×`h` 的空位。
    fn alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        for shelf in &mut self.shelves {
            if h <= shelf.1 && shelf.2 + w <= ATLAS_SIDE {
                let at = (shelf.2, shelf.0);
                shelf.2 += w;
                return Some(at);
            }
        }
        if self.next_y + h <= ATLAS_SIDE {
            let y = self.next_y;
            self.next_y += h;
            self.shelves.push((y, h, w));
            return Some((0, y));
        }
        None
    }
}

thread_local! {
    static ATLASES: RefCell<Vec<Atlas>> = const { RefCell::new(Vec::new()) };
}

/// 把畫好的像素（預乘）放進貼圖，回傳貼圖與圖在貼圖裡的範圍。
/// 四周留 1 像素透明邊，縮放取樣時才不會沾到旁邊的圖。
fn upload(ctx: &egui::Context, key: u64, data: &[u8], w: u32, h: u32) -> (egui::TextureHandle, egui::Rect) {
    let (bw, bh) = (w + 2, h + 2);
    let mut bordered = vec![0u8; (bw * bh * 4) as usize];
    for y in 0..h as usize {
        let (from, to) = (y * w as usize * 4, ((y + 1) * bw as usize + 1) * 4);
        bordered[to..to + w as usize * 4].copy_from_slice(&data[from..from + w as usize * 4]);
    }
    // 繞過顯示卡的問題：貼圖裡「整塊全透明」的小區塊，在某些顯示卡上會被讀成亂色，公式上就出現一塊一塊的色塊。
    // 把全透明的像素隔一格放 1/255 的不透明度，讓每個小區塊的內容不會完全一樣；肉眼看不出來
    for (i, px) in bordered.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % bw as usize, i / bw as usize);
        if px[3] == 0 && (x + y) % 2 == 0 {
            px[3] = 1;
        }
    }
    let image = egui::ColorImage::from_rgba_premultiplied([bw as usize, bh as usize], &bordered);
    let placed = ATLASES.with(|atlases| {
        let mut atlases = atlases.borrow_mut();
        if bw <= ATLAS_SIDE && bh <= ATLAS_SIDE {
            for atlas in atlases.iter_mut() {
                if let Some(at) = atlas.alloc(bw, bh) {
                    return Some((atlas.texture.clone(), at));
                }
            }
            let serial = atlases.len();
            let mut atlas = Atlas::new(ctx, serial);
            let at = atlas.alloc(bw, bh)?;
            let texture = atlas.texture.clone();
            atlases.push(atlas);
            return Some((texture, at));
        }
        None
    });
    match placed {
        Some((mut texture, (x, y))) => {
            texture.set_partial([x as usize, y as usize], image, egui::TextureOptions::LINEAR);
            let side = ATLAS_SIDE as f32;
            let uv = egui::Rect::from_min_max(
                egui::pos2((x + 1) as f32 / side, (y + 1) as f32 / side),
                egui::pos2((x + 1 + w) as f32 / side, (y + 1 + h) as f32 / side),
            );
            (texture, uv)
        }
        // 比共用貼圖還大：自己一張
        None => {
            let texture = ctx.load_texture(format!("math-{key:016x}"), image, egui::TextureOptions::LINEAR);
            let uv = egui::Rect::from_min_max(
                egui::pos2(1.0 / bw as f32, 1.0 / bh as f32),
                egui::pos2((1 + w) as f32 / bw as f32, (1 + h) as f32 / bh as f32),
            );
            (texture, uv)
        }
    }
}
/// LaTeX → SVG 文字，以及基線在圖高度的幾分之幾（從上緣算起；用比例，不受 SVG 單位換算影響）。
fn to_svg(tex: &str, display: bool, em: f32, color: egui::Color32) -> Result<(String, f32), String> {
    use ratex_layout::{layout, to_display_list, validate_layout, LayoutOptions};
    use ratex_svg::{render_to_svg, SvgOptions};
    use ratex_types::{color::Color, math_style::MathStyle};

    let ast = ratex_parser::parser::parse(tex).map_err(|e| e.to_string())?;
    let rgb = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
    let color = Color::parse(&rgb).ok_or_else(|| format!("color {rgb}"))?;
    let style = if display { MathStyle::Display } else { MathStyle::Text };
    let options = LayoutOptions::default().with_style(style).with_color(color);
    let boxed = layout(&ast, &options);
    validate_layout(&boxed)?;
    let list = to_display_list(&boxed);
    // RaTeX 把 SVG 的寬高寫成 `pt`，resvg 讀進來換成像素會變成 4/3 倍（96 / 72）：
    // 先乘 0.75，畫出來才剛好是 `em` 個點的字級
    let em = f64::from(em) * UNIT;
    let pad = PAD * UNIT;
    let svg = render_to_svg(
        &list,
        &SvgOptions {
            font_size: em,
            padding: pad,
            stroke_width: (em * 0.04).max(0.5),
            embed_glyphs: true,
            font_dir: String::new(),
        },
    );
    let total = (list.height + list.depth) * em + 2.0 * pad;
    Ok((svg, ((pad + list.height * em) / total) as f32))
}

/// 匯出（複製、另存）用的公式大小：一個 em 的點數。比預覽大，貼到別處再放大也清楚。
const EXPORT_EM: f32 = 32.0;
/// 匯出點陣圖的放大倍數。
const EXPORT_SCALE: f32 = 2.0;

/// 匯出用的 SVG：黑字、透明底（不跟著預覽的深淺色，貼進別的文件最通用）。
pub fn export_svg(tex: &str, display: bool) -> Result<String, String> {
    std::panic::catch_unwind(|| to_svg(tex, display, EXPORT_EM, egui::Color32::BLACK))
        .map_err(|_| "layout panicked".to_owned())?
        .map(|(svg, _)| svg)
}

/// 匯出用的點陣圖：黑字、白底，放大 [`EXPORT_SCALE`] 倍。
pub fn export_image(tex: &str, display: bool) -> Result<egui::ColorImage, String> {
    let svg = export_svg(tex, display)?;
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).map_err(|e| e.to_string())?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w >= 1.0 && h >= 1.0) {
        return Err(t("圖的大小不正確").to_owned());
    }
    let scale = EXPORT_SCALE.min(MAX_SIDE_PX / w).min(MAX_SIDE_PX / h);
    let (pw, ph) = (((w * scale).ceil() as u32).max(1), ((h * scale).ceil() as u32).max(1));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| t("圖太大").to_owned())?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    let transform = resvg::tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Ok(egui::ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], pixmap.data()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_is_black_on_white_and_bigger_than_the_preview() {
        let svg = export_svg(r"\frac{a}{b}", true).unwrap();
        assert!(svg.contains("<svg"));
        let image = export_image(r"\frac{a}{b}", true).unwrap();
        // 四個角是白底，中間有黑色的墨水
        assert_eq!(image.pixels()[0], egui::Color32::WHITE);
        assert!(image.pixels().iter().any(|p| p.r() < 64 && p.g() < 64 && p.b() < 64), "要有黑字");
        assert!(image.size()[0] > 40 && image.size()[1] > 40);
        assert!(export_image(r"\frac{a", false).is_err());
    }

    /// 畫出來的墨水範圍（上緣, 下緣）與整張圖的高度，單位是像素。
    fn ink(tex: &str, em: f32) -> (f32, f32, f32, f32) {
        let (svg, baseline) = to_svg(tex, false, em, egui::Color32::BLACK).unwrap();
        let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).unwrap();
        let (w, h) = (tree.size().width().ceil() as u32, tree.size().height().ceil() as u32);
        let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).unwrap();
        resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixmap.as_mut());
        let has_ink = |y: u32| (0..w).any(|x| pixmap.pixel(x, y).is_some_and(|p| p.alpha() > 128));
        let top = (0..h).find(|&y| has_ink(y)).unwrap() as f32;
        let bottom = ((0..h).rev().find(|&y| has_ink(y)).unwrap() + 1) as f32;
        (top, bottom, h as f32, baseline * tree.size().height())
    }

    #[test]
    fn baseline_is_where_letters_sit_and_size_is_the_requested_em() {
        // "x" 沒有下伸部：墨水的最下緣就是基線；x 的高度約 0.43 em
        let (top, bottom, _, baseline) = ink("x", 100.0);
        assert!((bottom - baseline).abs() < 3.0, "基線在 {baseline}，字的底在 {bottom}");
        assert!((bottom - top - 43.0).abs() < 6.0, "x 高約 0.43 em，實際 {}", bottom - top);
        // 大寫 H 高約 0.68 em，底也在基線
        let (top, bottom, _, baseline) = ink("H", 100.0);
        assert!((bottom - baseline).abs() < 3.0);
        assert!((bottom - top - 68.0).abs() < 6.0, "H 高約 0.68 em，實際 {}", bottom - top);
        // 有下伸部的字：墨水延伸到基線下面
        let (_, bottom, _, baseline) = ink("g", 100.0);
        assert!(bottom > baseline + 10.0);
    }
    #[test]
    fn formula_becomes_an_svg_with_a_baseline_inside_it() {
        let (svg, baseline) = to_svg(r"\frac{a}{b} + x^2", false, 16.0, egui::Color32::BLACK).unwrap();
        assert!(svg.contains("<svg"));
        assert!(baseline > 0.0 && baseline < 1.0, "基線是圖高的幾分之幾：{baseline}");
    }

    #[test]
    fn display_style_is_taller_than_text_style_for_fractions() {
        let height = |display| {
            let (svg, _) = to_svg(r"\sum_{n=1}^{\infty}\frac{1}{n^2}", display, 16.0, egui::Color32::BLACK).unwrap();
            resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
                .unwrap()
                .size()
                .height()
        };
        assert!(height(true) > height(false), "獨立公式的上下限排在上下，比行內高");
    }

    #[test]
    fn color_follows_the_text_color() {
        let (svg, _) = to_svg("x", false, 16.0, egui::Color32::from_rgb(0x12, 0x34, 0x56)).unwrap();
        let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(64, 64).unwrap();
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(3.0, 3.0), &mut pixmap.as_mut());
        assert!(
            pixmap.pixels().iter().any(|p| p.alpha() > 200 && p.blue() > p.red()),
            "字要畫成指定的顏色"
        );
    }

    #[test]
    fn bad_latex_reports_an_error_instead_of_drawing() {
        assert!(to_svg(r"\frac{a", false, 16.0, egui::Color32::BLACK).is_err());
        assert!(to_svg(r"\notacommand{x}", false, 16.0, egui::Color32::BLACK).is_err());
    }

    #[test]
    fn render_caches_and_uses_whole_pixels() {
        let ctx = egui::Context::default();
        let a = render(&ctx, "E = mc^2", false, 16.0, egui::Color32::WHITE).unwrap();
        let b = render(&ctx, "E = mc^2", false, 16.0, egui::Color32::WHITE).unwrap();
        assert!(Rc::ptr_eq(&a, &b), "同樣的公式要用快取");
        let ppp = ctx.pixels_per_point();
        let (px_w, px_h) = (a.size.x * ppp, a.size.y * ppp);
        assert!((px_w - px_w.round()).abs() < 1e-3 && (px_h - px_h.round()).abs() < 1e-3);
        assert!(a.baseline > 0.0 && a.baseline < a.size.y);
        assert!(render(&ctx, r"\frac{a", false, 16.0, egui::Color32::WHITE).is_err());
    }

    #[test]
    fn a_matrix_with_double_backslash_rows_is_drawn() {
        let tex = r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}";
        let svg = export_svg(tex, true);
        assert!(svg.is_ok(), "{svg:?}");
        // 兩列：比單列的高
        let one = export_svg(r"\begin{pmatrix} a & b \end{pmatrix}", true).unwrap();
        let height = |s: &str| -> f32 {
            let i = s.find("height=\"").unwrap() + 8;
            s[i..].split('"').next().unwrap().trim_end_matches("pt").parse().unwrap()
        };
        assert!(height(svg.as_ref().unwrap()) > height(&one));
    }
}
