//! 語法上色。斷詞與語言定義在共用的 `egui-kit-syntax`；這裡只放和 FEditor 的
//! 設定資料夾、文件緩衝區有關的部分。

use feditor_core::Buffer;
use std::path::Path;

pub use egui_kit_syntax::*;

/// 自訂語言檔的資料夾：設定資料夾下的 `syntax`。
pub fn syntax_dir() -> Option<std::path::PathBuf> {
    crate::settings::Settings::default_path().and_then(|p| p.parent().map(|d| d.join("syntax")))
}

/// 讀取資料夾裡的自訂語言（`None` 表示只用內建的）。回傳要顯示給使用者的錯誤訊息。
pub fn load_user_languages(dir: Option<&Path>) -> Vec<String> {
    let dirs: Vec<std::path::PathBuf> = dir.map(Path::to_path_buf).into_iter().collect();
    egui_kit_syntax::load_user_languages(&dirs)
}
/// 這份文件實際使用的語言：使用者的選擇優先；自動時，有檔名就看副檔名，沒有檔名就看內容。
pub fn resolve(choice: LangChoice, path: Option<&Path>, buf: &Buffer) -> Option<&'static Language> {
    match choice {
        LangChoice::Plain => None,
        LangChoice::Named(name) => language_named(name),
        LangChoice::Auto if path.is_some() => language_for(path),
        LangChoice::Auto => {
            let n = buf.len_chars().min(400);
            if n == 0 {
                None
            } else {
                detect(&buf.slice(0..n))
            }
        }
    }
}

/// 文件超過這個行數就不累積整份文件的跨行狀態，改用「往回看」估計。
pub const MAX_FULL_LINES: usize = 20_000;
/// 估計時往回看幾行。
pub const LOOKBACK: usize = 1000;

/// 每一行開頭的跨行狀態，逐行累積。
#[derive(Debug, Default)]
pub struct StateCache {
    rev: u64,
    chars: usize,
    lang: Option<&'static str>,
    /// `starts[i]` 是第 `i` 行開頭的狀態。
    starts: Vec<State>,
}

impl StateCache {
    /// 第 `line` 行開頭的狀態。
    pub fn state_at(&mut self, lang: &'static Language, buf: &Buffer, line: usize) -> State {
        if buf.line_count() > MAX_FULL_LINES {
            let from = line.saturating_sub(LOOKBACK);
            let mut state = State::Normal;
            for l in from..line {
                state = highlight_line(lang, &buf.line_text(l), state).1;
            }
            return state;
        }
        if self.rev != buf.revision()
            || self.chars != buf.len_chars()
            || self.lang != Some(lang.name)
            || self.starts.is_empty()
        {
            self.rev = buf.revision();
            self.chars = buf.len_chars();
            self.lang = Some(lang.name);
            self.starts.clear();
            self.starts.push(State::Normal);
        }
        while self.starts.len() <= line {
            let l = self.starts.len() - 1;
            let next = highlight_line(lang, &buf.line_text(l), self.starts[l]).1;
            self.starts.push(next);
        }
        self.starts[line]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_choice_overrides_path_and_content() {
        let rust = Buffer::from_text("fn main() {}");
        let json = Buffer::from_text("{\"a\": 1}");
        let rs = Some(Path::new("a.rs"));
        let name = |c, p, b: &Buffer| resolve(c, p, b).map(|l| l.name);
        // 自動：有檔名看副檔名（不看內容），沒檔名看內容
        assert_eq!(name(LangChoice::Auto, rs, &json), Some("Rust"));
        assert_eq!(name(LangChoice::Auto, None, &json), Some("JSON"));
        assert_eq!(name(LangChoice::Auto, None, &rust), None);
        // 手動指定：任何情況都以它為準；純文字不上色
        assert_eq!(name(LangChoice::Named("Python"), rs, &rust), Some("Python"));
        assert_eq!(
            name(LangChoice::Named("Python"), None, &rust),
            Some("Python")
        );
        assert_eq!(name(LangChoice::Plain, rs, &rust), None);
        assert_eq!(name(LangChoice::Named("不存在"), rs, &rust), None);
    }

    #[test]
    fn interpolation_keeps_cache_and_full_scan_in_agreement() {
        let text = "const a = `x ${\n  f(1)\n} y\nz`;\nlet b = 2;\n";
        let buf = Buffer::from_text(text);
        let mut cache = StateCache::default();
        let lang = language_named("JavaScript/TypeScript").unwrap();
        let mut state = State::Normal;
        for l in 0..buf.line_count() {
            assert_eq!(cache.state_at(lang, &buf, l), state, "第 {l} 行");
            state = highlight_line(lang, &buf.line_text(l), state).1;
        }
    }

    #[test]
    fn state_cache_follows_edits_and_matches_a_full_scan() {
        let text = "a\n/* c\nb\n*/\nlet x = 1;\n";
        let mut buf = Buffer::from_text(text);
        let mut cache = StateCache::default();
        let lang: &'static Language = language_named("Rust").unwrap();
        assert_eq!(cache.state_at(lang, &buf, 0), State::Normal);
        assert_eq!(cache.state_at(lang, &buf, 2), State::Block);
        assert_eq!(cache.state_at(lang, &buf, 4), State::Normal);
        // 刪掉註解開頭：後面的行不再在區塊註解裡
        buf.remove(2..4);
        assert_eq!(cache.state_at(lang, &buf, 2), State::Normal);
    }

    #[test]
    fn huge_documents_use_the_lookback_estimate() {
        let mut text = String::new();
        for _ in 0..(MAX_FULL_LINES + 10) {
            text.push_str("x\n");
        }
        let mut buf = Buffer::from_text(&text);
        buf.insert(0, "/*\n");
        let mut cache = StateCache::default();
        // 離開頭很遠的行，往回看不到註解開頭：估計成 Normal（這是設計上的取捨）
        assert_eq!(cache.state_at(language_named("Rust").unwrap(), &buf, 15_000), State::Normal);
        // 開頭附近仍然正確
        assert_eq!(cache.state_at(language_named("Rust").unwrap(), &buf, 5), State::Block);
    }
}
