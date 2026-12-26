//! 程式內的確認對話框：扁平、跟整體配色一致，取代系統的 MessageBox。
//!
//! 對話框只是資料（[`Spec`]，有需要時再加一個 [`Input`] 文字框）：每個影格由 [`show`] 畫出來，
//! 使用者按了按鈕就回傳 [`Answer`]。呼叫端把「按下之後要做什麼」自己記著，不會卡住整個程式。

use eframe::egui;
use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::text_selection::CCursorRange;
use std::ops::Range;

use crate::syntax::{Kind, Language, State, highlight_line};
use crate::window_chrome;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    Yes,
    No,
    /// 「全部都否」：關閉視窗時有好幾份未儲存的文件，一次都不儲存。
    NoToAll,
    /// 「一律這樣做，不再詢問」。
    Always,
    Cancel,
}

/// 對話框裡可以捲動的一塊文字。
#[derive(Clone, Debug)]
pub struct Block {
    title: Option<String>,
    text: String,
    /// 語法上色：`text` 的位元組範圍與種類，依序、不重疊；沒列到的是一般文字。
    /// 建立時就算好，不用每個影格重新分詞。
    colors: Vec<(Range<usize>, Kind)>,
}

impl Block {
    /// `lang` 是 `None` 時不上色。
    fn new(title: Option<String>, text: &str, lang: Option<&Language>) -> Self {
        let text = text.replace("\r\n", "\n");
        let mut colors = Vec::new();
        if let Some(lang) = lang {
            let mut state = State::Normal;
            let mut start = 0;
            for line in text.split_inclusive('\n') {
                let body = line.trim_end_matches('\n');
                let (spans, end) = highlight_line(lang, body, state);
                state = end;
                // 分詞給的是字元位置，換成整份文字裡的位元組位置
                let mut bytes: Vec<usize> = body.char_indices().map(|(i, _)| start + i).collect();
                bytes.push(start + body.len());
                for (chars, kind) in spans {
                    colors.push((bytes[chars.start]..bytes[chars.end], kind));
                }
                start += line.len();
            }
        }
        Block {
            title,
            text,
            colors,
        }
    }

    /// 排版用的內容，顏色和編輯區用同一套配色。
    fn job(&self, ui: &egui::Ui) -> LayoutJob {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let palette = crate::theme::syntax_colors(ui.ctx(), ui.visuals().dark_mode);
        let format = |color| TextFormat::simple(font.clone(), color);
        let plain = if self.colors.is_empty() {
            ui.visuals().text_color()
        } else {
            palette[Kind::Plain as usize]
        };
        let mut job = LayoutJob::default();
        let mut at = 0;
        for (range, kind) in &self.colors {
            job.append(&self.text[at..range.start], 0.0, format(plain));
            job.append(&self.text[range.clone()], 0.0, format(palette[*kind as usize]));
            at = range.end;
        }
        job.append(&self.text[at..], 0.0, format(plain));
        job
    }
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub title: String,
    pub message: String,
    /// 訊息下面可以捲動的文字區，內容再長也完整顯示。
    pub blocks: Vec<Block>,
    /// 文字區下面、按鈕上面的一段話。
    pub note: Option<String>,
    /// 由左到右的按鈕。第一個是預設按鈕（按 Enter 就是它）。
    pub buttons: Vec<(String, Answer)>,
    /// 輸入有誤時顯示在文字框下面的紅字。
    pub error: Option<String>,
    /// 按 Esc 或點到對話框外面時的答案；`None` 表示這些動作不關閉對話框（避免誤丟資料）。
    pub dismiss: Option<Answer>,
}

impl Spec {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Spec {
            title: title.into(),
            message: message.into(),
            blocks: Vec::new(),
            note: None,
            buttons: Vec::new(),
            error: None,
            dismiss: None,
        }
    }

    /// 加一個按鈕。沒有明確指定 [`Spec::no_dismiss`] 時，按 Esc 的答案是「取消」（有的話）或「否」。
    pub fn button(mut self, label: &str, answer: Answer) -> Self {
        self.buttons.push((label.to_owned(), answer));
        self.dismiss = Some(self.default_dismiss());
        self
    }

    /// 加一塊可以捲動的文字區。最後加的那一塊是主要的，用掉視窗剩下的高度；前面的只有幾行高。
    /// `lang` 是語法上色用的語言，`None` 不上色。
    pub fn block(mut self, title: Option<String>, text: &str, lang: Option<&Language>) -> Self {
        self.blocks.push(Block::new(title, text, lang));
        self
    }

    pub fn note(mut self, text: impl Into<String>) -> Self {
        self.note = Some(text.into());
        self
    }

    fn default_dismiss(&self) -> Answer {
        if self.buttons.iter().any(|(_, a)| *a == Answer::Cancel) {
            Answer::Cancel
        } else {
            Answer::No
        }
    }

    /// 按 Esc 或點到外面都不關閉：只能按按鈕。
    pub fn no_dismiss(mut self) -> Self {
        self.dismiss = None;
        self
    }
}

/// 解析按鈕標籤裡的助憶鍵標記：`&` 後面那個字元是助憶鍵（`&&` 是字面的 `&`），標記本身不顯示。
/// 回傳要顯示的文字，以及助憶鍵在顯示文字裡的字元位置與字元；沒有標記就是 `None`。
/// 中文標籤照一般的寫法放在字尾，例如「儲存(&S)」顯示成「儲存(S)」、S 加底線；英文是「&Save」。
pub fn parse_mnemonic(label: &str) -> (String, Option<(usize, char)>) {
    let mut text = String::new();
    let mut mark = None;
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            match chars.peek().copied() {
                Some('&') => {
                    chars.next();
                    text.push('&');
                }
                Some(next) if mark.is_none() => {
                    chars.next();
                    mark = Some((text.chars().count(), next));
                    text.push(next);
                }
                _ => {}
            }
        } else {
            text.push(c);
        }
    }
    (text, mark)
}

/// 按鈕上顯示的文字：助憶鍵那個字加底線，其餘照一般按鈕文字（顏色交給按鈕決定，hover 時才會跟著變）。
fn button_text(ui: &egui::Ui, text: &str, mark: Option<usize>) -> egui::text::LayoutJob {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let plain = TextFormat {
        font_id: font_id.clone(),
        color: egui::Color32::PLACEHOLDER,
        ..Default::default()
    };
    let marked = TextFormat {
        underline: egui::Stroke::new(1.0, egui::Color32::PLACEHOLDER),
        ..plain.clone()
    };
    let mut job = LayoutJob::default();
    for (i, c) in text.chars().enumerate() {
        let format = if Some(i) == mark { &marked } else { &plain };
        job.append(&c.to_string(), 0.0, format.clone());
    }
    job
}

/// 對話框裡的單行文字輸入。
#[derive(Clone, Debug)]
pub struct Input {
    pub text: String,
    /// 一開始要選取的字元範圍（例如檔名的主檔名，不含副檔名）；`None` 表示全選。
    select: Option<Range<usize>>,
    focused: bool,
    /// 文字框下面的單選項目（沒有就不畫）；`choice` 是選到的那一個。
    pub choices: Vec<String>,
    pub choice: usize,
}

impl Input {
    pub fn new(text: impl Into<String>) -> Self {
        Input {
            text: text.into(),
            select: None,
            focused: false,
            choices: Vec::new(),
            choice: 0,
        }
    }

    /// 文字框下面加一排單選項目，一開始選 `selected`。
    pub fn with_choices(mut self, labels: Vec<String>, selected: usize) -> Self {
        self.choice = selected.min(labels.len().saturating_sub(1));
        self.choices = labels;
        self
    }

    pub fn select(mut self, range: Range<usize>) -> Self {
        self.select = Some(range);
        self
    }
}

/// 前面的（不是最後一塊的）文字區最多多高。
const SIDE_BLOCK_HEIGHT: f32 = 110.0;
/// 標題、訊息、按鈕與前面的文字區大約要留多高，剩下的才給最後一塊文字區。
const BLOCK_RESERVED_HEIGHT: f32 = 370.0;

/// 可以捲動的文字區：完整的內容，太長的行折行，捲軸一直看得到，才知道後面還有。
fn show_blocks(ui: &mut egui::Ui, blocks: &[Block]) {
    let room = ui.ctx().content_rect().height() - BLOCK_RESERVED_HEIGHT;
    for (i, block) in blocks.iter().enumerate() {
        let last = i + 1 == blocks.len();
        ui.add_space(10.0);
        if let Some(title) = &block.title {
            ui.label(egui::RichText::new(title).color(ui.visuals().weak_text_color()));
            ui.add_space(2.0);
        }
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .corner_radius(4.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical()
                    .id_salt(("modal_block", i))
                    .max_height(if last { room.clamp(80.0, 480.0) } else { SIDE_BLOCK_HEIGHT })
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        // 主要的那一塊也能用 PageUp／PageDown 捲
                        if last {
                            let page = ui.clip_rect().height() * 0.9;
                            let delta = ui.input(|i| {
                                f32::from(i.key_pressed(egui::Key::PageUp))
                                    - f32::from(i.key_pressed(egui::Key::PageDown))
                            });
                            if delta != 0.0 {
                                ui.scroll_with_delta(egui::vec2(0.0, delta * page));
                            }
                        }
                        ui.add(egui::Label::new(block.job(ui)).wrap());
                    });
            });
    }
}

/// 畫出對話框。使用者做出選擇時回傳答案；有 `input` 時，按 Enter 等於按第一個按鈕。
pub fn show(ctx: &egui::Context, spec: &Spec, mut input: Option<&mut Input>) -> Option<Answer> {
    let mut answer = None;
    let has_input = input.is_some();
    let input_id = egui::Id::unique("modal_input");
    let mut keys: Vec<(egui::Key, Answer)> = Vec::new();
    let mut modal = egui::Modal::new(egui::Id::unique("app_modal"));
    if window_chrome::ROUNDED {
        // egui 的遮罩是方的，會露出視窗的圓角，改由自己畫
        let below = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("modal_backdrop"));
        ctx.layer_painter(below).rect_filled(
            ctx.content_rect(),
            window_chrome::window_corners(ctx),
            egui::Color32::from_black_alpha(100),
        );
        modal = modal.backdrop_color(egui::Color32::TRANSPARENT);
    }
    let response = modal.show(ctx, |ui| {
        ui.set_width(if spec.blocks.is_empty() {
            360.0
        } else {
            // 有檔案內容要看：寬一點，但不超出視窗
            (ctx.content_rect().width() - 60.0).clamp(300.0, 620.0)
        });
        {
            // 按鈕 hover 時不畫外框，只留底色（與其他地方一致）
            let w = &mut ui.visuals_mut().widgets;
            for s in [&mut w.hovered, &mut w.active, &mut w.open] {
                s.bg_stroke = egui::Stroke::NONE;
            }
        }
        ui.label(egui::RichText::new(&spec.title).strong().size(15.0));
        ui.add_space(8.0);
        if spec.blocks.is_empty() {
            // 訊息太長時可以捲動，按鈕才不會被擠到視窗外面
            ui.scope(|ui| {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical()
                    .id_salt("modal_message")
                    .max_height((ctx.content_rect().height() - 220.0).max(60.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| ui.label(&spec.message));
            });
        } else {
            ui.label(&spec.message);
        }
        show_blocks(ui, &spec.blocks);
        if let Some(note) = &spec.note {
            ui.add_space(10.0);
            ui.label(note);
        }
        if let Some(input) = input.as_deref_mut() {
            ui.add_space(8.0);
            let out = egui::TextEdit::singleline(&mut input.text)
                .id(input_id)
                .desired_width(f32::INFINITY)
                .show(ui);
            if !input.focused {
                input.focused = true;
                out.response.request_focus();
                let len = input.text.chars().count();
                let range = input.select.clone().unwrap_or(0..len);
                let (a, b) = (range.start.min(len), range.end.min(len));
                let mut state = out.state;
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
                state.store(ui.ctx(), input_id);
                ui.ctx().request_repaint();
            } else if out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                answer = spec.buttons.first().map(|(_, a)| *a);
            }
            if !input.choices.is_empty() {
                ui.add_space(6.0);
                let choices = input.choices.clone();
                for (i, label) in choices.iter().enumerate() {
                    ui.radio_value(&mut input.choice, i, label.as_str());
                }
            }
        }
        if let Some(err) = &spec.error {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(err).color(ui.visuals().error_fg_color));
        }
        ui.add_space(16.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().button_padding = egui::vec2(14.0, 5.0);
            // 右到左排列：先放最後一個，第一個按鈕最後放、落在最左邊
            for (i, (label, a)) in spec.buttons.iter().enumerate().rev() {
                let primary = i == 0;
                let (text, mark) = parse_mnemonic(label);
                if let Some(key) = mark.and_then(|(_, c)| egui::Key::from_name(&c.to_string().to_uppercase())) {
                    keys.push((key, *a));
                }
                let mut button = egui::Button::new(button_text(ui, &text, mark.map(|(i, _)| i)));
                if primary {
                    button = button.fill(ui.visuals().selection.bg_fill);
                }
                let r = ui.add(button);
                // 沒有文字框時，預設按鈕取得焦點（按 Enter 就是它）
                if primary && !has_input && ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                if r.clicked() {
                    answer = Some(*a);
                }
            }
        });
        // 助憶鍵：Alt+字母永遠有效；沒有文字框時直接按字母也行（有文字框時字母要打進框裡）
        if answer.is_none() {
            ui.input_mut(|i| {
                for (key, a) in &keys {
                    if i.consume_key(egui::Modifiers::ALT, *key)
                        || (!has_input && i.consume_key(egui::Modifiers::NONE, *key))
                    {
                        answer = Some(*a);
                        break;
                    }
                }
            });
        }
    });
    if answer.is_none() && response.should_close() {
        answer = spec.dismiss;
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismiss_prefers_cancel_over_no_and_can_be_disabled() {
        let three = Spec::new("t", "m")
            .button("是", Answer::Yes)
            .button("否", Answer::No)
            .button("取消", Answer::Cancel);
        assert_eq!(three.dismiss, Some(Answer::Cancel));
        let two = Spec::new("t", "m")
            .button("是", Answer::Yes)
            .button("否", Answer::No);
        assert_eq!(two.dismiss, Some(Answer::No));
        assert_eq!(two.no_dismiss().dismiss, None);
    }

    fn run(spec: &Spec, input: Option<&mut Input>) -> Option<Answer> {
        let ctx = egui::Context::default();
        let mut out = None;
        let mut input = input;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            out = show(ui.ctx(), spec, input.as_deref_mut());
        });
        output.textures_delta.clear();
        out
    }

    #[test]
    fn shows_buttons_and_returns_no_answer_until_something_is_clicked() {
        let spec = Spec::new("標題", "訊息").button("確定", Answer::Yes);
        assert_eq!(run(&spec, None), None, "沒人按就不會有答案");
    }

    #[test]
    fn input_dialog_draws_error_and_selects_the_requested_range_on_first_frame() {
        let mut spec = Spec::new("改名", "新名稱").button("好", Answer::Yes);
        spec.error = Some("名稱不能是空的".to_owned());
        let mut input = Input::new("report.txt").select(0..6);
        assert_eq!(run(&spec, Some(&mut input)), None);
        assert!(input.focused, "第一個影格就取得焦點");
        assert_eq!(input.text, "report.txt");
    }

    #[test]
    fn the_character_after_an_ampersand_is_the_mnemonic_and_double_ampersand_is_literal() {
        assert_eq!(parse_mnemonic("&Save"), ("Save".to_owned(), Some((0, 'S'))));
        assert_eq!(parse_mnemonic("Do&n't save"), ("Don't save".to_owned(), Some((2, 'n'))));
        assert_eq!(parse_mnemonic("儲存(&S)"), ("儲存(S)".to_owned(), Some((3, 'S'))), "中文標籤：字母在括號裡");
        assert_eq!(parse_mnemonic("Q&&A"), ("Q&A".to_owned(), None), "&& 是字面的 &，不是助憶鍵");
        assert_eq!(parse_mnemonic("A&B&C"), ("ABC".to_owned(), Some((1, 'B'))), "只認第一個");
        assert_eq!(parse_mnemonic("沒有"), ("沒有".to_owned(), None));
        assert_eq!(parse_mnemonic("結尾&"), ("結尾".to_owned(), None), "結尾的 & 不算");
    }

    /// 在第一個影格按下 `key`（帶 `modifiers`），回傳對話框的答案。
    fn press(spec: &Spec, input: Option<&mut Input>, key: egui::Key, modifiers: egui::Modifiers) -> Option<Answer> {
        let ctx = egui::Context::default();
        let mut out = None;
        let mut input = input;
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            out = show(ui.ctx(), spec, input.as_deref_mut());
        });
        output.textures_delta.clear();
        out
    }

    #[test]
    fn long_text_blocks_stay_inside_the_window_and_keep_the_buttons_visible() {
        let long: String = (1..=5000).map(|n| format!("第 {n} 行 {}\n", "x".repeat(200))).collect();
        let spec = Spec::new("安裝", "會新增這個檔案：\n/a/very/long/path/go.toml")
            .block(None, &long, None)
            .block(Some("檔案內容".to_owned()), &long, crate::syntax::language_for_name("a.js"))
            .note("請看過內容再按「安裝」。")
            .button("取消(&C)", Answer::Cancel)
            .button("安裝(&I)", Answer::Yes);
        // 沒有文字區、訊息本身很長的（例如全部取代時很長的搜尋字串）也一樣
        let wordy = Spec::new("全部取代", "很長的訊息\n".repeat(500)).button("知道了", Answer::Yes);
        for (spec, size) in [
            (&spec, egui::vec2(800.0, 600.0)),
            (&spec, egui::vec2(1600.0, 1000.0)),
            (&wordy, egui::vec2(800.0, 600.0)),
        ] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for _ in 0..3 {
                let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut output = ctx.run_ui(raw, |ui| {
                    show(ui.ctx(), spec, None);
                });
                output.textures_delta.clear();
            }
            let rect = ctx.memory(|m| m.area_rect(egui::Id::unique("app_modal"))).unwrap();
            assert!(screen.contains_rect(rect), "{size:?}：{rect:?}");
        }
    }

    #[test]
    fn blocks_are_colored_like_the_editor_and_keep_every_character() {
        let colored = |file: &str, text: &str| {
            let lang = crate::syntax::language_for_name(file);
            assert!(lang.is_some(), "{file}");
            let block = Block::new(None, text, lang);
            // 拼回來要和原文一樣（換行統一成 LF），範圍依序不重疊
            let ctx = egui::Context::default();
            let mut shown = String::new();
            let mut output = ctx.run_ui(Default::default(), |ui| shown = block.job(ui).text);
            output.textures_delta.clear();
            assert_eq!(shown, text.replace("\r\n", "\n"), "{file}");
            block
                .colors
                .iter()
                .map(|(r, k)| (block.text[r.clone()].to_owned(), *k))
                .collect::<Vec<_>>()
        };
        // 中文與 CRLF、跨行註解都要對得上位置
        let js = colored("m.js", "// 註解\r\nconst 名 = \"字串\"; /* 一\r\n二 */ 12\r\n");
        for want in [
            ("// 註解", Kind::Comment),
            ("const", Kind::Keyword),
            ("\"字串\"", Kind::String),
            ("二 */", Kind::Comment),
            ("12", Kind::Number),
        ] {
            assert!(js.contains(&(want.0.to_owned(), want.1)), "{want:?}：{js:?}");
        }
        // 五種可以安裝的檔案用到的格式都有顏色
        assert!(!colored("go.toml", "# 註解\ntool = \"go\"\n").is_empty());
        assert!(!colored("php.conf", "# 註解\nname = PHP\n").is_empty());
        assert!(Block::new(None, "// a", None).colors.is_empty(), "沒有語言就不上色");
    }

    fn save_dialog() -> Spec {
        Spec::new("尚未儲存", "要儲存嗎？")
            .button("儲存(&S)", Answer::Yes)
            .button("不儲存(&N)", Answer::No)
            .button("取消(&C)", Answer::Cancel)
    }

    #[test]
    fn a_mnemonic_letter_answers_a_dialog_without_a_text_box() {
        use egui::{Key, Modifiers};
        assert_eq!(press(&save_dialog(), None, Key::N, Modifiers::NONE), Some(Answer::No));
        assert_eq!(press(&save_dialog(), None, Key::C, Modifiers::NONE), Some(Answer::Cancel));
        assert_eq!(press(&save_dialog(), None, Key::S, Modifiers::ALT), Some(Answer::Yes), "Alt+字母也行");
        assert_eq!(press(&save_dialog(), None, Key::X, Modifiers::NONE), None, "沒有這個助憶鍵");
        assert_eq!(press(&save_dialog(), None, Key::S, Modifiers::CTRL), None, "Ctrl+字母不是助憶鍵");
    }

    #[test]
    fn with_a_text_box_only_alt_plus_the_letter_answers() {
        use egui::{Key, Modifiers};
        let spec = Spec::new("改名", "新名稱")
            .button("重新命名(&R)", Answer::Yes)
            .button("取消(&C)", Answer::Cancel);
        let mut input = Input::new("a.txt");
        assert_eq!(press(&spec, Some(&mut input), Key::C, Modifiers::NONE), None, "字母要打進文字框");
        let mut input = Input::new("a.txt");
        assert_eq!(press(&spec, Some(&mut input), Key::C, Modifiers::ALT), Some(Answer::Cancel));
        let mut input = Input::new("a.txt");
        assert_eq!(press(&spec, Some(&mut input), Key::R, Modifiers::ALT), Some(Answer::Yes));
    }
}
