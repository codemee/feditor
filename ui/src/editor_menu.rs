//! 編輯區的右鍵功能表：剪貼簿、包覆、搜尋、轉換、行與程式碼、巨集、開啟連結。
//!
//! 每個項目都對應已有的快捷鍵或工具列功能，這裡只是另一個入口：項目右邊標出快捷鍵，
//! 選了之後回傳 [`Action`]，和工具列按鈕一樣交給 `App::handle` 處理。

use crate::editor::model::EditorState;
use crate::editor::transform::CaseKind;
use crate::macro_lib::MacroEntry;
use crate::{Action, wrap_presets};
use eframe::egui::{self, Key, Modifiers};
use feditor_core::Buffer;
use feditor_core::i18n::t;
use feditor_core::motion;
use std::path::{Path, PathBuf};

/// 「轉換」裡的項目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    Case(CaseKind),
    SortLines { descending: bool },
    DedupeLines,
    ReverseLines,
    /// 去掉外層的一對引號、括號等。
    Unwrap,
}

/// 開功能表當下的編輯區狀態。
pub struct MenuInfo<'a> {
    pub buffer: &'a Buffer,
    pub state: &'a EditorState,
    pub macros: &'a [MacroEntry],
    /// 這份文件的語言名稱，用來挑出適用的巨集。
    pub lang: Option<&'a str>,
    /// 「只在選取範圍內搜尋」目前是不是開著。
    pub scope_on: bool,
    /// 這份文件所在的資料夾，用來找游標下的相對路徑。
    pub base_dir: Option<&'a Path>,
    /// 使用者加進「用文字包住」選單的自訂項目（前, 後）。
    pub custom_wraps: &'a [(String, String)],
}

/// 搜尋與單行文字的上限：和快捷鍵把選取帶進搜尋框的規則一樣。
const MAX_QUERY_CHARS: usize = 200;

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::COMMAND
};
const ALT: Modifiers = Modifiers::ALT;
const ALT_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::ALT
};

/// 使用者在功能表裡自己輸入的前後文字（跨次開啟保留，下次還在）。
#[derive(Default)]
pub struct CustomText {
    pub wrap_prefix: String,
    pub wrap_suffix: String,
    /// 正在修改選單裡第幾個自訂項目（內容已經放進上面兩個輸入欄）。
    pub wrap_editing: Option<usize>,
    /// 還要再要求幾個畫面把游標放進「前面」輸入欄（按 ✎ 之後；多試幾個畫面是因為點擊那一幀的焦點可能被別的元件搶走）。
    pub focus_prefix: u8,
    /// 最近一次畫出自訂項目清單（功能表開著）的畫面編號，用來知道功能表有沒有關掉。
    pub seen_pass: u64,
    pub unwrap_prefix: String,
    pub unwrap_suffix: String,
}

impl CustomText {
    /// 每個畫面開頭呼叫：自訂項目清單上一個畫面沒有畫出來，就表示功能表關了，
    /// 修改中的狀態（和為了修改而放進輸入欄的文字）要清掉，下次開功能表不能還停在修改中。
    pub fn expire(&mut self, pass: u64) {
        if self.wrap_editing.is_some() && pass > self.seen_pass + 1 {
            self.wrap_editing = None;
            self.focus_prefix = 0;
            self.wrap_prefix.clear();
            self.wrap_suffix.clear();
        }
    }
}

/// 有輸入欄的子選單：點輸入欄不能把功能表關掉，所以改成「只有點到選單外面才關」，
/// 項目被點了由項目自己（`ui.close()`）關。
fn custom_submenu(ui: &mut egui::Ui, label: &str, enabled: bool, content: impl FnOnce(&mut egui::Ui)) {
    ui.add_enabled_ui(enabled, |ui| {
        let config = egui::containers::menu::MenuConfig::default()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::SubMenuButton::new(label)
            .config(config)
            .ui(ui, content);
    });
}

/// 功能表裡的一個單行輸入欄。
/// 「前面」輸入欄的 id：在同一個子選單裡，修改項目的 ✎ 要靠它把游標直接放進去。
fn prefix_field_id(ui: &egui::Ui) -> egui::Id {
    ui.scope_id().with("custom_prefix_field")
}

fn field(text: &mut String, background: egui::Color32) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .desired_width(70.0)
        .background_color(background)
        .align(egui::Align2::LEFT_CENTER)
}

/// 前後文字輸入欄上按的按鈕（`\n`、`\t` 已換成真的字元）。
pub enum PairClick {
    /// 套用（或移除）這一對。
    Apply(String, String),
    /// 把這一對加進「用文字包住」選單。
    Add(String, String),
    /// 把這一對存回選單裡第幾個自訂項目。
    Update(usize, String, String),
}

/// 輸入欄用的文字：[`crate::unescape_wrap_text`] 的反向（換行、Tab、反斜線換成跳脫寫法）。
fn escape_for_field(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

/// 前後文字兩個輸入欄加按鈕。兩欄都空的時候按鈕不能按；`add` 有值（已存的自訂項目、正在修改第幾個）時
/// 多一個「加入選單」（這一對已經在選單裡也不能按），正在修改某一項時再多一個「儲存修改」。
pub fn pair_fields(
    ui: &mut egui::Ui,
    prefix: &mut String,
    suffix: &mut String,
    apply_label: &str,
    add: Option<(&[(String, String)], Option<usize>)>,
    focus_prefix: &mut u8,
) -> Option<PairClick> {
    ui.separator();
    ui.label(t("自訂（\\n 代表換行，\\t 代表 Tab）"));
    let prefix_id = prefix_field_id(ui);
    ui.scope(|ui| {
        // 功能表裡的輸入欄預設沒有底色也沒有框線，看不出在哪裡：補上輸入框的底色與細框
        let field_bg = ui.visuals().extreme_bg_color;
        let border = ui.visuals().widgets.noninteractive.bg_stroke;
        ui.visuals_mut().widgets.inactive.bg_stroke = border;
        ui.horizontal(|ui| {
            // 輸入欄比一行字高，文字預設貼在上緣；要垂直置中，才會和旁邊的「前面」「後面」對齊
            ui.label(t("前面"));
            if *focus_prefix > 0 {
                *focus_prefix -= 1;
                ui.memory_mut(|m| m.request_focus(prefix_id));
                ui.ctx().request_repaint(); // 還有畫面要再要求一次焦點
            }
            ui.add(field(prefix, field_bg).id(prefix_id));
            ui.label(t("後面"));
            ui.add(field(suffix, field_bg));
        });
    });
    let empty = prefix.is_empty() && suffix.is_empty();
    let pair = (
        crate::unescape_wrap_text(prefix),
        crate::unescape_wrap_text(suffix),
    );
    let mut click = None;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!empty, egui::Button::new(apply_label))
            .clicked()
        {
            click = Some(PairClick::Apply(pair.0.clone(), pair.1.clone()));
        }
        if let Some((saved, editing)) = add {
            let full = saved.len() >= crate::settings::MAX_CUSTOM_WRAPS;
            let enabled = !empty && !full && !saved.contains(&pair);
            let button = ui
                .add_enabled(enabled, egui::Button::new(t("加入選單")))
                .on_disabled_hover_text(if full {
                    t("自訂項目已經太多，先移除幾個")
                } else {
                    t("前後文字都空的、或這一對已經在選單裡")
                })
                .on_hover_text(t("把這一對前後文字存進「用文字包住」選單，之後一點就能用"));
            if button.clicked() {
                click = Some(PairClick::Add(pair.0.clone(), pair.1.clone()));
            }
            if let Some(i) = editing.filter(|&i| i < saved.len()) {
                // 改成和另一項一樣、或沒有改，都不能存
                let changed = saved[i] != pair
                    && !saved.iter().enumerate().any(|(j, s)| j != i && *s == pair);
                if ui
                    .add_enabled(!empty && changed, egui::Button::new(t("儲存修改")))
                    .on_hover_text(t("把輸入欄的內容存回正在修改的那個項目"))
                    .clicked()
                {
                    click = Some(PairClick::Update(i, pair.0.clone(), pair.1.clone()));
                }
            }
        }
    });
    click
}

/// 選單裡顯示一對自訂前後文字的樣子：`前…後`，換行與 Tab 用符號表示，太長的截短。
pub fn shown_pair(prefix: &str, suffix: &str) -> String {
    let show = |s: &str| -> String {
        let s: String = s
            .chars()
            .map(|c| match c {
                '\n' => '↵',
                '\t' => '→',
                ' ' => '·',
                c => c,
            })
            .collect();
        if s.chars().count() > 12 {
            s.chars().take(11).chain(std::iter::once('…')).collect()
        } else {
            s
        }
    };
    format!("{}…{}", show(prefix), show(suffix))
}

/// 「用文字包住」清單裡使用者自己加的項目：和內建的隔一條線，每個項目右邊有「✎」可以修改、「✕」可以移除。
/// 點項目是 [`Action::Wrap`]（呼叫的人決定要不要順便關掉選單）；點 ✎ 把內容放進輸入欄準備修改
/// （再點一次取消）；點 ✕ 是 [`Action::RemoveCustomWrap`]。後兩者選單都維持開著。
/// 回傳這次有沒有點到項目本身。
pub fn custom_wrap_items(
    ui: &mut egui::Ui,
    customs: &[(String, String)],
    text: &mut CustomText,
    out: &mut Option<Action>,
) -> bool {
    if customs.is_empty() {
        return false;
    }
    ui.separator();
    // 項目撐到「目前選單裡最寬的內容」那麼寬（前面的內建項目已經排好了），不要自己再把選單撐大
    let menu_width = ui.min_rect().width();
    text.seen_pass = ui.ctx().cumulative_pass_nr();
    let mut applied = false;
    for (i, (prefix, suffix)) in customs.iter().enumerate() {
        ui.horizontal(|ui| {
            let side = ui.spacing().interact_size.y;
            let gap = ui.spacing().item_spacing.x;
            let width = (menu_width - 2.0 * (side + gap)).max(40.0);
            // 後面接一個會撐開的空白，文字才會靠左（橫向排列的按鈕預設置中），和其他項目一致
            let main = ui.add(
                egui::Button::new((shown_pair(prefix, suffix), egui::Atom::grow()))
                    .min_size(egui::vec2(width, 0.0)),
            );
            if main.clicked() {
                *out = Some(Action::Wrap(prefix.clone(), suffix.clone()));
                applied = true;
            }
            let editing = text.wrap_editing == Some(i);
            let edit = ui
                .add(
                    egui::Button::new("✎")
                        .min_size(egui::vec2(side, 0.0))
                        .selected(editing),
                )
                .on_hover_text(t("修改這個自訂項目：內容會放進下面的輸入欄，改好按「儲存修改」（再按一次取消）"));
            if edit.clicked() {
                if editing {
                    text.wrap_editing = None;
                } else {
                    text.wrap_prefix = escape_for_field(prefix);
                    text.wrap_suffix = escape_for_field(suffix);
                    text.wrap_editing = Some(i);
                    // 游標直接放進「前面」輸入欄，不用再點一下
                    text.focus_prefix = 3;
                }
            }
            let remove = ui
                .add(egui::Button::new("✕").min_size(egui::vec2(side, 0.0)))
                .on_hover_text(t("從選單移除這個自訂項目"));
            if remove.clicked() {
                *out = Some(Action::RemoveCustomWrap(i));
            }
        });
    }
    applied
}
/// 畫功能表，回傳使用者選的動作。
pub fn show(ui: &mut egui::Ui, info: &MenuInfo, text: &mut CustomText) -> Option<Action> {
    let mut action = None;
    let state = info.state;
    let buffer = info.buffer;
    let has_selection = state.all_selections().0.iter().any(|s| !s.is_empty());
    // 排序、去重這類「整批的行」操作要選到兩行以上（多重選取時不適用）
    let (first, last) = state.selected_lines(buffer);
    let multi_line = !state.has_multi() && first < last;
    // 搜尋用的文字：選取的單行文字，沒有選取就是游標下的單字
    let query = query_text(state, buffer);

    ui.set_min_width(230.0);

    // ── 剪貼簿 ──
    item(ui, &mut action, t("剪下"), Some((CTRL, Key::X)), has_selection, Action::EditorCut);
    item(ui, &mut action, t("複製"), Some((CTRL, Key::C)), has_selection, Action::EditorCopy);
    item(ui, &mut action, t("貼上"), Some((CTRL, Key::V)), true, Action::EditorPaste);
    item(
        ui,
        &mut action,
        t("全選"),
        Some((CTRL, Key::A)),
        true,
        Action::EditorCommand("selectAll"),
    );

    // ── 包覆 ──
    ui.separator();
    custom_submenu(ui, t("用文字包住"), true, |ui| {
        for preset in wrap_presets() {
            let label = format!("{}   {}", preset.shown, preset.name);
            if ui.button(label).clicked() {
                action = Some(Action::Wrap(preset.prefix.to_owned(), preset.suffix.to_owned()));
                ui.close();
            }
        }
        if custom_wrap_items(ui, info.custom_wraps, text, &mut action) {
            ui.close();
        }
        match pair_fields(
            ui,
            &mut text.wrap_prefix,
            &mut text.wrap_suffix,
            t("套用"),
            Some((info.custom_wraps, text.wrap_editing)),
            &mut text.focus_prefix,
        ) {
            Some(PairClick::Apply(prefix, suffix)) => {
                action = Some(Action::Wrap(prefix, suffix));
                ui.close();
            }
            Some(PairClick::Add(prefix, suffix)) => {
                action = Some(Action::AddCustomWrap(prefix, suffix));
            }
            Some(PairClick::Update(i, prefix, suffix)) => {
                action = Some(Action::UpdateCustomWrap(i, prefix, suffix));
            }
            None => {}
        }
    });
    custom_submenu(ui, t("移除外層的包覆"), has_selection, |ui| {
        item(
            ui,
            &mut action,
            t("自動判斷（引號、括號、**、程式碼區塊…）"),
            None,
            true,
            Action::EditorTransform(Transform::Unwrap),
        );
        if let Some(PairClick::Apply(prefix, suffix)) = pair_fields(
            ui,
            &mut text.unwrap_prefix,
            &mut text.unwrap_suffix,
            t("移除"),
            None,
            &mut 0,
        ) {
            action = Some(Action::UnwrapWith(prefix, suffix));
            ui.close();
        }
    });

    // ── 搜尋 ──
    ui.separator();
    if info.scope_on {
        item(
            ui,
            &mut action,
            t("結束只在選取範圍內搜尋"),
            None,
            true,
            Action::SetFindScope(false),
        );
    } else {
        item(
            ui,
            &mut action,
            t("只在選取範圍內搜尋"),
            None,
            !state.sel.is_empty(),
            Action::FindInSelection,
        );
    }
    let find_label = if has_selection {
        t("搜尋選取的文字")
    } else {
        t("搜尋游標下的單字")
    };
    item(
        ui,
        &mut action,
        find_label,
        Some((CTRL, Key::F)),
        query.is_some(),
        Action::FindText {
            text: query.clone().unwrap_or_default(),
            folder: false,
        },
    );
    item(
        ui,
        &mut action,
        t("在資料夾中搜尋"),
        Some((CTRL_SHIFT, Key::F)),
        query.is_some(),
        Action::FindText {
            text: query.clone().unwrap_or_default(),
            folder: true,
        },
    );

    // ── 轉換 ──
    ui.separator();
    ui.add_enabled_ui(has_selection, |ui| {
        ui.menu_button(t("轉換"), |ui| {
            let case = |kind| Action::EditorTransform(Transform::Case(kind));
            item(ui, &mut action, t("轉為大寫"), None, true, case(CaseKind::Upper));
            item(ui, &mut action, t("轉為小寫"), None, true, case(CaseKind::Lower));
            item(ui, &mut action, t("每個字的第一個字母大寫"), None, true, case(CaseKind::Title));
            ui.separator();
            let lines = |tr| Action::EditorTransform(tr);
            item(
                ui,
                &mut action,
                t("排序行（由小到大）"),
                None,
                multi_line,
                lines(Transform::SortLines { descending: false }),
            );
            item(
                ui,
                &mut action,
                t("排序行（由大到小）"),
                None,
                multi_line,
                lines(Transform::SortLines { descending: true }),
            );
            item(
                ui,
                &mut action,
                t("移除重複的行"),
                None,
                multi_line,
                lines(Transform::DedupeLines),
            );
            item(
                ui,
                &mut action,
                t("反轉行的順序"),
                None,
                multi_line,
                lines(Transform::ReverseLines),
            );
        });
    });

    // ── 行與程式碼 ──
    ui.menu_button(t("行"), |ui| {
        item(
            ui,
            &mut action,
            t("複製這一行"),
            Some((ALT_SHIFT, Key::ArrowDown)),
            true,
            Action::EditorCommand("duplicateLine"),
        );
        item(
            ui,
            &mut action,
            t("刪除這一行"),
            Some((CTRL_SHIFT, Key::K)),
            true,
            Action::EditorCommand("deleteLine"),
        );
        item(
            ui,
            &mut action,
            t("上移一行"),
            Some((ALT, Key::ArrowUp)),
            true,
            Action::EditorCommand("moveLineUp"),
        );
        item(
            ui,
            &mut action,
            t("下移一行"),
            Some((ALT, Key::ArrowDown)),
            true,
            Action::EditorCommand("moveLineDown"),
        );
    });
    ui.menu_button(t("程式碼"), |ui| {
        item(
            ui,
            &mut action,
            t("切換註解"),
            Some((CTRL, Key::Slash)),
            true,
            Action::EditorCommand("toggleComment"),
        );
        item(
            ui,
            &mut action,
            t("增加縮排"),
            Some((CTRL, Key::CloseBracket)),
            true,
            Action::EditorCommand("indent"),
        );
        item(
            ui,
            &mut action,
            t("減少縮排"),
            Some((CTRL, Key::OpenBracket)),
            true,
            Action::EditorCommand("unindent"),
        );
        item(
            ui,
            &mut action,
            t("排列格式"),
            Some((ALT_SHIFT, Key::F)),
            true,
            Action::Reformat,
        );
    });

    // ── 巨集 ──
    let usable: Vec<(usize, &MacroEntry)> = info
        .macros
        .iter()
        .enumerate()
        .filter(|(_, m)| m.applies_to(info.lang))
        .collect();
    if !usable.is_empty() {
        ui.menu_button(t("巨集"), |ui| {
            for (i, m) in usable {
                if ui.button(&m.name).clicked() {
                    action = Some(Action::RunMacroEntry(i));
                    ui.close();
                }
            }
        });
    }

    // ── 游標下（或選取的）連結與路徑 ──
    if let Some(target) = link_target(state, buffer, info.base_dir) {
        ui.separator();
        let label = tf_open(&target);
        if ui.button(label).clicked() {
            action = Some(match target {
                LinkTarget::Web(url) => Action::OpenWebLink(url),
                LinkTarget::Path(path) => Action::OpenLocalFile(path),
            });
            ui.close();
        }
    }
    action
}

/// 一個功能表項目：右邊標快捷鍵，`enabled` 為假時反灰。
fn item(
    ui: &mut egui::Ui,
    out: &mut Option<Action>,
    label: &str,
    shortcut: Option<(Modifiers, Key)>,
    enabled: bool,
    action: Action,
) {
    let mut button = egui::Button::new(label);
    if let Some((modifiers, key)) = shortcut {
        let text = ui
            .ctx()
            .format_shortcut(&egui::KeyboardShortcut::new(modifiers, key));
        button = button.shortcut_text(text);
    }
    if ui.add_enabled(enabled, button).clicked() {
        *out = Some(action);
        ui.close();
    }
}

/// 搜尋要用的文字：選取的單行文字；沒有選取就是游標下的單字。找不到（或太長）回傳 `None`。
fn query_text(state: &EditorState, buffer: &Buffer) -> Option<String> {
    if state.has_multi() {
        return None;
    }
    let range = state.sel.range();
    if !range.is_empty() {
        if range.len() > MAX_QUERY_CHARS {
            return None;
        }
        let text = buffer.slice(range);
        return (!text.contains('\n')).then_some(text);
    }
    let at = state.sel.head.min(buffer.len_chars());
    let word = motion::word_at(buffer.rope(), at);
    if word.is_empty() || word.len() > MAX_QUERY_CHARS {
        return None;
    }
    let text = buffer.slice(word);
    text.chars().any(char::is_alphanumeric).then_some(text)
}

/// 游標下（或選取）的東西能開什麼。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Web(String),
    Path(PathBuf),
}

fn tf_open(target: &LinkTarget) -> String {
    let shown = match target {
        LinkTarget::Web(url) => url.clone(),
        LinkTarget::Path(path) => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string()),
    };
    // 太長的網址只留前面
    let shown: String = if shown.chars().count() > 40 {
        shown.chars().take(39).chain(std::iter::once('…')).collect()
    } else {
        shown
    };
    feditor_core::tf!("開啟「{}」", shown)
}

/// 游標下（有單行選取就用選取）的文字是網址、或是存在的檔案／資料夾路徑。
fn link_target(state: &EditorState, buffer: &Buffer, base_dir: Option<&Path>) -> Option<LinkTarget> {
    if state.has_multi() {
        return None;
    }
    let range = state.sel.range();
    let token = if range.is_empty() {
        let head = state.sel.head.min(buffer.len_chars());
        let line = buffer.line_of_char(head);
        let col = head - buffer.line_start(line);
        token_at(&buffer.line_text(line), col)?
    } else {
        if range.len() > 500 {
            return None;
        }
        let text = buffer.slice(range);
        if text.contains('\n') {
            return None;
        }
        text.trim().to_owned()
    };
    classify_token(&token, base_dir)
}

fn classify_token(token: &str, base_dir: Option<&Path>) -> Option<LinkTarget> {
    let lower = token.get(..8).unwrap_or(token).to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(LinkTarget::Web(token.to_owned()));
    }
    let path = Path::new(token);
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir?.join(path)
    };
    // 不是路徑的普通單字（例如 hello）剛好和同資料夾的檔案同名時也會算：這是對的，那就是個檔案
    full.exists().then_some(LinkTarget::Path(full))
}

/// 一行文字裡，第 `col` 欄（字元）的游標所在的那一段「不含空白與括號引號」的文字。
fn token_at(line: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let is_sep = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '|'
                    | '「' | '」' | '『' | '』' | '（' | '）'
            )
    };
    let col = col.min(chars.len());
    let mut start = if col < chars.len() && !is_sep(chars[col]) {
        col
    } else if col > 0 && !is_sep(chars[col - 1]) {
        col - 1
    } else {
        return None;
    };
    let mut end = start + 1;
    while start > 0 && !is_sep(chars[start - 1]) {
        start -= 1;
    }
    while end < chars.len() && !is_sep(chars[end]) {
        end += 1;
    }
    let token: String = chars[start..end].iter().collect();
    // 句子裡的網址後面常跟著標點
    let token = token.trim_end_matches(['.', ',', ':', ';', '!', '?']);
    (!token.is_empty()).then(|| token.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_under_the_caret_stops_at_spaces_quotes_and_brackets() {
        assert_eq!(token_at("see https://a.b/c now", 8).as_deref(), Some("https://a.b/c"));
        assert_eq!(token_at("see https://a.b/c now", 4).as_deref(), Some("https://a.b/c"));
        assert_eq!(token_at("see https://a.b/c now", 17).as_deref(), Some("https://a.b/c"), "緊接在字尾的游標");
        assert_eq!(token_at("[x](https://a.b)", 8).as_deref(), Some("https://a.b"));
        assert_eq!(token_at("go to https://a.b.", 10).as_deref(), Some("https://a.b"), "句尾的標點不算");
        assert_eq!(token_at("open \"C:\\a b\\c.txt\" now", 8).as_deref(), Some("C:\\a"));
        assert_eq!(token_at("a  b", 2), None, "兩個空白中間");
        assert_eq!(token_at("", 0), None);
    }

    #[test]
    fn a_saved_pair_is_shown_short_with_visible_whitespace() {
        assert_eq!(shown_pair("<b>", "</b>"), "<b>…</b>");
        assert_eq!(shown_pair("```\n", "\n```"), "```↵…↵```");
        assert_eq!(shown_pair(" ", "\t"), "·…→");
        assert_eq!(shown_pair("a-very-long-prefix", ")"), "a-very-long……)");
    }

    #[test]
    fn editing_a_saved_pair_puts_back_exactly_what_was_saved() {
        for (p, s) in [("```\n", "\n```"), ("a\\b", "\t"), ("<b>", "</b>"), ("", "x")] {
            let back = (
                crate::unescape_wrap_text(&escape_for_field(p)),
                crate::unescape_wrap_text(&escape_for_field(s)),
            );
            assert_eq!(back, (p.to_owned(), s.to_owned()));
        }
    }

    #[test]
    fn editing_state_is_dropped_once_the_menu_stops_being_drawn() {
        let mut text = CustomText {
            wrap_editing: Some(1),
            wrap_prefix: "a".into(),
            wrap_suffix: "b".into(),
            seen_pass: 10,
            ..Default::default()
        };
        text.expire(10); // 同一個畫面
        text.expire(11); // 下一個畫面：功能表還開著（上一個畫面有畫）
        assert_eq!(text.wrap_editing, Some(1));
        text.expire(12); // 隔了一個畫面沒畫出來：關了
        assert_eq!(text.wrap_editing, None);
        assert!(text.wrap_prefix.is_empty() && text.wrap_suffix.is_empty());
        // 沒在修改時，輸入欄裡自己打的字不動
        text.wrap_prefix = "typed".into();
        text.expire(99);
        assert_eq!(text.wrap_prefix, "typed");
    }

    #[test]
    fn web_links_are_recognised_and_other_tokens_must_be_existing_paths() {
        let dir = std::env::temp_dir();
        assert_eq!(
            classify_token("HTTPS://example.com/x", None),
            Some(LinkTarget::Web("HTTPS://example.com/x".into()))
        );
        assert_eq!(classify_token("definitely-not-a-file-xyz", Some(&dir)), None);
        assert_eq!(classify_token("relative-without-base", None), None);
        let found = classify_token(dir.to_str().unwrap(), None);
        assert_eq!(found, Some(LinkTarget::Path(dir)));
    }
}
