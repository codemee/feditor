//! Markdown 預覽裡的 Mermaid 圖：把 ```` ```mermaid ```` 區塊畫成圖。
//!
//! 流程：Mermaid 文字 →（merman，純 Rust）SVG →（resvg）貼圖 → egui。不需要瀏覽器或 JavaScript。
//!
//! **向量的用法**：SVG 只轉一次（排版最花時間），並且解析好留著；畫面要多大就用 resvg 直接
//! 畫成那個大小的像素（寬高都是整數像素，貼在整數像素的位置），所以預覽窗格縮放、螢幕縮放改變時
//! 重新取樣，而不是把固定大小的圖拉伸，字和線都是清楚的。
//!
//! 字型：轉 SVG 時就用編輯區設定的字型量文字寬度，也把字型名稱寫進 SVG；畫圖時字型資料庫裡只放這個字型
//! （加上中文後備字型補缺的字），所以量出來的寬度和畫出來的字一致，不會出現文字壓到線或超出框的情況。
//!
//! 結果依內容、字型、顯示大小快取。轉換失敗也會快取，呼叫端拿到錯誤訊息後改畫原始文字。

use eframe::egui;
use feditor_core::i18n::t;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// 最多快取幾張貼圖／幾份 SVG；超過就全部清掉重來（貼圖跟著釋放）。
const MAX_CACHED: usize = 48;
/// 點陣圖任一邊最多幾個像素，避免超大的圖吃光記憶體。
const MAX_SIDE_PX: f32 = 8192.0;

/// 畫好的圖。
pub struct Diagram {
    pub texture: egui::TextureHandle,
    /// 顯示用的大小，以 egui 的點為單位；乘上螢幕縮放剛好是整數像素。
    pub size: egui::Vec2,
}

/// 結果；失敗時是錯誤訊息。
pub type Entry = Result<Rc<Diagram>, Rc<str>>;

/// 轉換用的資源：merman 的排版器（量字寬用編輯區字型）和 resvg 的選項（字型資料庫）。
struct Engine {
    /// 字型家族名稱（寫進 SVG 的 `font-family`）。
    family: String,
    renderer: merman::Renderer,
    options: resvg::usvg::Options<'static>,
}

/// 解析好的 SVG。
struct Svg {
    /// SVG 原文（複製 SVG 用）。
    text: String,
    tree: resvg::usvg::Tree,
    /// 原始大小（SVG 的使用者單位，當作 egui 的點）。
    size: (f32, f32),
}

#[derive(Default)]
struct State {
    /// 設定的編輯區字型家族；`None` 表示系統預設的等寬字型。
    family: Option<String>,
    /// 還沒建立就是 `None`；建立失敗也記下來，不要每一幀都重試。
    engine: Option<Result<Rc<Engine>, Rc<str>>>,
    /// 依 Mermaid 文字快取的 SVG（排版最花時間）。
    svgs: HashMap<u64, Result<Rc<Svg>, Rc<str>>>,
    /// 依文字加上像素大小快取的貼圖。
    textures: HashMap<u64, Rc<Diagram>>,
}

thread_local! {
    // 只在畫面執行緒使用
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn hash_of(parts: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// 設定要用的字型家族（編輯區的字型設定）。改變時清掉快取，下次畫的時候重新轉。
pub fn set_font_family(family: Option<&str>) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.family.as_deref() != family {
            state.family = family.map(str::to_owned);
            state.engine = None;
            state.svgs.clear();
            state.textures.clear();
        }
    });
}

/// 取得（必要時轉換）一張 Mermaid 圖，大小配合 `max_width`（點；圖比這個寬就縮小，不放大）。
pub fn render(ctx: &egui::Context, code: &str, max_width: f32) -> Entry {
    let ppp = ctx.pixels_per_point();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let code_key = hash_of(code);
        let svg = svg_for(&mut state, code_key, code)?;

        // 顯示大小換算成整數像素，再換回點：貼圖的像素和螢幕像素一一對應
        let (w, h) = svg.size;
        let fit = (max_width.max(1.0) / w).min(1.0);
        let mut px = (w * fit * ppp, h * fit * ppp);
        let too_big = (MAX_SIDE_PX / px.0).min(MAX_SIDE_PX / px.1).min(1.0);
        px = (px.0 * too_big, px.1 * too_big);
        let (px_w, px_h) = ((px.0.round() as u32).max(1), (px.1.round() as u32).max(1));

        let key = hash_of((code_key, px_w, px_h));
        if let Some(diagram) = state.textures.get(&key) {
            return Ok(diagram.clone());
        }
        if state.textures.len() >= MAX_CACHED {
            state.textures.clear();
        }
        let pixels = rasterize(&svg, px_w, px_h)?;
        let image = egui::ColorImage::from_rgba_premultiplied(
            [px_w as usize, px_h as usize],
            &pixels,
        );
        let texture = ctx.load_texture(
            format!("mermaid-{key:016x}"),
            image,
            egui::TextureOptions::LINEAR,
        );
        let diagram = Rc::new(Diagram {
            texture,
            size: egui::vec2(px_w as f32 / ppp, px_h as f32 / ppp),
        });
        state.textures.insert(key, diagram.clone());
        Ok(diagram)
    })
}

/// 這段 Mermaid 文字的 SVG（轉過就用快取）。
fn svg_for(state: &mut State, code_key: u64, code: &str) -> Result<Rc<Svg>, Rc<str>> {
    if let Some(cached) = state.svgs.get(&code_key) {
        return cached.clone();
    }
    if state.svgs.len() >= MAX_CACHED {
        state.svgs.clear();
    }
    if state.engine.is_none() {
        let built = build_engine(state.family.as_deref())
            .map(Rc::new)
            .map_err(Rc::<str>::from);
        state.engine = Some(built);
    }
    let result = match state.engine.as_ref() {
        Some(Ok(engine)) => to_svg(engine, code)
            .and_then(|text| parse(engine, &text))
            .map(Rc::new)
            .map_err(Rc::<str>::from),
        Some(Err(message)) => Err(message.clone()),
        None => Err(Rc::from("engine")),
    };
    state.svgs.insert(code_key, result.clone());
    result
}

/// 建立轉換資源。字型：設定的家族（找不到就用系統預設的等寬字型），再加上中文後備字型。
fn build_engine(family: Option<&str>) -> Result<Engine, String> {
    let requested = family.and_then(|name| {
        crate::fonts::load_family(Some(name)).map(|font| (name.to_owned(), font))
    });
    let (name, main) = match requested {
        Some(found) => found,
        None => {
            let font =
                crate::fonts::load_family(None).ok_or_else(|| t("找不到可用的字型").to_owned())?;
            let name = crate::fonts::default_monospace_name().unwrap_or_else(|| "monospace".into());
            (name, font)
        }
    };
    let mut files = vec![main.bytes];
    if let Some(cjk) = crate::fonts::cjk_font_bytes() {
        files.push(cjk.to_vec());
    }

    // 排版：用同一組字型檔量文字寬度
    let control = merman::OperationControl::new();
    let context = merman_export::NativeFontContext::from_font_bytes(
        files.clone(),
        merman_export::NativeFontLimits::default(),
        &control,
    )
    .map_err(|e| format!("{e:?}"))?;
    let renderer = merman::Renderer::builder()
        .with_native_font_context(context)
        .map_err(|e| format!("{e:?}"))?
        .build()
        .map_err(|e| format!("{e:?}"))?;

    // 畫圖：字型資料庫只放這組字型，SVG 寫什麼家族名稱最後都落到它
    let mut options = resvg::usvg::Options::default();
    let db = options.fontdb_mut();
    for bytes in files {
        db.load_font_data(bytes);
    }
    db.set_sans_serif_family(&name);
    db.set_serif_family(&name);
    db.set_monospace_family(&name);
    db.set_cursive_family(&name);
    db.set_fantasy_family(&name);
    options.font_family = name.clone();

    Ok(Engine {
        family: name,
        renderer,
        options,
    })
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Mermaid 文字轉 SVG。
///
/// 前面加一行設定：標籤不用 HTML（`foreignObject`，resvg 不支援，流程圖的文字會整個消失）、
/// 字型用編輯區的字型、連線上標籤的底色不透明（預設是半透明，線會從文字中間穿過去）。
fn to_svg(engine: &Engine, code: &str) -> Result<String, String> {
    let family = json_escape(&engine.family);
    let source = format!(
        "%%{{init: {{\"htmlLabels\": false, \"fontFamily\": \"{family}\", \"themeVariables\": {{\"fontFamily\": \"{family}\", \"edgeLabelBackground\": \"#ffffff\"}}, \"flowchart\": {{\"htmlLabels\": false}}}} }}%%\n{code}"
    );
    let output = engine
        .renderer
        .render_svg(&source)
        .map_err(|e| format!("{e}"))?;
    Ok(make_edge_labels_opaque(output.svg()))
}

/// 連線上標籤的底色在樣式表裡寫死了 50% 不透明（流程圖是 `.edgeLabel rect`，狀態圖還有更具體的
/// `.edgeLabel .label rect`），線會從文字中間透出來。把這些規則的不透明度改成 1。
fn make_edge_labels_opaque(svg: &str) -> String {
    let (Some(start), Some(end)) = (svg.find("<style"), svg.find("</style>")) else {
        return svg.to_owned();
    };
    if end <= start {
        return svg.to_owned();
    }
    let css: String = svg[start..end]
        .split_inclusive('}')
        .map(|rule| {
            let selector = rule.split('{').next().unwrap_or("");
            if selector.contains(".edgeLabel") && selector.contains("rect") {
                rule.replace("opacity:0.5", "opacity:1")
            } else {
                rule.to_owned()
            }
        })
        .collect();
    format!("{}{}{}", &svg[..start], css, &svg[end..])
}

/// 解析 SVG（文字在這一步依字型資料庫排好）。
fn parse(engine: &Engine, svg: &str) -> Result<Svg, String> {
    let tree = resvg::usvg::Tree::from_str(svg, &engine.options).map_err(|e| e.to_string())?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w >= 1.0 && h >= 1.0) {
        return Err(t("圖的大小不正確").into());
    }
    Ok(Svg {
        text: svg.to_owned(),
        tree,
        size: (w, h),
    })
}

/// 這段 Mermaid 文字轉出來的 SVG 原文（轉過才有；用在「複製 SVG」）。
pub fn svg_text(code: &str) -> Option<String> {
    STATE.with(|state| match state.borrow().svgs.get(&hash_of(code)) {
        Some(Ok(svg)) => Some(svg.text.clone()),
        _ => None,
    })
}

/// 圖裡所有的文字標籤（一個標籤一行，依繪製順序；轉過才有）。
pub fn plain_text(code: &str) -> Option<String> {
    fn walk(group: &resvg::usvg::Group, out: &mut Vec<String>) {
        for node in group.children() {
            match node {
                resvg::usvg::Node::Group(g) => walk(g, out),
                resvg::usvg::Node::Text(text) => {
                    let line: String = text.chunks().iter().map(|c| c.text()).collect();
                    if !line.trim().is_empty() {
                        out.push(line);
                    }
                }
                _ => {}
            }
        }
    }
    STATE.with(|state| match state.borrow().svgs.get(&hash_of(code)) {
        Some(Ok(svg)) => {
            let mut lines = Vec::new();
            walk(svg.tree.root(), &mut lines);
            Some(lines.join("\n"))
        }
        _ => None,
    })
}

/// 複製到剪貼簿用的圖：原始大小的 2 倍取樣，貼到別的程式再放大也還清楚。
pub fn clipboard_image(code: &str) -> Option<egui::ColorImage> {
    STATE.with(|state| {
        let svg = match state.borrow().svgs.get(&hash_of(code)) {
            Some(Ok(svg)) => svg.clone(),
            _ => return None,
        };
        let scale = 2.0_f32
            .min(MAX_SIDE_PX / svg.size.0)
            .min(MAX_SIDE_PX / svg.size.1);
        let (w, h) = (
            ((svg.size.0 * scale).round() as u32).max(1),
            ((svg.size.1 * scale).round() as u32).max(1),
        );
        let pixels = rasterize(&svg, w, h).ok()?;
        Some(egui::ColorImage::from_rgba_premultiplied(
            [w as usize, h as usize],
            &pixels,
        ))
    })
}

/// 把 SVG 畫成剛好 `px_w` × `px_h` 個像素（白底）。回傳預乘 alpha 的 RGBA。
fn rasterize(svg: &Svg, px_w: u32, px_h: u32) -> Result<Vec<u8>, String> {
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(px_w, px_h).ok_or_else(|| t("圖太大").to_owned())?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    let transform = resvg::tiny_skia::Transform::from_scale(
        px_w as f32 / svg.size.0,
        px_h as f32 / svg.size.1,
    );
    resvg::render(&svg.tree, transform, &mut pixmap.as_mut());
    Ok(pixmap.data().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 測試用的轉換資源；機器上沒有任何字型（例如精簡的容器）時回傳 `None`，測試跳過。
    fn engine() -> Option<Engine> {
        build_engine(None).ok()
    }

    const FLOW: &str = "flowchart LR\n  A[開始] -->|傳送| B[結束]";

    #[test]
    fn flowchart_has_no_foreign_object_so_text_survives_resvg() {
        let Some(engine) = engine() else { return };
        let svg = to_svg(&engine, FLOW).unwrap();
        assert!(!svg.contains("<foreignObject"), "標籤不能用 HTML，resvg 畫不出來");
        assert!(svg.contains("<svg"));
    }

    #[test]
    fn edge_label_background_is_opaque() {
        let Some(engine) = engine() else { return };
        // merman 若改了樣式表的寫法，這個取代就失效，線會從標籤文字穿過去；這裡擋住。
        // 流程圖和狀態圖的連線標籤各有一條規則，都要檢查
        for source in [
            FLOW,
            "stateDiagram-v2\n  [*] --> 待機\n  待機 --> 執行 : 開始\n  執行 --> 待機 : 結束",
        ] {
            let svg = to_svg(&engine, source).unwrap();
            let start = svg.find("<style").expect("SVG 有樣式表");
            let end = svg.find("</style>").expect("SVG 有樣式表");
            let rules: Vec<&str> = svg[start..end]
                .split_inclusive('}')
                .filter(|rule| {
                    let selector = rule.split('{').next().unwrap_or("");
                    selector.contains(".edgeLabel") && selector.contains("rect")
                })
                .collect();
            assert!(!rules.is_empty(), "找不到連線標籤的底色規則：{source}");
            for rule in rules {
                assert!(!rule.contains("opacity:0.5"), "連線標籤的底色要不透明：{rule}");
            }
        }
    }

    #[test]
    fn svg_uses_the_editor_font() {
        let Some(engine) = engine() else { return };
        let svg = to_svg(&engine, FLOW).unwrap();
        assert!(svg.contains(&engine.family), "SVG 要寫編輯區的字型名稱");
    }

    #[test]
    fn invalid_diagram_reports_an_error() {
        let Some(engine) = engine() else { return };
        assert!(to_svg(&engine, "這不是 mermaid").is_err());
    }

    #[test]
    fn copy_helpers_give_the_svg_text_and_an_image() {
        if engine().is_none() {
            return;
        }
        set_font_family(None);
        assert!(svg_text(FLOW).is_none(), "還沒轉過，沒有 SVG");
        STATE.with(|state| {
            svg_for(&mut state.borrow_mut(), hash_of(FLOW), FLOW).expect("轉得出來");
        });
        assert!(svg_text(FLOW).unwrap().contains("<svg"));
        let image = clipboard_image(FLOW).unwrap();
        assert!(image.size[0] > 1 && image.size[1] > 1);
        assert!(clipboard_image("沒轉過的圖").is_none());
        let plain = plain_text(FLOW).unwrap();
        for label in ["開始", "傳送", "結束"] {
            assert!(plain.lines().any(|l| l == label), "缺少 {label}：{plain:?}");
        }
        assert!(plain_text("沒轉過的圖").is_none());
    }

    #[test]
    fn rasterizes_to_exactly_the_requested_pixel_size_with_ink() {
        let Some(engine) = engine() else { return };
        let svg = parse(&engine, &to_svg(&engine, FLOW).unwrap()).unwrap();
        // 同一份 SVG 畫成不同大小：像素數剛好等於要求的大小（不是拉伸固定大小的圖）
        for (w, h) in [(120, 40), (333, 101), (900, 300)] {
            let pixels = rasterize(&svg, w, h).unwrap();
            assert_eq!(pixels.len(), (w * h * 4) as usize);
            // 白底上要有線和字
            assert!(pixels.chunks(4).any(|p| p[0] < 128), "{w}x{h} 是空白的");
        }
    }
}
