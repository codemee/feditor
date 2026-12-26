//! 字型：向作業系統查詢等寬字型、列出可選的等寬字型家族、建立 egui 的字型設定，
//! 並讓拉丁字母與中文字落在同一條基準線上。

use eframe::egui;
use fontique::{
    Collection, CollectionOptions, FamilyInfo, FontInfo, FontStyle, GenericFamily, SourceCache,
    SourceCacheOptions,
};
use std::sync::Arc;

/// 載入好的字型檔。
pub struct LoadedFont {
    /// 字型檔內容。
    pub bytes: Vec<u8>,
    /// 在字型集合檔（.ttc）裡的索引；一般字型檔為 0。
    pub index: u32,
}

fn new_collection() -> (Collection, SourceCache) {
    (
        Collection::new(CollectionOptions {
            shared: false,
            system_fonts: true,
        }),
        SourceCache::new(SourceCacheOptions::default()),
    )
}

/// 同一個家族有很多字重與斜體，挑「非斜體、字重最接近一般（400）」的那一款。
fn regular_face(family: &FamilyInfo) -> Option<&FontInfo> {
    family
        .fonts()
        .iter()
        .filter(|f| f.style() == FontStyle::Normal)
        .min_by(|a, b| {
            (a.weight().value() - 400.0)
                .abs()
                .total_cmp(&(b.weight().value() - 400.0).abs())
        })
}

fn load_face(family: &FamilyInfo, cache: &mut SourceCache) -> Option<LoadedFont> {
    let face = regular_face(family)?;
    let blob = face.load(Some(cache))?;
    Some(LoadedFont {
        bytes: blob.as_ref().to_vec(),
        index: face.index(),
    })
}

/// 載入指定家族的「一般粗細」字型。`None` 表示作業系統預設的等寬字型。找不到時回傳 `None`。
///
/// 預設等寬字型是透過 `fontique` 使用平台自己的對應（Windows 的 DirectWrite、macOS 的
/// CoreText、Linux 的 fontconfig）查出來的，不寫死任何字型名稱。
pub fn load_family(name: Option<&str>) -> Option<LoadedFont> {
    let (mut collection, mut cache) = new_collection();
    match name {
        Some(name) => {
            let family = collection.family_by_name(name)?;
            load_face(&family, &mut cache)
        }
        None => {
            let ids: Vec<_> = collection
                .generic_families(GenericFamily::Monospace)
                .collect();
            ids.into_iter().find_map(|id| {
                let family = collection.family(id)?;
                load_face(&family, &mut cache)
            })
        }
    }
}

/// 作業系統預設的等寬字型家族名稱。
pub fn default_monospace_name() -> Option<String> {
    let (mut collection, _) = new_collection();
    let id = collection
        .generic_families(GenericFamily::Monospace)
        .next()?;
    collection.family_name(id).map(str::to_owned)
}

/// 這個字型是不是等寬：比對幾個寬度差很多的字元（`i`、`l`、`m`、`W`、`.`、`0`）的字寬，
/// 全部一樣才算。不看字型檔裡的「等寬」旗標，因為有不少字型旗標標錯。
/// 缺少這些拉丁字元的字型（例如純中文字型）不算等寬，因為不適合當程式碼字型。
pub fn is_monospace(bytes: &[u8], index: u32) -> bool {
    use skrifa::{
        FontRef, MetadataProvider,
        instance::{LocationRef, Size},
    };
    let Ok(font) = FontRef::from_index(bytes, index) else {
        return false;
    };
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let mut widths = Vec::with_capacity(6);
    for ch in ['i', 'l', 'm', 'W', '.', '0'] {
        let Some(width) = charmap
            .map(ch)
            .and_then(|glyph| metrics.advance_width(glyph))
        else {
            return false;
        };
        widths.push(width);
    }
    widths.windows(2).all(|w| (w[0] - w[1]).abs() < 1.0)
}

/// 這個字型的拉丁字母能不能「正常地」畫出來？
///
/// 只比對字寬還不夠。有些老字型（細明體、MS Gothic 等）的拉丁字母是**內嵌的彩色點陣**，
/// egui 對這種字形不會依文字顏色上色，畫在淺色或深色底上都變成看不見，編輯器就像壞掉一樣。
/// 這種字型就算字寬一致也不能給使用者選。
///
/// 判斷方式不去猜字型檔的內部結構，而是用 egui 真正的排版與點陣化流程去試：
/// 排一個 `Fox`，每個字都要產生非空、而且不是「自帶顏色」的字形才算數。
/// 字級不影響結果（我實測過 9 到 32 點），所以只用 16 點檢查一次。
pub fn renders_latin(bytes: Vec<u8>, index: u32) -> bool {
    let mut fonts = egui::FontDefinitions::default();
    let mut data = egui::FontData::from_owned(bytes);
    data.index = index;
    fonts.font_data.insert("probe".into(), Arc::new(data));
    // 只放這一個字型、不放後備字型：缺字或畫不出來時不會被別的字型蓋過去
    fonts
        .families
        .insert(egui::FontFamily::Monospace, vec!["probe".into()]);

    let ctx = egui::Context::default();
    ctx.set_fonts(fonts);
    run_headless_pass(&ctx, |_| {}); // 字型設定下一個 pass 才生效
    let mut ok = false;
    run_headless_pass(&ctx, |ui| {
        let galley = ui.painter().layout_no_wrap(
            "Fox".to_owned(),
            egui::FontId::monospace(16.0),
            egui::Color32::WHITE,
        );
        ok = galley
            .rows
            .first()
            .is_some_and(|row| is_visible_text(&row.row.glyphs, 3));
    });
    ok
}

/// 這些字形是不是「看得見的一般文字」：數量對、每個都有非空的貼圖、而且不是自帶顏色的點陣。
fn is_visible_text(glyphs: &[egui::epaint::text::Glyph], expected: usize) -> bool {
    glyphs.len() == expected
        && glyphs
            .iter()
            .all(|g| !g.is_color && g.uv_rect.size.x > 0.0 && g.uv_rect.size.y > 0.0)
}

/// 列出系統上所有「等寬」字型家族的名稱（已排序、去重）。
///
/// 要逐一開啟字型檔檢查，家族很多時要花數百毫秒，所以應該在背景執行緒呼叫。
pub fn list_monospace_families() -> Vec<String> {
    let (mut collection, mut cache) = new_collection();
    let names: Vec<String> = collection.family_names().map(str::to_owned).collect();
    let mut result: Vec<String> = names
        .into_iter()
        // 以 @ 開頭的是直書用的字型變體，不是獨立的字型
        .filter(|name| !name.is_empty() && !name.starts_with('@'))
        .filter(|name| {
            collection
                .family_by_name(name)
                .and_then(|family| load_face(&family, &mut cache))
                .is_some_and(|font| {
                    is_monospace(&font.bytes, font.index) && renders_latin(font.bytes, font.index)
                })
        })
        .collect();
    result.sort_by_key(|name| name.to_lowercase());
    result.dedup();
    result
}

/// 在沒有視窗的 egui context 上跑一個 pass，丟棄輸出。
/// 只為了讓字型設定生效、取得排版結果。輸出裡有待上傳的貼圖，必須先清掉再丟棄，
/// 否則 debug 版本會在丟棄時 panic。
pub fn run_headless_pass(ctx: &egui::Context, run_ui: impl FnMut(&mut egui::Ui)) {
    let mut output = ctx.run_ui(egui::RawInput::default(), run_ui);
    output.textures_delta.clear();
}

/// 建立字型設定：編輯區用指定的等寬字型（`None` 或找不到時用系統預設），
/// 中文字形用微軟正黑體補（egui 會讓後備字型的字落在主字型的基準線上，不必自己補償）。
#[cfg(test)]
pub fn build_fonts(family: Option<&str>) -> egui::FontDefinitions {
    build_fonts_with(family, None)
}

/// 終端機專用的字型家族名稱（見 [`build_fonts_with`]）。
pub fn terminal_family() -> egui::FontFamily {
    egui::FontFamily::Name("terminal".into())
}

/// 終端機畫面用的字型。這個 `ctx` 還沒裝過終端機字型家族時（例如測試用的空白 context）退回一般等寬字型。
pub fn terminal_font(ctx: &egui::Context, size: f32) -> egui::FontId {
    let installed = ctx.fonts_mut(|f| f.definitions().families.contains_key(&terminal_family()));
    if installed {
        egui::FontId::new(size, terminal_family())
    } else {
        egui::FontId::monospace(size)
    }
}

/// 同 [`build_fonts`]，另外建立終端機專用的字型家族 [`terminal_family`]：
/// `terminal` 有指定（而且畫得出拉丁字母）就放在最前面，後面接編輯區的等寬字型鏈當後備；
/// `None` 時終端機直接跟著編輯區。
pub fn build_fonts_with(family: Option<&str>, terminal: Option<&str>) -> egui::FontDefinitions {
    let mut fonts = build_editor_fonts(family);
    let mut chain = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let chosen = terminal
        .and_then(|name| load_family(Some(name)))
        .filter(|font| renders_latin(font.bytes.clone(), font.index));
    if let Some(font) = chosen {
        let mut data = egui::FontData::from_owned(font.bytes);
        data.index = font.index;
        fonts
            .font_data
            .insert("terminal-mono".into(), Arc::new(data));
        chain.insert(0, "terminal-mono".into());
        fonts.families.insert(terminal_family(), chain);
    } else {
        fonts.families.insert(terminal_family(), chain);
    }
    fonts
}

fn build_editor_fonts(family: Option<&str>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();

    // 中文字形：Windows 優先用微軟正黑體。找不到時，以及其他系統，由 egui 的系統字型後備機制補：
    // 它會依系統語言挑字型，在這裡指定反而會改變原本的外觀與行高
    if let Some(bytes) = cfg!(windows).then(preferred_cjk_font).flatten() {
        fonts
            .font_data
            .insert("cjk".into(), Arc::new(egui::FontData::from_static(bytes)));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("cjk".into());
        }
    }

    // 符號後備：⏵ ⏸ 這類媒體／技術符號，等寬字型和 egui 內建字型都沒有，Windows Terminal 會退到 Segoe UI Symbol，
    // 這邊照做，不然 Claude Code 的「⏵⏵ auto mode」會變成兩個缺字方框。放在最後，只補缺的字。
    if let Some(bytes) = symbol_font_bytes() {
        let mut data = egui::FontData::from_static(bytes);
        // macOS 的 Apple Symbols 畫出來的符號比旁邊的文字小，放大一點。
        // 不用再往下位移：egui 0.38 起後備字型會對齊主字型的基準線，舊版補的 y_offset_factor 0.15 反而讓符號偏下。
        #[cfg(target_os = "macos")]
        {
            data.tweak.scale = 1.1;
        }
        fonts.font_data.insert("symbols".into(), Arc::new(data));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("symbols".into());
        }
    }

    // macOS 再補 Menlo：Claude Code 轉圈動畫的 ✢ (U+2722)、✽ (U+273D)，使用者選的等寬字型、egui 內建字型
    // 和 Apple Symbols 都沒有，會變成缺字方框。放在整條字型鏈的最後，只補前面都缺的字，
    // 不會改變其他字元原本用的字型。
    #[cfg(target_os = "macos")]
    if let Some((bytes, index)) = menlo_font() {
        let mut data = egui::FontData::from_static(bytes);
        data.index = index;
        fonts.font_data.insert("menlo".into(), Arc::new(data));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("menlo".into());
        }
    }

    // 指定的字型放在等寬家族的最前面；指定的找不到就用系統預設的。
    // egui 內建的字型留在後面當後備。
    // 指定的字型若畫不出拉丁字母（例如設定檔裡是手動改的，或是舊版存下來的），也退回預設，
    // 不能讓編輯區變成一片空白。
    let chosen = family
        .and_then(|name| load_family(Some(name)))
        .filter(|font| renders_latin(font.bytes.clone(), font.index))
        .or_else(|| load_family(None));
    if let Some(font) = chosen {
        let mut data = egui::FontData::from_owned(font.bytes);
        data.index = font.index;
        fonts
            .font_data
            .insert("system-mono".into(), Arc::new(data));
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "system-mono".into());
    }
    fonts
}

/// 指名的繁體中文黑體，依序找，用系統上第一個有的。先列系統內建的，外觀才會固定；
/// 只問系統的話，macOS 可能給簡體的 Heiti SC，Linux 可能給明體。
#[cfg(windows)]
const CJK_FAMILIES: &[&str] = &["Microsoft JhengHei", "Noto Sans CJK TC", "Noto Sans TC"];
#[cfg(target_os = "macos")]
const CJK_FAMILIES: &[&str] = &["PingFang TC", "Heiti TC"];
#[cfg(not(any(windows, target_os = "macos")))]
const CJK_FAMILIES: &[&str] = &[
    "Noto Sans CJK TC",
    "Noto Sans TC",
    "Source Han Sans TC",
    "Source Han Sans TW",
];

fn named_cjk_families(collection: &mut Collection) -> Vec<fontique::FamilyId> {
    CJK_FAMILIES
        .iter()
        .filter_map(|name| collection.family_id(name))
        .collect()
}

/// 可以拿來補中文字的字型家族，最適合的在前面：先是指名的，再來是系統替繁體中文
/// （以及不分地區的漢字）建議的。圖表與 SVG 預覽（svg_text.rs）共用這份順序。
fn cjk_families(collection: &mut Collection) -> Vec<fontique::FamilyId> {
    use fontique::{FallbackKey, Language, Script};
    let mut ids = named_cjk_families(collection);
    let han = Script::from_bytes(*b"Hani");
    let taiwan = Language::parse("zh-TW").ok();
    for locale in [taiwan.as_ref(), None] {
        ids.extend(collection.fallback_families(FallbackKey::new(han, locale)));
    }
    ids
}

/// 可以拿來補中文字的字型家族名稱，最適合的在前面。
pub(crate) fn cjk_family_names() -> Vec<String> {
    let (mut collection, _) = new_collection();
    cjk_families(&mut collection)
        .into_iter()
        .filter_map(|id| collection.family_name(id).map(str::to_owned))
        .collect()
}

/// CSS 通用字型名稱在這個系統上對應的家族名稱。
pub(crate) struct GenericFamilyNames {
    pub serif: Option<String>,
    pub sans_serif: Option<String>,
    pub monospace: Option<String>,
}

pub(crate) fn generic_family_names() -> GenericFamilyNames {
    let (mut collection, _) = new_collection();
    let mut name = |generic| {
        let id = collection.generic_families(generic).next()?;
        collection.family_name(id).map(str::to_owned)
    };
    GenericFamilyNames {
        serif: name(GenericFamily::Serif),
        sans_serif: name(GenericFamily::SansSerif),
        monospace: name(GenericFamily::Monospace),
    }
}

/// 指名的字型裡第一個畫得出中文的，內容只含那一款。整個程式只找一次、不釋放，
/// 讓字型設定重建時不必重複複製這份大檔案。
fn preferred_cjk_font() -> Option<&'static [u8]> {
    static BYTES: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
    *BYTES.get_or_init(|| first_cjk_face(named_cjk_families))
}

/// 圖表（Mermaid、DOT）用的中文後備字型；沒有指名的字型時，用系統建議的繁體中文字型。
///
/// 介面文字缺字時 egui 會自己向系統要字型，圖表沒有這個機制：畫圖的字型資料庫裡只有編輯區字型和這一個，
/// 給不出來的話中文就全部變成方框。
pub(crate) fn diagram_cjk_font() -> Option<&'static [u8]> {
    static BYTES: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
    *BYTES.get_or_init(|| preferred_cjk_font().or_else(|| first_cjk_face(cjk_families)))
}

fn first_cjk_face(
    families: fn(&mut Collection) -> Vec<fontique::FamilyId>,
) -> Option<&'static [u8]> {
    let (mut collection, mut cache) = new_collection();
    families(&mut collection)
        .into_iter()
        .find_map(|id| cjk_face(&mut collection, &mut cache, id))
}

/// 載入這個家族的一般粗細，取出單獨一款；畫不出中文的回傳 `None`。
fn cjk_face(
    collection: &mut Collection,
    cache: &mut SourceCache,
    id: fontique::FamilyId,
) -> Option<&'static [u8]> {
    let family = collection.family(id)?;
    let face = regular_face(&family)?;
    let blob = face.load(Some(cache))?;
    let (bytes, index) = (blob.as_ref(), face.index());
    // 新版 macOS 的蘋方用的是這裡畫不出來的字形格式，要確認真的有外框
    let drawable = |ch| has_outline(bytes, index, ch) == Some(true);
    if !"中文圖體".chars().all(drawable) {
        return None;
    }
    single_face(bytes, index).map(|bytes| &*Box::leak(bytes.into_boxed_slice()))
}

/// 這個字型裡的這個字有沒有外框可畫。字型沒有這個字時回傳 `None`。
pub(crate) fn has_outline(bytes: &[u8], index: u32, ch: char) -> Option<bool> {
    use skrifa::{FontRef, MetadataProvider};
    let font = FontRef::from_index(bytes, index).ok()?;
    let glyph = font.charmap().map(ch)?;
    Some(font.outline_glyphs().get(glyph).is_some())
}

/// 從字型集合檔（.ttc）取出一款，組成獨立的字型檔。
///
/// 畫圖的程式補缺字時，會用集合裡第一款有那個字的字型。Noto Sans CJK 的第一款是日文，
/// 整個檔案交過去的話，繁體中文會畫成日文字形。
fn single_face(bytes: &[u8], index: u32) -> Option<Vec<u8>> {
    use skrifa::{FontRef, raw::TableProvider as _};
    if !bytes.starts_with(b"ttcf") {
        return Some(bytes.to_vec());
    }
    let font = FontRef::from_index(bytes, index).ok()?;
    let directory = font.table_directory();
    let tables: Vec<_> = directory
        .table_records()
        .iter()
        .filter_map(|record| {
            let data = font.data_for_tag(record.tag())?;
            Some((record.tag(), record.checksum(), data.as_bytes()))
        })
        .collect();

    let count = u16::try_from(tables.len()).ok().filter(|n| *n > 0)?;
    let entry_selector = count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let header = 12 + 16 * tables.len();
    let size = header + tables.iter().map(|t| t.2.len() + 3).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend(directory.sfnt_version().to_be_bytes());
    for value in [
        count,
        search_range,
        entry_selector,
        count * 16 - search_range,
    ] {
        out.extend(value.to_be_bytes());
    }
    let mut offset = header;
    for (tag, checksum, data) in &tables {
        out.extend(tag.to_be_bytes());
        out.extend(checksum.to_be_bytes());
        out.extend(u32::try_from(offset).ok()?.to_be_bytes());
        out.extend(u32::try_from(data.len()).ok()?.to_be_bytes());
        offset += data.len().next_multiple_of(4);
    }
    for (_, _, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

/// 符號後備字型的資料（只讀一次；沒有這個檔就不補）：Windows 用 Segoe UI Symbol，macOS 用 Apple Symbols。
/// macOS 不指定的話，◐ ● 這類幾何符號會退到 Hiragino Sans，它的行距比一般字型大很多，
/// 含這種符號的標籤與狀態列文字整行都會被撐高。
fn symbol_font_bytes() -> Option<&'static [u8]> {
    static BYTES: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
    *BYTES.get_or_init(|| {
        #[cfg(target_os = "macos")]
        let path = "/System/Library/Fonts/Apple Symbols.ttf";
        #[cfg(not(target_os = "macos"))]
        let path = r"C:\Windows\Fonts\seguisym.ttf";
        std::fs::read(path)
            .ok()
            .map(|bytes| &*Box::leak(bytes.into_boxed_slice()))
    })
}

/// macOS 的 Menlo（檔案內容與 Menlo Regular 在 .ttc 裡的索引；只讀一次，沒有這個檔就不補）。
#[cfg(target_os = "macos")]
fn menlo_font() -> Option<(&'static [u8], u32)> {
    static BYTES: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
    // Menlo.ttc 的第 0 個是 Menlo Regular（1 是 Bold，2、3 是斜體）
    const REGULAR: u32 = 0;
    let bytes = (*BYTES.get_or_init(|| {
        std::fs::read("/System/Library/Fonts/Menlo.ttc")
            .ok()
            .map(|bytes| &*Box::leak(bytes.into_boxed_slice()))
    }))?;
    Some((bytes, REGULAR))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude Code 轉圈動畫的 ✢ ✽ 在 macOS 要有字可畫：Menlo 接在介面與等寬字型鏈的最後面，
    /// 而且載入的那一個字型（Menlo Regular）真的有這兩個字。
    #[cfg(target_os = "macos")]
    #[test]
    fn menlo_fills_in_claude_spinner_glyphs_on_macos() {
        use skrifa::{FontRef, MetadataProvider};
        let (bytes, index) = menlo_font().expect("macOS 應該有 Menlo");
        let font = FontRef::from_index(bytes, index).expect("Menlo 應該能解析");
        let charmap = font.charmap();
        for ch in ['✢', '✽'] {
            assert!(charmap.map(ch).is_some(), "Menlo 缺 {ch}");
        }
        let fonts = build_fonts(None);
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let chain = &fonts.families[&family];
            assert_eq!(
                chain.last().map(String::as_str),
                Some("menlo"),
                "{family:?} 的字型鏈最後應該是 Menlo：{chain:?}"
            );
        }
        // 終端機的字型鏈是從等寬字型鏈複製的，也要有
        let fonts = build_fonts_with(None, None);
        assert!(fonts.families[&terminal_family()].contains(&"menlo".to_string()));
    }

    /// 圖表的中文要有字可畫，而且只給一款字型：給整個 .ttc 的話，畫圖時會挑到裡面的日文字形。
    /// Linux 機器上沒有中文字型（例如精簡的容器、CI）就跳過；macOS 一定有，不能跳過。
    #[test]
    fn diagram_font_is_one_face_that_draws_chinese() {
        let Some(bytes) = diagram_cjk_font() else {
            assert!(!cfg!(target_os = "macos"), "macOS 應該找得到中文字型");
            eprintln!("這台機器沒有中文字型，跳過");
            return;
        };
        assert!(!bytes.starts_with(b"ttcf"), "應該只有一款字型");
        assert!("中文圖體".chars().all(|ch| has_outline(bytes, 0, ch) == Some(true)));
        // 有 Noto Sans CJK 的機器（Ubuntu 預設）要拿到繁體的那一款，不是第一款的日文
        if load_family(Some("Noto Sans CJK TC")).is_some() && cfg!(target_os = "linux") {
            use skrifa::{FontRef, MetadataProvider, string::StringId};
            let font = FontRef::new(bytes).unwrap();
            let name: String = font
                .localized_strings(StringId::FAMILY_NAME)
                .english_or_first()
                .unwrap()
                .chars()
                .collect();
            assert_eq!(name, "Noto Sans CJK TC");
        }
    }

    /// 向系統查到的要和 Windows 內建的微軟正黑體一模一樣：每個資料表都相同，字形、基準線與行高就不會變。
    #[cfg(windows)]
    #[test]
    fn windows_uses_the_regular_face_of_microsoft_jhenghei() {
        use skrifa::{FontRef, raw::TableProvider as _};
        let Ok(file) = std::fs::read(r"C:\Windows\Fonts\msjh.ttc") else {
            return; // 這台機器沒有微軟正黑體
        };
        let expected = FontRef::from_index(&file, 0).unwrap();
        let found = FontRef::new(preferred_cjk_font().expect("應該查得到微軟正黑體")).unwrap();
        let tags = |font: &FontRef| {
            let records = font.table_directory().table_records();
            records.iter().map(|r| r.tag()).collect::<Vec<_>>()
        };
        assert_eq!(tags(&found), tags(&expected));
        for tag in tags(&expected) {
            let table = |font: &FontRef| font.data_for_tag(tag).map(|d| d.as_bytes().to_vec());
            assert!(table(&found) == table(&expected), "{tag} 不一樣");
        }
        // 介面與等寬字型鏈都要用它
        let fonts = build_fonts(None);
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            assert!(fonts.families[&family].contains(&"cjk".to_string()));
        }
    }

    /// 家族名稱是否在清單裡（不分大小寫）；只有 Windows 的測試用到。
    #[cfg(windows)]
    fn contains(list: &[String], name: &str) -> bool {
        list.iter().any(|n| n.eq_ignore_ascii_case(name))
    }

    #[test]
    fn default_monospace_is_found_and_valid() {
        let font = load_family(None).expect("這台機器應該有預設的等寬字型");
        let name = default_monospace_name().expect("預設等寬字型應該有家族名稱");
        eprintln!(
            "系統預設等寬字型：{name}（{} KB，索引 {}）",
            font.bytes.len() / 1024,
            font.index
        );
        assert!(!name.is_empty());
        assert!(font.bytes.len() > 10_000, "字型檔太小，不像有效的字型");
        // TrueType: 00 01 00 00、OpenType(CFF): "OTTO"、TrueType 集合: "ttcf"
        let magic = &font.bytes[..4];
        assert!(
            magic == [0, 1, 0, 0] || magic == b"OTTO" || magic == b"ttcf" || magic == b"true",
            "不認得的字型檔標頭：{magic:?}"
        );
        // 預設的等寬字型當然要通過等寬檢查
        assert!(is_monospace(&font.bytes, font.index));
    }

    #[cfg(windows)]
    #[test]
    fn monospace_check_accepts_mono_and_rejects_proportional() {
        let read = |file: &str| std::fs::read(format!(r"C:\Windows\Fonts\{file}")).ok();
        for (file, expect_mono) in [
            ("consola.ttf", true), // Consolas
            ("cour.ttf", true),    // Courier New
            ("arial.ttf", false),
            ("times.ttf", false),
            ("segoeui.ttf", false),
            ("calibri.ttf", false),
        ] {
            if let Some(bytes) = read(file) {
                assert_eq!(is_monospace(&bytes, 0), expect_mono, "{file}");
            }
        }
        // 垃圾資料不能讓檢查 panic
        assert!(!is_monospace(&[], 0));
        assert!(!is_monospace(b"not a font at all", 0));
    }

    /// 字型清單只能出現等寬字型：已知的比例字型一個都不能在裡面，已知的等寬字型要在裡面，
    /// 而且清單裡的每一個都要能重新載入並通過等寬檢查。
    #[cfg(windows)]
    #[test]
    fn family_list_contains_only_monospace_fonts() {
        let start = std::time::Instant::now();
        let list = list_monospace_families();
        eprintln!(
            "等寬字型 {} 個，耗時 {:?}：{list:?}",
            list.len(),
            start.elapsed()
        );

        assert!(!list.is_empty());
        assert!(contains(&list, "Consolas"));
        for proportional in [
            "Arial",
            "Times New Roman",
            "Segoe UI",
            "Calibri",
            "Microsoft JhengHei",
            "Verdana",
        ] {
            assert!(
                !contains(&list, proportional),
                "{proportional} 不是等寬字型"
            );
        }
        // 排序、去重、沒有直書變體
        let mut sorted = list.clone();
        sorted.sort_by_key(|n| n.to_lowercase());
        assert_eq!(list, sorted);
        assert!(list.iter().all(|n| !n.is_empty() && !n.starts_with('@')));
        let unique: std::collections::BTreeSet<_> = list.iter().collect();
        assert_eq!(unique.len(), list.len());

        // 清單裡的每一個都要真的是等寬
        for name in &list {
            let font = load_family(Some(name)).unwrap_or_else(|| panic!("{name} 載不進來"));
            assert!(is_monospace(&font.bytes, font.index), "{name} 不是等寬字型");
        }
    }

    /// 能畫出拉丁字母的字型要通過；細明體這類內嵌單色點陣的老字型也算。
    #[cfg(windows)]
    #[test]
    fn renders_latin_accepts_outline_and_monochrome_bitmap_fonts() {
        // 沒安裝就略過
        for name in ["Consolas", "MingLiU", "MS Gothic"] {
            if let Some(font) = load_family(Some(name)) {
                assert!(renders_latin(font.bytes, font.index), "{name} 應該可用");
            }
        }
    }

    /// 端到端：清單裡的每一個字型，用真正的 `build_fonts`（含後備字型）排出來，
    /// 拉丁字母都要是看得見的一般文字。這才是使用者實際會遇到的情況。
    #[cfg(windows)]
    #[test]
    fn every_listed_family_draws_visible_text() {
        let list = list_monospace_families();
        for name in &list {
            let ctx = egui::Context::default();
            ctx.set_fonts(build_fonts(Some(name)));
            run_headless_pass(&ctx, |_| {});
            let mut visible = false;
            run_headless_pass(&ctx, |ui| {
                let galley = ui.painter().layout_no_wrap(
                    "Fox".to_owned(),
                    egui::FontId::monospace(20.0),
                    egui::Color32::WHITE,
                );
                visible = galley
                    .rows
                    .first()
                    .is_some_and(|row| is_visible_text(&row.row.glyphs, 3));
            });
            assert!(visible, "{name} 的拉丁字母畫不出來");
        }
        eprintln!("清單共 {} 個字型，拉丁字母都看得見", list.len());
    }

    #[test]
    fn loading_an_unknown_family_gives_none() {
        assert!(load_family(Some("這個字型不存在 NoSuchFont 12345")).is_none());
    }

    /// 指定的家族要真的被用在編輯區：換了家族，字型資料就跟著換。
    #[cfg(windows)]
    #[test]
    fn chosen_family_is_used_and_unknown_one_falls_back_to_default() {
        let size_of = |fonts: &egui::FontDefinitions| {
            fonts.font_data.get("system-mono").map(|d| d.bytes().len())
        };
        let default = build_fonts(None);
        let consolas = load_family(Some("Consolas")).map(|f| f.bytes.len());
        let courier = load_family(Some("Courier New")).map(|f| f.bytes.len());
        if let (Some(c), Some(k)) = (consolas, courier) {
            assert_eq!(size_of(&build_fonts(Some("Consolas"))), Some(c));
            assert_eq!(size_of(&build_fonts(Some("Courier New"))), Some(k));
            assert_ne!(c, k, "兩個字型的檔案不該一樣大，否則測不出有沒有換");
        }
        // 找不到的家族退回系統預設，不能讓編輯區沒有字型
        assert_eq!(
            size_of(&build_fonts(Some("NoSuchFont 12345"))),
            size_of(&default)
        );
        assert!(size_of(&default).is_some());
    }

    /// 排一行「F第」，回傳拉丁字母與中文字的基準線高度差（點）。
    #[cfg(windows)]
    fn baseline_gap(fonts: egui::FontDefinitions, font: egui::FontId) -> f32 {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        run_headless_pass(&ctx, |_| {}); // 字型下一個 pass 才生效
        let mut gap = f32::NAN;
        run_headless_pass(&ctx, |ui| {
            let galley = ui.painter().layout_no_wrap(
                "F第".to_owned(),
                font.clone(),
                egui::Color32::WHITE,
            );
            let glyphs = &galley.rows[0].row.glyphs;
            gap = glyphs[1].pos.y - glyphs[0].pos.y;
        });
        gap
    }

    /// 拉丁字母與中文字排在同一行時，基準線必須對齊：介面字型與每一個可選的等寬字型都要。
    /// 對齊是 egui 做的（後備字型跟著主字型的基準線），這裡確認升級 egui 之後仍然成立。
    #[cfg(windows)]
    #[test]
    fn latin_and_cjk_share_a_baseline() {
        if !std::path::Path::new(r"C:\Windows\Fonts\msjh.ttc").exists() {
            return; // 沒有微軟正黑體的機器沒有這個問題可測
        }
        let list = list_monospace_families();
        for name in std::iter::once(None).chain(list.iter().map(|n| Some(n.as_str()))) {
            for size in [12.0_f32, 14.0, 20.0] {
                for font in [
                    egui::FontId::monospace(size),
                    egui::FontId::proportional(size),
                ] {
                    let gap = baseline_gap(build_fonts(name), font.clone());
                    assert!(
                        gap.abs() <= 1.0,
                        "{}：{font:?} 的基準線差了 {gap} 點",
                        name.unwrap_or("系統預設")
                    );
                }
            }
        }
    }
}
