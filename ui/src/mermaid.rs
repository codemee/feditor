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
use std::sync::{mpsc, Arc};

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

/// `render` 的結果。轉換與取樣都在背景執行緒做，畫面不會被卡住：還沒好時回傳 `Busy`，
/// 好了會自動重畫。
pub enum Drawn {
    Ready(Rc<Diagram>),
    /// 還在畫。有的話附上這張圖之前畫好的版本（換大小、換主題時先拿來頂著，不要閃一下空白）。
    Busy(Option<Rc<Diagram>>),
    /// 畫不出來，附錯誤訊息。
    Failed(Rc<str>),
}

/// 轉換用的資源：merman 的排版器（量字寬用編輯區字型）和 resvg 的選項（字型資料庫）。
/// 只在背景執行緒裡使用。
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

/// 圖的外觀：深色或淺色主題，以及背景色（預覽窗格的底色；圖跟窗格融在一起，連線標籤的底色也用它）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub dark: bool,
    pub bg: [u8; 3],
}

impl Default for Look {
    fn default() -> Self {
        Self {
            dark: false,
            bg: [255, 255, 255],
        }
    }
}

impl Look {
    /// 依目前的介面主題與預覽窗格的底色。
    pub fn from_visuals(visuals: &egui::Visuals) -> Self {
        let bg = visuals.extreme_bg_color;
        Self {
            dark: visuals.dark_mode,
            bg: [bg.r(), bg.g(), bg.b()],
        }
    }

    fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.bg[0], self.bg[1], self.bg[2])
    }
}

// ── 背景執行緒 ──────────────────────────────────────────────

/// 交給背景執行緒的工作。
enum Job {
    /// Mermaid 文字 → SVG → 解析（排版最花時間）。
    Svg { key: u64, code: String, look: Look },
    /// 把解析好的 SVG 取樣成指定大小的像素。
    Raster {
        key: u64,
        code_key: u64,
        svg: Arc<Svg>,
        w: u32,
        h: u32,
        look: Look,
    },
}

/// 背景執行緒做完的結果。
enum Done {
    Svg {
        key: u64,
        result: Result<Arc<Svg>, String>,
    },
    Raster {
        key: u64,
        code_key: u64,
        w: u32,
        h: u32,
        result: Result<Vec<u8>, String>,
    },
    /// 取樣工作被略過了（同一張圖已經有更新的大小要求）。
    Skipped { key: u64 },
}

struct Worker {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<Done>,
}

/// 啟動背景執行緒。轉換資源（包含載入字型）在第一份工作來時才建立，且只在這條執行緒裡用。
/// 工作的傳送端被丟掉（換字型時）執行緒就會結束。
fn spawn_worker(family: Option<String>, ctx: egui::Context) -> Worker {
    let (jobs, jobs_rx) = mpsc::channel::<Job>();
    let (done_tx, done) = mpsc::channel::<Done>();
    let spawned = std::thread::Builder::new()
        .name("mermaid".into())
        .spawn(move || {
            let mut engine: Option<Result<Engine, String>> = None;
            while let Ok(first) = jobs_rx.recv() {
                let mut batch = vec![first];
                while let Ok(job) = jobs_rx.try_recv() {
                    batch.push(job);
                }
                // 縮放視窗時同一張圖會一直要求新的大小：只畫最新的，之前的略過
                let mut newest: HashMap<(*const Svg, u64), usize> = HashMap::new();
                for (i, job) in batch.iter().enumerate() {
                    if let Job::Raster { svg, code_key, .. } = job {
                        newest.insert((Arc::as_ptr(svg), *code_key), i);
                    }
                }
                let mut kept = Vec::with_capacity(batch.len());
                for (i, job) in batch.into_iter().enumerate() {
                    if let Job::Raster { svg, code_key, key, .. } = &job {
                        if newest.get(&(Arc::as_ptr(svg), *code_key)) != Some(&i) {
                            if done_tx.send(Done::Skipped { key: *key }).is_err() {
                                return;
                            }
                            continue;
                        }
                    }
                    kept.push(job);
                }
                // 先轉 SVG（畫面在等它），再取樣
                kept.sort_by_key(|job| matches!(job, Job::Raster { .. }));
                for job in kept {
                    let done = match job {
                        Job::Svg { key, code, look } => {
                            let engine = engine.get_or_insert_with(|| build_engine(family.as_deref()));
                            let result = match engine {
                                Ok(engine) => to_svg(engine, &code, look)
                                    .and_then(|text| parse(engine, &text))
                                    .map(Arc::new),
                                Err(message) => Err(message.clone()),
                            };
                            Done::Svg { key, result }
                        }
                        Job::Raster {
                            key,
                            code_key,
                            svg,
                            w,
                            h,
                            look,
                        } => {
                            Done::Raster {
                                key,
                                code_key,
                                w,
                                h,
                                result: rasterize(&svg, w, h, look),
                            }
                        }
                    };
                    if done_tx.send(done).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
    if spawned.is_err() {
        // 開不了執行緒：之後送工作會失敗，畫面顯示錯誤
    }
    Worker { jobs, done }
}

enum Slot<T> {
    Busy,
    Ready(T),
    Failed(Rc<str>),
}

#[derive(Default)]
struct State {
    /// 最近一次畫圖用的外觀；複製（文字、圖片、SVG）用的就是畫面上這一份。
    look: Look,
    /// 設定的編輯區字型家族；`None` 表示系統預設的等寬字型。
    family: Option<String>,
    /// 還沒啟動就是 `None`（第一張圖要畫時才啟動）。
    worker: Option<Worker>,
    /// 依 Mermaid 文字與外觀快取的 SVG。
    svgs: HashMap<u64, Slot<Arc<Svg>>>,
    /// 依文字、外觀加上像素大小快取的貼圖。
    textures: HashMap<u64, Slot<Rc<Diagram>>>,
    /// 每段 Mermaid 文字最近畫好的圖（換大小、換外觀、等新圖的時候先頂著）。
    latest: HashMap<u64, Rc<Diagram>>,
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
            state.worker = None;
            state.svgs.clear();
            state.textures.clear();
            state.latest.clear();
        }
    });
}

/// 收下背景執行緒做完的結果。
fn pump(state: &mut State, ctx: &egui::Context) {
    let ppp = ctx.pixels_per_point();
    let mut finished = Vec::new();
    if let Some(worker) = &state.worker {
        while let Ok(done) = worker.done.try_recv() {
            finished.push(done);
        }
    }
    for done in finished {
        match done {
            Done::Svg { key, result } => {
                let slot = match result {
                    Ok(svg) => Slot::Ready(svg),
                    Err(message) => Slot::Failed(Rc::from(message)),
                };
                state.svgs.insert(key, slot);
            }
            Done::Raster {
                key,
                code_key,
                w,
                h,
                result,
            } => match result {
                Ok(pixels) => {
                    let image =
                        egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &pixels);
                    let texture = ctx.load_texture(
                        format!("mermaid-{key:016x}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    let diagram = Rc::new(Diagram {
                        texture,
                        size: egui::vec2(w as f32 / ppp, h as f32 / ppp),
                    });
                    state.latest.insert(code_key, diagram.clone());
                    state.textures.insert(key, Slot::Ready(diagram));
                }
                Err(message) => {
                    state.textures.insert(key, Slot::Failed(Rc::from(message)));
                }
            },
            Done::Skipped { key } => {
                state.textures.remove(&key);
            }
        }
    }
}

/// 取得一張 Mermaid 圖，大小配合 `max_width`（點；圖比這個寬就縮小，不放大）。
/// 沒畫過的在背景畫，先回傳 `Busy`；畫好時會要求重畫。
pub fn render(ctx: &egui::Context, code: &str, max_width: f32, scale: f32, look: Look) -> Drawn {
    let ppp = ctx.pixels_per_point();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let state = &mut *state;
        state.look = look;
        pump(state, ctx);
        let code_key = hash_of(code);
        let svg_key = hash_of((code, look));
        let stale = state.latest.get(&code_key).cloned();

        let svg = match state.svgs.get(&svg_key) {
            Some(Slot::Ready(svg)) => svg.clone(),
            Some(Slot::Failed(message)) => return Drawn::Failed(message.clone()),
            Some(Slot::Busy) => return Drawn::Busy(stale),
            None => {
                if state.svgs.len() >= MAX_CACHED {
                    state.svgs.clear();
                }
                let family = state.family.clone();
                let worker = state
                    .worker
                    .get_or_insert_with(|| spawn_worker(family, ctx.clone()));
                let job = Job::Svg {
                    key: svg_key,
                    code: code.to_owned(),
                    look,
                };
                return match worker.jobs.send(job) {
                    Ok(()) => {
                        state.svgs.insert(svg_key, Slot::Busy);
                        Drawn::Busy(stale)
                    }
                    Err(_) => Drawn::Failed(Rc::from("mermaid worker stopped")),
                };
            }
        };

        // 顯示大小換算成整數像素，再換回點：貼圖的像素和螢幕像素一一對應
        let (w, h) = (svg.size.0 * scale, svg.size.1 * scale);
        let fit = (max_width.max(1.0) / w).min(1.0);
        let mut px = (w * fit * ppp, h * fit * ppp);
        let too_big = (MAX_SIDE_PX / px.0).min(MAX_SIDE_PX / px.1).min(1.0);
        px = (px.0 * too_big, px.1 * too_big);
        let (px_w, px_h) = ((px.0.round() as u32).max(1), (px.1.round() as u32).max(1));

        let key = hash_of((svg_key, px_w, px_h));
        match state.textures.get(&key) {
            Some(Slot::Ready(diagram)) => return Drawn::Ready(diagram.clone()),
            Some(Slot::Failed(message)) => return Drawn::Failed(message.clone()),
            Some(Slot::Busy) => return Drawn::Busy(stale),
            None => {}
        }
        if state.textures.len() >= MAX_CACHED {
            state.textures.clear();
        }
        let Some(worker) = state.worker.as_ref() else {
            return Drawn::Failed(Rc::from("mermaid worker stopped"));
        };
        let job = Job::Raster {
            key,
            code_key,
            svg,
            w: px_w,
            h: px_h,
            look,
        };
        match worker.jobs.send(job) {
            Ok(()) => {
                state.textures.insert(key, Slot::Busy);
                Drawn::Busy(stale)
            }
            Err(_) => Drawn::Failed(Rc::from("mermaid worker stopped")),
        }
    })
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

/// 深色主題的圓餅圖顏色（依序給各片）。
const PIE_DARK: [&str; 12] = [
    "#4e9af1", "#f5a623", "#7ed957", "#e56b6f", "#b48ead", "#56c2c2", "#f2d16b", "#ff8fab",
    "#9ccc65", "#ba68c8", "#4dd0e1", "#ffb74d",
];

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 放在原始碼前面的記號：表示這段是 DOT（Graphviz）而不是 Mermaid。圖的來源文字就是快取與複製用的鍵，
/// 所以記號直接帶在文字裡，其餘流程（背景轉換、取樣、貼圖、複製）兩種圖完全共用。
pub const DOT_PREFIX: &str = "\u{1}dot\n";

/// Mermaid 文字轉 SVG。
///
/// 前面加一行設定：標籤不用 HTML（`foreignObject`，resvg 不支援，流程圖的文字會整個消失）、
/// 字型用編輯區的字型、連線上標籤的底色不透明（預設是半透明，線會從文字中間穿過去）。
fn to_svg(engine: &Engine, code: &str, look: Look) -> Result<String, String> {
    if let Some(dot) = code.strip_prefix(DOT_PREFIX) {
        return dot_to_svg(engine, dot, look);
    }
    let family = json_escape(&engine.family);
    let theme = if look.dark { "dark" } else { "default" };
    let bg = look.hex();
    // 深色主題預設的圓餅圖第一片幾乎是黑的、看不清楚：換成亮一點的一組顏色，切片的邊線用背景色
    let pie = if look.dark {
        let colors = PIE_DARK
            .iter()
            .enumerate()
            .map(|(i, c)| format!("\"pie{}\": \"{c}\"", i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        format!(", {colors}, \"pieStrokeColor\": \"{bg}\", \"pieOuterStrokeColor\": \"#888888\", \"pieSectionTextColor\": \"#101010\"")
    } else {
        String::new()
    };
    let source = format!(
        "%%{{init: {{\"theme\": \"{theme}\", \"htmlLabels\": false, \"fontFamily\": \"{family}\", \"themeVariables\": {{\"fontFamily\": \"{family}\", \"edgeLabelBackground\": \"{bg}\"{pie}}}, \"flowchart\": {{\"htmlLabels\": false}}}} }}%%\n{code}"
    );
    let output = engine
        .renderer
        .render_svg(&source)
        .map_err(|e| format!("{e}"))?;
    // 新的 neo 外觀把框線畫成漸層（深色時右邊會漸漸變得和底色一樣而消失）還加陰影；
    // 樣式表裡 neo 的規則都掛在 `data-look="neo"` 底下，拿掉這個屬性就會套用一般（classic）的規則
    let svg = output.svg().replace(" data-look=\"neo\"", "");
    Ok(make_edge_labels_opaque(&svg))
}

/// DOT（Graphviz）文字轉 SVG：用純 Rust 的 layout-rs 排版。它畫的顏色寫死是黑線白底，
/// 這裡換成目前主題的前景色與預覽的底色，深色主題才看得見。
fn dot_to_svg(engine: &Engine, code: &str, look: Look) -> Result<String, String> {
    use layout::backends::svg::SVGWriter;
    use layout::gv::{DotParser, GraphBuilder};
    // 第三方排版程式：遇到沒想到的輸入而 panic，也只是這張圖畫不出來
    let svg = std::panic::catch_unwind(|| -> Result<String, String> {
        let graph = DotParser::new(code).process()?;
        let mut builder = GraphBuilder::new();
        builder.visit_graph(&graph);
        let mut visual = builder.get();
        let mut writer = SVGWriter::new();
        visual.do_it(false, false, false, &mut writer);
        Ok(writer.finalize())
    })
    .map_err(|_| "layout panicked".to_owned())??;
    let (fg, node_fill) = if look.dark { ("#e0e0e0", look.hex()) } else { ("#000000", "#ffffff".to_owned()) };
    // 深色主題：自己指定的淺色填色（例如 lightblue）配上淺色字會看不清楚，把填色往背景色混暗
    let svg = if look.dark { darken_fills(&svg, look.bg) } else { svg };
    Ok(svg
        .replace("#000000ff", fg)
        .replace("#ffffffff", &node_fill)
        .replace("Times, serif", &format!("{}, sans-serif", engine.family))
        .replace("</style>", &format!("text {{ fill: {fg}; }}\n</style>")))
}
/// 把 SVG 裡 `fill="#rrggbbaa"` 的顏色和背景色各取一半混合（白色與黑色不動，它們另外處理）。
fn darken_fills(svg: &str, bg: [u8; 3]) -> String {
    const KEY: &str = "fill=\"#";
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(at) = rest.find(KEY) {
        let (head, tail) = rest.split_at(at + KEY.len());
        out.push_str(head);
        let hex: String = tail.chars().take(8).collect();
        let parsed = (hex.len() == 8)
            .then(|| (0..3).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)).collect::<Result<Vec<_>, _>>().ok())
            .flatten();
        match parsed {
            Some(c) if c != [255, 255, 255] && c != [0, 0, 0] => {
                for (i, v) in c.iter().enumerate() {
                    out.push_str(&format!("{:02x}", ((u16::from(*v) + u16::from(bg[i])) / 2) as u8));
                }
                out.push_str(&hex[6..]);
                rest = &tail[8..];
            }
            _ => rest = tail,
        }
    }
    out.push_str(rest);
    out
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

/// 畫面上這張圖（目前的外觀）在 `svgs` 裡的鍵。
fn shown_key(state: &State, code: &str) -> u64 {
    hash_of((code, state.look))
}

/// 這段 Mermaid 文字轉出來的 SVG 原文（轉過才有；用在「複製 SVG」）。
pub fn svg_text(code: &str) -> Option<String> {
    STATE.with(|state| match state.borrow().svgs.get(&shown_key(&state.borrow(), code)) {
        Some(Slot::Ready(svg)) => Some(svg.text.clone()),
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
    STATE.with(|state| match state.borrow().svgs.get(&shown_key(&state.borrow(), code)) {
        Some(Slot::Ready(svg)) => {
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
        let look = state.borrow().look;
        let svg = match state.borrow().svgs.get(&shown_key(&state.borrow(), code)) {
            Some(Slot::Ready(svg)) => svg.clone(),
            _ => return None,
        };
        let scale = 2.0_f32
            .min(MAX_SIDE_PX / svg.size.0)
            .min(MAX_SIDE_PX / svg.size.1);
        let (w, h) = (
            ((svg.size.0 * scale).round() as u32).max(1),
            ((svg.size.1 * scale).round() as u32).max(1),
        );
        let pixels = rasterize(&svg, w, h, look).ok()?;
        Some(egui::ColorImage::from_rgba_premultiplied(
            [w as usize, h as usize],
            &pixels,
        ))
    })
}

/// 把 SVG 畫成剛好 `px_w` × `px_h` 個像素（底色是 `look.bg`）。回傳預乘 alpha 的 RGBA。
fn rasterize(svg: &Svg, px_w: u32, px_h: u32, look: Look) -> Result<Vec<u8>, String> {
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(px_w, px_h).ok_or_else(|| t("圖太大").to_owned())?;
    pixmap.fill(resvg::tiny_skia::Color::from_rgba8(look.bg[0], look.bg[1], look.bg[2], 255));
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
    fn dark_theme_darkens_custom_fills_but_not_white_or_black() {
        let svg = r##"<rect fill="#add8e6ff"/><rect fill="#ffffffff"/><rect fill="#000000ff"/><path fill="transparent"/>"##;
        let out = darken_fills(svg, [0x10, 0x10, 0x10]);
        assert!(out.contains("fill=\"#5e747bff\""), "{out}");
        assert!(out.contains("fill=\"#ffffffff\"") && out.contains("fill=\"#000000ff\"") && out.contains("fill=\"transparent\""));
    }
    #[test]
    fn rendering_happens_in_the_background_and_ends_ready() {
        if engine().is_none() {
            return;
        }
        set_font_family(None);
        let ctx = egui::Context::default();
        let look = Look::default();
        // 第一次呼叫不會等：先是「還在畫」
        assert!(matches!(render(&ctx, FLOW, 600.0, 1.0, look), Drawn::Busy(None)));
        let started = std::time::Instant::now();
        let diagram = loop {
            match render(&ctx, FLOW, 600.0, 1.0, look) {
                Drawn::Ready(d) => break d,
                Drawn::Failed(m) => panic!("畫失敗：{m}"),
                Drawn::Busy(_) => {}
            }
            assert!(started.elapsed().as_secs() < 60, "背景一直沒畫完");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(diagram.size.x >= 1.0 && diagram.size.y >= 1.0);
        // 換外觀：新圖還沒好之前，先拿舊的頂著
        let dark = Look { dark: true, bg: [0, 0, 0] };
        assert!(matches!(render(&ctx, FLOW, 600.0, 1.0, dark), Drawn::Busy(Some(_))));
        // 語法錯誤：背景轉換失敗，回報錯誤
        let bad = "這不是 mermaid";
        let started = std::time::Instant::now();
        loop {
            match render(&ctx, bad, 600.0, 1.0, look) {
                Drawn::Failed(_) => break,
                Drawn::Ready(_) => panic!("不該畫得出來"),
                Drawn::Busy(_) => {}
            }
            assert!(started.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[test]
    fn dark_look_changes_the_theme_and_the_edge_label_background() {
        let Some(engine) = engine() else { return };
        let dark = Look { dark: true, bg: [0x10, 0x20, 0x30] };
        let light = to_svg(&engine, FLOW, Look::default()).unwrap();
        let night = to_svg(&engine, FLOW, dark).unwrap();
        assert_ne!(light, night, "深色主題的 SVG 要不一樣");
        assert!(night.contains("#102030"), "連線標籤底色要用窗格底色");
        assert!(!night.contains(" data-look=\"neo\""), "neo 外觀的框線是漸層（右邊會消失）");
        let state = to_svg(&engine, "stateDiagram-v2\n  [*] --> 待機\n  待機 --> 執行 : 開始", dark).unwrap();
        assert!(!state.contains(" data-look=\"neo\""), "狀態圖也一樣");
        let pie = to_svg(&engine, "pie title 寵物\n  \"狗\" : 386\n  \"貓\" : 85", dark).unwrap();
        assert!(pie.contains("#4e9af1"), "深色圓餅圖要用亮的配色");
        // 背景色真的填進點陣圖
        let svg = parse(&engine, &night).unwrap();
        let px = rasterize(&svg, 40, 20, dark).unwrap();
        assert_eq!(&px[0..4], &[0x10, 0x20, 0x30, 255]);
    }
    /// 說明文件（README 與 docs）裡所有 ```mermaid 區塊都要畫得出來：改文件時打錯語法會在這裡被抓到。
    /// 這只保證 FEditor 自己的預覽畫得出來；GitHub 用的 Mermaid 版本不同，推上去之後仍要看一眼。
    #[test]
    fn every_mermaid_block_in_the_docs_renders() {
        let Some(engine) = engine() else { return };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files: Vec<std::path::PathBuf> = ["README.md", "README.en.md"]
            .iter()
            .map(|f| root.join(f))
            .collect();
        files.extend(
            std::fs::read_dir(root.join("docs"))
                .unwrap()
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "md")),
        );
        let mut count = 0;
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let mut block: Option<Vec<&str>> = None;
            for (i, line) in text.lines().enumerate() {
                match (&mut block, line.trim_end()) {
                    (None, "```mermaid") => block = Some(Vec::new()),
                    (Some(lines), "```") => {
                        let code = lines.join("\n");
                        if let Err(e) = to_svg(&engine, &code, Look::default()) {
                            panic!("{} 第 {} 行附近的 mermaid 區塊畫不出來：{e}", file.display(), i + 1);
                        }
                        count += 1;
                        block = None;
                    }
                    (Some(lines), l) => lines.push(l),
                    _ => {}
                }
            }
        }
        assert!(count > 0, "至少要有一個 mermaid 區塊");
    }
    #[test]
    fn flowchart_has_no_foreign_object_so_text_survives_resvg() {
        let Some(engine) = engine() else { return };
        let svg = to_svg(&engine, FLOW, Look::default()).unwrap();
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
            let svg = to_svg(&engine, source, Look::default()).unwrap();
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
        let svg = to_svg(&engine, FLOW, Look::default()).unwrap();
        assert!(svg.contains(&engine.family), "SVG 要寫編輯區的字型名稱");
    }

    #[test]
    fn invalid_diagram_reports_an_error() {
        let Some(engine) = engine() else { return };
        assert!(to_svg(&engine, "這不是 mermaid", Look::default()).is_err());
    }

    #[test]
    fn copy_helpers_give_the_svg_text_and_an_image() {
        if engine().is_none() {
            return;
        }
        set_font_family(None);
        assert!(svg_text(FLOW).is_none(), "還沒轉過，沒有 SVG");
        let svg = parse(&engine().unwrap(), &to_svg(&engine().unwrap(), FLOW, Look::default()).unwrap()).unwrap();
        STATE.with(|state| {
            state
                .borrow_mut()
                .svgs
                .insert(hash_of((FLOW, Look::default())), Slot::Ready(Arc::new(svg)));
        });
        assert!(svg_text(FLOW).unwrap().contains("<svg"));
        let image = clipboard_image(FLOW).unwrap();
        assert!(image.size()[0] > 1 && image.size()[1] > 1);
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
        let svg = parse(&engine, &to_svg(&engine, FLOW, Look::default()).unwrap()).unwrap();
        // 同一份 SVG 畫成不同大小：像素數剛好等於要求的大小（不是拉伸固定大小的圖）
        for (w, h) in [(120, 40), (333, 101), (900, 300)] {
            let pixels = rasterize(&svg, w, h, Look::default()).unwrap();
            assert_eq!(pixels.len(), (w * h * 4) as usize);
            // 白底上要有線和字
            assert!(pixels.chunks(4).any(|p| p[0] < 128), "{w}x{h} 是空白的");
        }
    }
}
