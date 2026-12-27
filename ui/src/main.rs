// FEditor UI：以 egui 自繪。編輯區是自繪的（見 editor 模組），不用 egui 的 TextEdit。
// 操作以工具列按鈕為主，不使用功能表。

// Windows 的 release 版是視窗程式：不要在背後多開一個主控台視窗（debug 版保留，方便看輸出）
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod agent_skill;
mod cli_command;
mod desktop_entry;
mod conpty;
mod document;
mod editor;
mod editor_menu;
// 管理員終端機的傳輸格式：只有 Windows 會用到，但沒有平台相關的程式，所以到處都能跑單元測試。
// 還沒有程式用到它（畫面端接上之後拿掉這個 allow）
#[allow(dead_code)]
mod elevated_proto;
#[cfg(windows)]
mod elevated_host;
mod elevate;
#[cfg(windows)]
mod remote_pty;
mod example_pack;
mod ext_install;
mod file_assoc;
mod file_dialog;
mod default_terminal;
#[cfg(windows)]
mod handoff;
mod open_url;
mod find;
mod folder_search;
mod fonts;
mod icons;
mod ime_case;
#[cfg(windows)]
mod jump_list;
mod language;
mod lan;
mod agent_resume;
mod lan_machines;
#[cfg(target_os = "macos")]
mod mac_titlebar;
#[cfg(target_os = "macos")]
mod macos_open;
mod macro_lib;
mod macros;
mod modal;
mod pane_ops;
mod panes;
mod preview;
mod preview_pane;
mod preview_ui;
mod project_cmd;
mod project_rules;
mod pty_tap;
mod recent;
mod recent_os;
mod runtime_env;
mod scheme;
mod search_dock;
mod session;
mod settings;
mod shell_integration;
#[cfg(target_os = "linux")]
mod system_buttons;
#[cfg(target_os = "linux")]
mod system_theme;
mod shortcuts;
mod single_instance;
mod ssh_url;
mod wait_files;
mod svg_text;
mod syntax;
mod tabs;
mod terminal;
mod terminal_pane;
#[cfg(windows)]
mod text_drop;
use terminal_pane::DropPayload;
mod scroll_sync;
mod shell_icons;
mod terminal_text;
mod theme;
mod watcher;
#[cfg(windows)]
mod win_frame;
#[cfg(windows)]
mod win_icon;
mod window_chrome;
#[cfg(target_os = "linux")]
mod window_shadow;

use document::{Document, SaveDocError};
use editor::model::EditorState;
use eframe::egui;
use egui::text::CCursor;
use egui::text_selection::CCursorRange;
use encoding_rs::Encoding;
use feditor_core::fileio::{LineEnding, common_encodings, format_choices, format_label};
use feditor_core::i18n::t;
use feditor_core::tf;
use find::FindState;
use icons::Icon;
use settings::{
    DEFAULT_FONT_SIZE, DEFAULT_PREVIEW_FONT_SIZE, DEFAULT_TERMINAL_FONT_SIZE,
    DEFAULT_TERMINAL_MIN_CONTRAST, MAX_FONT_SIZE, MAX_TERMINAL_CONTRAST, MIN_FONT_SIZE,
    MIN_TERMINAL_CONTRAST, Settings, ThemeChoice, adjust_font_size, clamp_font_size, zoom_steps,
};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 窗格 `pane` 的編輯畫面的 id（鍵盤焦點、捲動位置都掛在它上面）。
fn editor_id(pane: panes::PaneId) -> egui::Id {
    egui::Id::unique(("editor", pane))
}

fn folder_dir_id() -> egui::Id {
    egui::Id::unique("folder_dir_input")
}

fn folder_filter_id() -> egui::Id {
    egui::Id::unique("folder_filter_input")
}

fn find_input_id() -> egui::Id {
    egui::Id::unique("find_input")
}

fn replace_input_id() -> egui::Id {
    egui::Id::unique("replace_input")
}

/// 下拉選單剛好容納最長項目所需的寬度：文字寬度 + 右側箭頭 + 內距。
fn combo_width<'a>(ui: &egui::Ui, labels: impl IntoIterator<Item = &'a str>) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_w = labels
        .into_iter()
        .map(|s| {
            ui.painter()
                .layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::PLACEHOLDER)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);
    let spacing = ui.spacing();
    text_w + spacing.icon_width + spacing.button_padding.x * 2.0 + spacing.item_spacing.x
}

/// 從目前位置往右到可見範圍（裁切範圍）邊緣的寬度：區域比內容窄、內容被裁掉的時候，
/// 排版要用這個寬度才不會把右邊的欄位排到看不見的地方。
fn visible_width(ui: &egui::Ui) -> f32 {
    ui.available_width()
        .min((ui.clip_rect().right() - ui.cursor().left()).max(0.0))
}

/// 一個有標題、有外框的區塊：上面是區塊名稱（後面接一段淡色的說明 `note`，例如筆數），下面是框起來的內容。
/// `fill` 為真時填滿剩下的空間，否則只有寬度撐滿、高度依內容。
fn captioned_group(
    ui: &mut egui::Ui,
    caption: &str,
    note: &str,
    fill: bool,
    add: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0; // 標題和後面的說明隔開一點
        ui.label(egui::RichText::new(caption).strong());
        if !note.is_empty() {
            ui.label(egui::RichText::new(note).color(ui.visuals().weak_text_color()));
        }
    });
    ui.add_space(3.0); // 標題和框之間留一點空
    // 右邊不留內邊距：表格的捲軸才會貼著框的右邊線（和編輯窗格一樣），內容自己留空
    let mut frame = egui::Frame::group(ui.style());
    frame.inner_margin.right = 0;
    frame.show(ui, |ui| {
        if fill {
            ui.set_min_size(ui.available_size());
        } else {
            ui.set_min_width(visible_width(ui));
        }
        add(ui);
    });
}

/// 兩個表格中間的分隔條：滑鼠移上去變成調整大小的游標，中間畫三個小點提示可以拖。
fn split_handle(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, horizontal_bar: bool) {
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(if horizontal_bar {
            egui::CursorIcon::ResizeVertical
        } else {
            egui::CursorIcon::ResizeHorizontal
        });
    }
    let color =
        ui.visuals()
            .weak_text_color()
            .gamma_multiply(if resp.hovered() || resp.dragged() {
                1.0
            } else {
                0.6
            });
    for k in -1..=1 {
        let off = k as f32 * 5.0;
        let c = if horizontal_bar {
            rect.center() + egui::vec2(off, 0.0)
        } else {
            rect.center() + egui::vec2(0.0, off)
        };
        ui.painter().circle_filled(c, 1.2, color);
    }
}
/// 結果表格的交錯列底色（egui 內建的條紋用的 `faint_bg_color` 在多數配色下和背景幾乎一樣，看不出來）。
fn set_stripe(ui: &mut egui::Ui) {
    let stripe = ui.visuals().text_color().gamma_multiply(0.07);
    ui.visuals_mut().faint_bg_color = stripe;
}

/// 小圖示按鈕的寬度（見 `icons::Size::Small`）。
const SMALL_BUTTON_W: f32 = 22.0;

/// 結果表格標題列的高度。
const TABLE_HEADER_H: f32 = 20.0;

/// 要讓第 `row` 列在表格中置中而且完整顯示，垂直捲動要捲多少：egui_extras 的 `scroll_to_row`
/// 沒把標題列的高度算進去，選到前面幾列時會被標題列蓋掉一部分，所以自己算。
fn centered_offset(row: usize, total: usize, row_h: f32, gap_y: f32, avail_h: f32) -> f32 {
    let pitch = row_h + gap_y;
    let view = (avail_h - TABLE_HEADER_H - gap_y).max(row_h);
    let max = (total as f32 * pitch - view).max(0.0);
    (row as f32 * pitch - (view - row_h) / 2.0).clamp(0.0, max)
}

/// 兩個路徑是不是同一個檔案：先直接比，不同再比正規化後的路徑（大小寫、斜線、相對路徑寫法不同）。
fn same_file(doc: Option<&std::path::Path>, hit: &std::path::Path) -> bool {
    let Some(doc) = doc else { return false };
    doc == hit || matches!((doc.canonicalize(), hit.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// 結果表格「內容」欄的一行文字：去掉行首空白，命中的字用選取色標出。
/// 搜尋結果列的右鍵功能表：複製、在檔案管理員顯示、從結果排除（開啟不放進來：單擊那一列就是開啟）。`index` 是這一列對應的命中編號；
/// `line` 為真是命中表格的列（多一個「複製這一行」與「複製路徑和行號」）。
fn result_menu(
    ui: &mut egui::Ui,
    folder: &folder_search::FolderSearch,
    index: usize,
    line: bool,
    action: &mut Option<Action>,
) {
    let hit = &folder.hits[index];
    let mut pick = |ui: &mut egui::Ui, label: &str, a: Action| {
        if ui.button(label).clicked() {
            *action = Some(a);
            ui.close();
        }
    };
    if line {
        pick(ui, t("複製這一行的文字"), Action::CopyText(hit.text.clone()));
    }
    // 目前文件的搜尋結果沒有檔案路徑可以複製、顯示、排除
    if folder.text_scope {
        return;
    }
    if line {
        ui.separator();
    }
    pick(
        ui,
        t("複製完整路徑"),
        Action::CopyText(hit.path.display().to_string()),
    );
    pick(
        ui,
        t("複製相對路徑"),
        Action::CopyText(folder.display_path(hit)),
    );
    if line {
        pick(
            ui,
            t("複製路徑和行號"),
            Action::CopyText(format!("{}:{}", hit.path.display(), hit.line + 1)),
        );
    }
    pick(ui, t("在檔案管理員中顯示"), Action::RevealPath(hit.path.clone()));
    ui.separator();
    pick(
        ui,
        t("從結果中排除這個檔案"),
        Action::ExcludeHitFile(hit.path.clone()),
    );
}

fn hit_job(ui: &egui::Ui, hit: &feditor_core::grep::Hit) -> egui::text::LayoutJob {
    let chars: Vec<char> = hit.text.chars().collect();
    let start = hit
        .range
        .start
        .saturating_sub(hit.text_offset)
        .min(chars.len());
    let end = hit
        .range
        .end
        .saturating_sub(hit.text_offset)
        .clamp(start, chars.len());
    let lead = chars
        .iter()
        .take(start)
        .take_while(|c| c.is_whitespace())
        .count();
    let seg = |a: usize, b: usize| -> String {
        chars[a..b]
            .iter()
            .map(|&c| if c == '\t' { ' ' } else { c })
            .collect()
    };
    let plain = egui::TextFormat {
        font_id: egui::TextStyle::Monospace.resolve(ui.style()),
        color: ui.visuals().text_color(),
        ..Default::default()
    };
    // 命中的字只改文字顏色，不加底色
    let marked = egui::TextFormat {
        color: ui.visuals().warn_fg_color,
        ..plain.clone()
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(&seg(lead, start), 0.0, plain.clone());
    job.append(&seg(start, end), 0.0, marked);
    job.append(&seg(end, chars.len()), 0.0, plain);
    job
}

/// 搜尋框或取代框有鍵盤焦點時，讓它自己留住 Tab：egui 預設會在畫面一開始就把 Tab 當成「移到下一個元件」，
/// 留住之後 Tab 才會留在事件裡，由 [`App::tab_between_find_and_replace`] 在搜尋與取代之間切換。
/// 方向鍵照原本的樣子留給輸入框（游標左右移動）。
fn keep_tab_in_find_inputs(ui: &egui::Ui) {
    let filter = egui::EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: false,
    };
    ui.memory_mut(|m| {
        for id in [find_input_id(), replace_input_id()] {
            if m.has_focus(id) {
                m.set_focus_lock_filter(id, filter);
            }
        }
    });
}

/// 右鍵選單各個項目的文字（跟著目前的介面語言）。
fn shell_menu_labels() -> shell_integration::Labels {
    shell_integration::Labels {
        open: t("用 FEditor 開啟").to_owned(),
        pick: t("用 FEditor 選取檔案開啟…").to_owned(),
        terminal: t("在 FEditor 終端機開啟").to_owned(),
    }
}

/// 檔案管理員的名稱（設定面板的標籤用）。
fn file_manager_name() -> &'static str {
    if cfg!(windows) {
        t("檔案總管")
    } else {
        "Finder"
    }
}

/// 真正去加入（`on`）或移除右鍵選單。
fn apply_shell_menu(on: bool, labels: &shell_integration::Labels) -> Result<(), String> {
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        shell_integration::enable(&exe, labels)
    } else {
        shell_integration::disable()
    }
}

/// 配色狀態鈕目前要顯示的圖示。
fn theme_icon(choice: ThemeChoice) -> Icon {
    match choice {
        ThemeChoice::System => Icon::ThemeSystem,
        ThemeChoice::Light => Icon::ThemeLight,
        ThemeChoice::Dark => Icon::ThemeDark,
    }
}

/// 介面語言狀態鈕目前要顯示的圖示。
fn language_icon(choice: feditor_core::i18n::LangChoice) -> Icon {
    use feditor_core::i18n::LangChoice;
    match choice {
        LangChoice::System => Icon::LangSystem,
        LangChoice::Chinese => Icon::LangChinese,
        LangChoice::English => Icon::LangEnglish,
    }
}

fn theme_label(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::System => t("跟隨系統"),
        ThemeChoice::Light => t("淺色"),
        ThemeChoice::Dark => t("深色"),
    }
}

/// 確認對話框回答之後要接著做的事。
enum Then {
    /// 只是告知：按了按鈕就關掉，沒有後續動作。
    Notice,
    /// 啟動時發現 skill 有新版：是＝全部更新，否＝打開設定面板的 Skill 頁。
    SkillUpdate,
    CloseTab,
    /// 終端機裡還有程式在跑，確認要不要連它一起關掉。
    CloseRunningTerminal,
    /// 關閉窗格（`App::closing_pane`）之前，逐一問裡面未儲存的文件。
    ClosePane,
    CloseWindow,
    Reload(&'static Encoding),
    DeleteMacro(usize),
    External,
    /// 錄好的巨集原始碼，等使用者輸入名稱後存檔。
    SaveRecording(String),
    /// 重新命名巨集庫裡的第 i 支巨集（改檔頭的 `@name`）。
    RenameMacro(usize),
    /// 重新命名作用中文件的檔案（磁碟上的檔名）。
    RenameFile,
    /// 幫目前的終端機分頁取名字。
    RenameTerminal,
    /// 把正在編輯的配色另存成自訂配色。
    SaveSchemeAs,
    /// 在搜尋結果的所有檔案裡全部取代。
    ReplaceInFolder,
    /// `feditor install` 要求安裝一個檔案：使用者按了「安裝」才寫入，結果回覆給等著的指令。
    InstallExtension(Box<InstallJob>),
    /// 在 Finder 雙按的檔案：是＝在終端機執行，否＝開來編輯。
    RunFile(PathBuf),
    /// 在預覽裡點的、或別的程式要求開啟的 `ssh://` 網址：使用者按了「連線」才連。
    ConnectSsh(ssh_url::Target),
    /// 巨集（`App::macro_run`）的 `alert`／`confirm`。
    MacroDialog,
}

/// 文件存檔之後（或使用者取消另存、存檔失敗）要接著做的事，見 [`App::after_save`]。
#[derive(Clone, Copy)]
enum AfterSave {
    Nothing,
    /// 雙按沒有檔案的分頁：存成功就記下工作階段。
    SaveSession,
    CloseTab,
    ClosePane,
    CloseWindow,
}

/// 在系統交談窗選好路徑之後要接著做的事，見 [`App::paths_picked`]。
enum AfterPick {
    /// 開啟選到的檔案，再處理還沒問的資料夾（一次拖進好幾個資料夾）。
    Open(Vec<PathBuf>),
    /// 把 `doc` 這份文件（見 [`App::doc_key`]）存到選到的路徑。
    SaveAs { doc: DocKey, after: AfterSave },
    RunMacro,
    SearchFolder,
    /// 安裝（或移除）第幾個 skill 到選到的資料夾。
    Skill { skill: usize, install: bool },
}

/// 停在對話框的巨集。文字與編輯狀態借給它了，`App::doc` 裡這段時間放的是執行前的複本。
struct MacroRun {
    running: macros::Running,
    doc: DocKey,
    dialog: macros::Dialog,
}

/// 認出一份文件：路徑，與「未命名」的號碼。
type DocKey = (Option<PathBuf>, usize);

/// 等使用者確認的一次安裝或移除。
struct InstallJob {
    action: JobAction,
    /// 等著回覆的 `feditor install`／`feditor uninstall`；從設定面板按的移除沒有人在等，是 `None`。
    reply: Option<std::sync::mpsc::Sender<Result<String, String>>>,
    /// 等的指令逾時放棄了：對話框要關掉，之後也不能再動檔案。
    expired: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

enum JobAction {
    Install(ext_install::Plan),
    Remove(ext_install::RemovePlan),
}

impl InstallJob {
    fn is_expired(&self) -> bool {
        self.expired
            .as_ref()
            .is_some_and(|e| e.load(std::sync::atomic::Ordering::SeqCst))
    }

    fn kind(&self) -> ext_install::Kind {
        match &self.action {
            JobAction::Install(p) => p.kind,
            JobAction::Remove(p) => p.kind,
        }
    }

    fn removing(&self) -> bool {
        matches!(self.action, JobAction::Remove(_))
    }

    /// 把結果回覆給等著的指令（沒有人在等就什麼也不做）。
    fn tell(&self, result: Result<String, String>) {
        if let Some(tx) = &self.reply {
            let _ = tx.send(result);
        }
    }
}

/// 在安裝或移除的對話框裡放上重點（例如專案命令規則會執行的命令）與完整的檔案內容，都可以捲動。
/// 檔案內容和編輯區一樣依檔名上色；`colored` 是使用者有沒有開語法上色。
fn with_file_content(
    spec: modal::Spec,
    kind: ext_install::Kind,
    file_name: &str,
    content: &str,
    colored: bool,
) -> modal::Spec {
    let summary = ext_install::summary_lines(kind, content);
    let spec = if summary.is_empty() {
        spec
    } else {
        spec.block(None, &summary.join("\n"), None)
    };
    let title = tf!("檔案內容（{n} 行）", n = content.lines().count());
    let lang = syntax::language_for_name(file_name).filter(|_| colored);
    spec.block(Some(title), content, lang)
}

struct Pending {
    spec: modal::Spec,
    then: Then,
    /// 有的話，對話框裡會有一個文字框（重新命名、命名巨集）。
    input: Option<modal::Input>,
}

impl Pending {
    fn new(spec: modal::Spec, then: Then) -> Self {
        Pending {
            spec,
            then,
            input: None,
        }
    }

    fn with_input(mut self, input: modal::Input) -> Self {
        self.input = Some(input);
        self
    }
}

/// 觸發快捷鍵時，系統同時送來的那個字元事件（Alt+M 會多一個 "m"）不能讓編輯區當成打字收走。
/// 只丟掉文字等於這個鍵的字元，回傳丟掉幾個。
fn drop_key_text(events: &mut Vec<egui::Event>, key: egui::Key) -> usize {
    let before = events.len();
    let (symbol, name) = (
        key.symbol_or_name().to_lowercase(),
        key.name().to_lowercase(),
    );
    // egui 的減號符號是 Unicode 的「−」，實際打出來的是 ASCII 的 "-"
    let ascii_minus = key == egui::Key::Minus;
    events.retain(|e| match e {
        egui::Event::Text(t) => {
            let t = t.to_lowercase();
            t != symbol && t != name && !(ascii_minus && t == "-")
        }
        _ => true,
    });
    before - events.len()
}

/// 巨集面板每一列「適用的檔案類型」下拉清單的寬度。
const MACRO_TYPES_WIDTH: f32 = 120.0;

/// 圖示按鈕之間的間距（像素）。
const BUTTON_GAP: f32 = 4.0;
/// 命中表格「內容」欄的文字和左邊分隔線之間的留白。
const HITS_TEXT_PAD: f32 = 6.0;
/// 搜尋面板左上角搬移把手的寬度。
const FIND_GRIP_W: f32 = 12.0;

/// 搬移搜尋面板的把手：小圓點，拖曳就能把面板移到視窗的另一個邊緣。回傳是否剛開始拖曳。
fn find_grip(ui: &mut egui::Ui) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(FIND_GRIP_W, SMALL_BUTTON_W), egui::Sense::click_and_drag());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::Grab)
        .on_hover_text(t("拖曳，可以把搜尋面板移到視窗的另一個邊緣"));
    let color = if resp.hovered() { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    for row in 0..3 {
        for col in 0..2 {
            let p = rect.center() + egui::vec2(col as f32 * 4.0 - 2.0, row as f32 * 5.0 - 5.0);
            ui.painter().circle_filled(p, 1.2, color);
        }
    }
    resp.drag_started()
}

/// 搜尋面板至少這麼寬，命中項目才排在輸入與選項的右邊（再窄就上下排）。
const FIND_WIDE_MIN_W: f32 = 880.0;

/// 搜尋面板的結果區要畫哪一部分：整個（上下排）、只有檔案清單、只有命中項目（寬版面左右分開畫）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ResultsPart {
    All,
    Files,
    Hits,
}

/// 按下 `button` 展開的下拉清單。按鈕如果本身就在別的選單裡（工具列的「更多」面板），
/// 要用子選單：egui 的一般彈出視窗同一時間只能開一個，再開一個會把外面那層收掉。
fn menu_popup(
    ui: &egui::Ui,
    button: &egui::Response,
    close: egui::PopupCloseBehavior,
    content: impl FnOnce(&mut egui::Ui),
) {
    if egui::containers::menu::is_in_menu(ui) {
        // egui 的子選單滑鼠移上去就會展開；這裡要和工具列上一樣「按下才展開」，
        // 所以自己記開關，沒按之前不呼叫 show（外面的面板收起來再開時也要重新來過）
        let state_id = button.id.with("menu_popup_open");
        let pass = ui.ctx().cumulative_pass_nr();
        let (mut open, last_pass) = ui
            .data(|d| d.get_temp::<(bool, u64)>(state_id))
            .unwrap_or((false, 0));
        if pass > last_pass + 1 {
            open = false;
        }
        if button.clicked() {
            open = !open;
        }
        if open {
            let shown = egui::containers::menu::SubMenu::new()
                .config(egui::containers::menu::MenuConfig::new().close_behavior(close))
                .show(ui, button, content)
                .is_some();
            open = shown;
        }
        ui.data_mut(|d| d.insert_temp(state_id, (open, pass)));
    } else {
        egui::Popup::menu(button)
            .close_behavior(close)
            .show(content);
    }
}

/// 把這一列的元件間距縮成 [`BUTTON_GAP`]。放圖示按鈕的橫列開頭呼叫。
fn tight_buttons(ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing.x = BUTTON_GAP;
}

/// 設定面板左側的標籤（順序與 `settings_page` 的頁碼一致）。
const SETTINGS_TABS: [&str; 11] = [
    "介面",
    "編輯區",
    "檔案類型",
    "預覽",
    "終端機",
    "狀態列",
    "區網",
    "Skill",
    "範例",
    "快捷鍵",
    "關於",
];
/// 「區網」頁在 [`SETTINGS_TABS`] 裡的索引。
const LAN_TAB: usize = 6;
/// 「區網」頁的最小內容寬度：配對碼的輸入欄（20 個字加 3 個 `-`）要放得下。
const LAN_PAGE_MIN_WIDTH: f32 = 500.0;
/// 「Skill」頁在 [`SETTINGS_TABS`] 裡的索引。
const SKILL_TAB: usize = 7;
/// 「範例」頁在 [`SETTINGS_TABS`] 裡的索引。
const EXAMPLES_TAB: usize = 8;
/// 「快捷鍵」頁在 [`SETTINGS_TABS`] 裡的索引。
const SHORTCUTS_TAB: usize = 9;
/// 「關於」頁在 [`SETTINGS_TABS`] 裡的索引。
const ABOUT_TAB: usize = 10;

/// 巨集說明文件在 GitHub 上的網址（介面是英文就開英文版）。
fn macro_docs_url(english: bool) -> String {
    let file = if english { "macros.en.md" } else { "macros.md" };
    format!("https://github.com/codemee/feditor/blob/main/docs/{file}")
}

/// 設定面板每一頁至少這麼寬（內容更寬的頁面會把全部的頁面一起撐寬）。
const SETTINGS_PAGE_MIN_WIDTH: f32 = 420.0;

/// 「快捷鍵」頁的清單最高這麼高，再長就出現捲軸。
const SHORTCUTS_MAX_HEIGHT: f32 = 380.0;

/// 設定面板的一個群組：兩欄的表單。所有群組的標籤欄一樣寬，控制項才會左緣對齊。
fn settings_grid(ui: &mut egui::Ui, id: &str, add_rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .min_col_width(96.0)
        .spacing([14.0, 4.0])
        .show(ui, add_rows);
}

/// 設定面板群組的標題。
fn group_title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .strong()
            .color(ui.visuals().weak_text_color()),
    );
    ui.add_space(2.0);
}

/// 群組標題底下的一行小字說明（淡色）。
fn group_note(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .small()
            .color(ui.visuals().weak_text_color()),
    );
    ui.add_space(4.0);
}

/// 兩個群組之間的分隔。
fn group_gap(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(2.0);
}

/// 表單的一列：左邊文字標籤，右邊控制項。每一列的高度一律和圖示按鈕一樣高，
/// 標籤與控制項都垂直置中，列與列的間距才會一致（不會因為有沒有按鈕而忽大忽小）。
fn form_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    let height = icons::BUTTON_HEIGHT;
    ui.horizontal(|ui| {
        ui.set_min_height(height);
        ui.label(label);
    });
    ui.horizontal(|ui| {
        ui.set_min_height(height);
        add(ui);
    });
    ui.end_row();
}

/// 內容會往下長的一列（例如一串勾選框）：右欄用直向排列，格子才會算進整個高度，
/// 下一列不會疊上來（`form_row` 的右欄是橫向、置中對齊，內容比一列高時高度算不進去）。
fn form_row_tall(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(icons::BUTTON_HEIGHT);
        ui.label(label);
    });
    ui.vertical(add);
    ui.end_row();
}

/// 巨集「適用的檔案類型」清單裡列出的名稱：目前支援的每一種語言；巨集檔頭寫了清單裡沒有的名稱
/// （例如自訂語言檔被刪了）時，照樣列在最前面，讓使用者能取消它。
fn macro_type_names(current: &[String]) -> Vec<String> {
    let mut names: Vec<String> = syntax::all_languages()
        .iter()
        .map(|l| l.name.to_owned())
        .collect();
    for extra in current.iter().rev() {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(extra)) {
            names.insert(0, extra.clone());
        }
    }
    names
}

/// 在適用的檔案類型 `current` 裡勾選（`checked`）或取消 `name` 之後的新清單；其餘的順序不變。
fn toggled_langs(current: &[String], name: &str, checked: bool) -> Vec<String> {
    let mut next: Vec<String> = current
        .iter()
        .filter(|c| !c.eq_ignore_ascii_case(name))
        .cloned()
        .collect();
    if checked {
        next.push(name.to_owned());
    }
    next
}
/// 「用文字包住選取」清單裡的一項。
struct WrapPreset {
    prefix: &'static str,
    suffix: &'static str,
    /// 清單上顯示的樣子（`"…"`）；前後有換行的項目用文字表示。
    shown: &'static str,
    name: String,
}

/// 「用文字包住選取」的常用項目。
fn wrap_presets() -> Vec<WrapPreset> {
    let p = |prefix, suffix, shown, name: &str| WrapPreset {
        prefix,
        suffix,
        shown,
        name: name.to_owned(),
    };
    vec![
        p("\"", "\"", "\"…\"", t("雙引號")),
        p("'", "'", "'…'", t("單引號")),
        p("`", "`", "`…`", t("反引號")),
        p("(", ")", "(…)", t("括號")),
        p("[", "]", "[…]", t("方括號")),
        p("{", "}", "{…}", t("大括號")),
        p("<", ">", "<…>", t("角括號")),
        p("**", "**", "**…**", t("粗體（Markdown）")),
        p(
            "```\n",
            "\n```",
            "```…```",
            t("程式碼區塊（Markdown，前後各一行）"),
        ),
    ]
}

/// 自訂欄位裡的 `\n`、`\t`、`\\` 換成真正的換行、Tab、反斜線；其他的反斜線照原樣。
fn unescape_wrap_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('n') => {
                out.push('\n');
                chars.next();
            }
            Some('t') => {
                out.push('\t');
                chars.next();
            }
            Some('\\') => {
                out.push('\\');
                chars.next();
            }
            _ => out.push('\\'),
        }
    }
    out
}
/// 「找到專案設定，但工具用不了」的說明文字（選單裡不能按的一行，也用在執行時的提示）。
fn notice_text(notice: &project_cmd::Notice) -> String {
    match &notice.problem {
        None => tf!(
            "找到專案設定（{}），但系統上沒有 {}",
            notice.evidence,
            notice.tool
        ),
        Some(reason) => tf!(
            "找到專案設定（{}），但 {} 無法執行：{}",
            notice.evidence,
            notice.tool,
            reason
        ),
    }
}

/// 這一區的元件 hover／按下／展開時不畫外框，只保留底色。
/// 設定面板裡有邊框與底色的單行輸入欄。這個面板的樣式讓 `TextEdit` 沒有框線與底色（只剩文字），
/// 空的時候只看得到 hint，看起來像一般標籤、不像能輸入的地方。有焦點時邊框換成選取色。
fn boxed_text_edit(
    ui: &mut egui::Ui,
    text: &mut String,
    width: f32,
    hint: &str,
    monospace: bool,
) -> egui::Response {
    let border = ui.visuals().widgets.noninteractive.fg_stroke.color.gamma_multiply(0.5);
    let margin = egui::Margin::symmetric(6, 3);
    let framed = egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(4)
        .inner_margin(margin)
        .show(ui, |ui| {
            let mut edit = egui::TextEdit::singleline(text)
                .frame(egui::Frame::NONE)
                .desired_width(width - 12.0)
                .hint_text(hint);
            if monospace {
                edit = edit.font(egui::TextStyle::Monospace);
            }
            ui.add(edit)
        });
    if framed.inner.has_focus() {
        ui.painter().rect_stroke(
            framed.response.rect,
            4,
            egui::Stroke::new(1.5, ui.visuals().selection.stroke.color),
            egui::StrokeKind::Inside,
        );
    }
    framed.inner
}

fn no_hover_outline(ui: &mut egui::Ui) {
    let w = &mut ui.visuals_mut().widgets;
    for s in [&mut w.hovered, &mut w.active, &mut w.open] {
        s.bg_stroke = egui::Stroke::NONE;
        s.expansion = 0.0; // hover 時底色不要比原本的範圍大一圈
    }
}

/// 檔案拖到視窗上、還沒放開時的提示：游標所在的窗格蓋一層淡色，中間寫「放開以開啟 N 個檔案」。
/// 檔案放開時滑鼠在視窗內的位置（點）。OS 的拖放途中不會送滑鼠移動事件，egui 記的位置是舊的，
/// 所以 Windows、macOS 上直接問系統游標在哪裡，再換算成視窗內座標。
fn drop_position(ctx: &egui::Context) -> Option<egui::Pos2> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT { x: 0, y: 0 };
        // SAFETY: `pt` 是有效的輸出緩衝區
        if unsafe { GetCursorPos(&mut pt) } != 0 && ctx.input(|i| i.viewport().inner_rect).is_some()
        {
            return Some(screen_to_window(ctx, pt.x, pt.y));
        }
    }
    #[cfg(target_os = "macos")]
    if let (Some((x, y)), Some(rect)) = (
        macos_open::mouse_position(),
        ctx.input(|i| i.viewport().inner_rect),
    ) {
        return Some(egui::pos2(x, y) - rect.min.to_vec2());
    }
    ctx.input(|i| i.pointer.latest_pos())
}

/// 螢幕座標（像素）換算成視窗內的座標（點）。
#[cfg(windows)]
pub(crate) fn screen_to_window(ctx: &egui::Context, x: i32, y: i32) -> egui::Pos2 {
    let ppp = ctx.pixels_per_point();
    let origin = ctx
        .input(|i| i.viewport().inner_rect)
        .map_or(egui::Vec2::ZERO, |r| r.min.to_vec2());
    egui::pos2(x as f32 / ppp, y as f32 / ppp) - origin
}

fn drop_overlay(ctx: &egui::Context, rect: egui::Rect, count: usize, into_terminal: bool) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("drop_overlay"),
    ));
    let accent = ctx.global_style().visuals.selection.bg_fill;
    painter.rect_filled(rect, 0.0, accent.gamma_multiply(0.35));
    painter.rect_stroke(
        rect.shrink(8.0),
        egui::CornerRadius::same(8),
        egui::Stroke::new(2.0, accent),
        egui::StrokeKind::Inside,
    );
    let text = if into_terminal {
        t("放開以貼上路徑").to_owned()
    } else if count == 1 {
        t("放開以開啟檔案").to_owned()
    } else {
        tf!("放開以開啟 {count} 個檔案", count = count)
    };
    let color = ctx.global_style().visuals.strong_text_color();
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(20.0),
        color,
    );
}

/// 下拉清單裡面（選項）的樣式：選項 hover 時不畫外框，並在右邊留出捲軸的位置，
/// 這樣捲軸不會壓在選項（特別是被選取的那一項）的底色上。放在 `show_ui` 的開頭呼叫。
fn flat_list(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    no_hover_outline(ui);
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            right: 14,
            ..Default::default()
        })
        .show(ui, add);
}

/// 中央面板（放窗格的地方）的左右內縮。
const CENTRAL_SIDE_MARGIN: i8 = 0;
/// 窗格下緣和下方面板（狀態列）之間的空隙：有明顯的區隔就好，不要留太多。
const CENTRAL_BOTTOM_MARGIN: i8 = 0;
/// 下方面板（狀態列、輸出面板）上緣的內縮。
const BOTTOM_PANEL_TOP_MARGIN: i8 = 0;

/// 下方面板（狀態列、輸出面板）用的外框：預設的面板外框，但左右內縮改成和窗格卡片的外緣一樣
///（中央面板的內縮加上編輯區的空隙），內容的兩端才會和圓角框對齊。
fn aligned_panel_frame(style: &egui::Style) -> egui::Frame {
    let frame = egui::Frame::side_top_panel(style);
    let side = CENTRAL_SIDE_MARGIN + pane_ops::AREA_INSET_X.round() as i8;
    let m = frame.inner_margin;
    frame.inner_margin(egui::Margin {
        left: side,
        right: side,
        top: BOTTOM_PANEL_TOP_MARGIN,
        bottom: m.bottom,
    })
}

/// 設定面板裡數字欄位旁邊的單位（pt、欄…）。單位寫在輸入欄位的外面，輸入欄位裡只有數字，
/// 使用者就不會混淆「要不要連單位一起輸入」。
fn unit_label(ui: &mut egui::Ui, unit: &str) {
    ui.label(egui::RichText::new(unit).color(ui.visuals().weak_text_color()));
}

/// 工具列的群組分隔線：只畫一小段，比按鈕 hover 時的底色還矮。
/// （`ui.separator()` 在橫向排列裡會撐滿整列高度，看起來太長。）
/// 狀態列的群組分隔線：和這一列的控制項一樣高，比工具列的短。
fn status_separator(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(1.0, ui.spacing().interact_size.y),
        egui::Sense::hover(),
    );
    let x = rect.center().x;
    let color = ui.visuals().widgets.noninteractive.bg_stroke.color;
    ui.painter().line_segment(
        [
            egui::pos2(x, rect.center().y - 7.0),
            egui::pos2(x, rect.center().y + 7.0),
        ],
        egui::Stroke::new(1.0, color),
    );
}

fn group_separator(ui: &mut egui::Ui) {
    // 配置的高度與按鈕相同，這樣不會改變整列的對齊；寬度只留線本身，
    // 加上兩側各一個按鈕間距，群組之間就是 4 + 1 + 4 = 9 像素
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 30.0), egui::Sense::hover());
    let x = rect.center().x;
    let half = 8.0;
    let color = ui.visuals().widgets.noninteractive.bg_stroke.color;
    ui.painter().line_segment(
        [
            egui::pos2(x, rect.center().y - half),
            egui::pos2(x, rect.center().y + half),
        ],
        egui::Stroke::new(1.0, color),
    );
}

/// 尋找列的選項開關：點擊時翻轉並回傳 true。
fn option_toggle(ui: &mut egui::Ui, icon: Icon, tip: &str, value: &mut bool) -> bool {
    if icons::small_toggle(ui, icon, tip, *value, true).clicked() {
        *value = !*value;
        true
    } else {
        false
    }
}

/// 套用字型設定：編輯區用指定的等寬字型（`None` 表示系統預設）。
fn install_fonts(ctx: &egui::Context, settings: &settings::Settings) {
    // 預覽裡的 Mermaid 圖也用同一個字型（量文字寬度和畫字都要一致）
    egui_kit_markdown::set_font_family(settings.font_family.as_deref());
    ctx.set_fonts(fonts::build_fonts_with(
        settings.font_family.as_deref(),
        settings.terminal_font_family.as_deref(),
    ));
}

/// 規則表達式按鈕的 tooltip：基本語法速查，加上完整說明的連結。
fn regex_help(ui: &mut egui::Ui) {
    ui.set_max_width(400.0);
    ui.strong(t("規則表達式（Rust regex 語法）"));
    ui.add_space(2.0);
    egui::Grid::new("regex_help")
        .num_columns(2)
        .spacing([14.0, 2.0])
        .show(ui, |ui| {
            for (syntax, meaning) in [
                (".", t("任意字元（不含換行）")),
                ("\\d  \\w  \\s", t("數字、字母數字底線、空白")),
                ("^  $", t("行首、行尾（以「行」為單位）")),
                ("[abc]  [^abc]", t("其中之一、排除這些")),
                ("*  +  ?", t("重複 0 次以上、1 次以上、0 或 1 次")),
                ("{2,5}", t("重複 2 到 5 次（後面加 ? 為非貪婪）")),
                ("(…)  |", t("群組（取代時用 $1）、或")),
                ("\\.  \\(", t("跳脫特殊字元")),
                ("(?i)", t("不分大小寫")),
            ] {
                ui.label(egui::RichText::new(syntax).monospace());
                ui.label(meaning);
                ui.end_row();
            }
        });
    ui.add_space(4.0);
    ui.label(t(
        "取代字串：$1 代入群組，\\n 換行，\\t 跳位，$$ 為字面的 $",
    ));
    ui.add_space(4.0);
    ui.hyperlink_to(
        t("完整語法說明（docs.rs/regex）"),
        "https://docs.rs/regex/latest/regex/#syntax",
    );
}

#[derive(Clone, Copy, PartialEq)]
enum LogKind {
    Info,
    Output,
    Warn,
    Error,
}

/// 工具列或快捷鍵觸發的動作。先收集、等畫面畫完再處理，避免在繪製中途跳出對話框。
enum Action {
    New,
    Open,
    Save,
    SaveAs,
    RunMacro,
    RerunMacro,
    ClearLog,
    ToggleOutput,
    Reload(&'static Encoding),
    /// 開啟尋找面板；`replace` 為 true 時一併展開取代欄。
    Find {
        replace: bool,
    },
    FindNext,
    FindPrev,
    /// 搜尋字串或選項被改了：即時重新搜尋。
    FindChanged,
    ReplaceOne,
    ReplaceAll,
    CloseFind,
    /// 復原／重做。編輯區有焦點時由編輯區自己處理；焦點不在任何輸入框時（例如剛按完「全部取代」）走這裡。
    Undo,
    Redo,
    /// 切換配色（跟隨系統、淺色、深色），並記到設定檔。
    SetTheme(ThemeChoice),
    /// 選用配色：（是不是深色主題, 配色名稱）。
    SetScheme(bool, String),
    /// 編輯目前主題正在用的配色。
    EditScheme,
    OpenThemesDir,
    /// 設定編輯區的字級（點）。設定面板的字級欄與快捷鍵都走這一條，所以兩邊永遠同步。
    SetFontSize(f32),
    /// 設定預覽窗格的字級（點）。
    SetPreviewFontSize(f32),
    /// 預設的 Tab 欄數。
    SetTabWidth(u8),
    /// 輸入 Tab 時是否改用空白。
    SetTabSpaces(bool),
    /// 在檔案總管／Finder 的右鍵選單加入或移除 FEditor。
    SetShellMenu(bool),
    /// 在 `~/.local/bin` 加入或移除 `feditor` 指令。
    SetCliCommand(bool),
    SetDesktopEntry(bool),
    /// 區網訊息的總開關、埠、重新產生金鑰（見 `lan.rs`）。
    SetLanEnabled(bool),
    SetLanPort(u16),
    /// 這台在區網訊息裡的名稱。
    SetLanName(String),
    /// 區網訊息的配對：按「新增配對」產生配對碼、取消、移除或改名一台配對過的機器（識別碼）、
    /// 和另一台配對（位址、配對碼、別名）。
    LanNewPairing,
    LanCancelPairing,
    /// 區網訊息開不起來之後再試一次（例如占用埠的視窗已經關了）。
    LanRetry,
    LanRemoveMachine(String),
    LanRenameMachine(String, String),
    LanPair(String, String, String),
    /// 安裝（`true`）或移除（`false`）Agent skill；`None` 是讓使用者挑資料夾。
    /// （skill 的索引，Agent 的索引或 `None`＝讓使用者挑資料夾，安裝或移除）。
    SkillInstall(usize, Option<usize>, bool),
    /// 把所有「已安裝但過期」的 Agent skill 一次更新。
    SkillUpdateAll,
    /// 移除一個裝進設定資料夾的檔案（種類，主檔名）：先跳確認對話框。
    RemoveExtension(ext_install::Kind, String),
    /// 套用「範例」頁列出的範例；已經有的略過，不覆蓋。
    ApplyExamples,
    /// 看一個範例檔的完整內容。
    ShowExample(example_pack::Example),
    OpenSyntaxDir,
    /// 開啟專案命令規則的資料夾。
    OpenProjectRulesDir,
    /// 開關：重開時讓終端機裡原本在跑的 AI Agent 接續上次的對話。
    SetAgentResume(bool),
    /// 開啟 AI Agent 對應表（`agents.conf`）；還沒有這個檔就先用內建內容建立。
    OpenAgentTable,
    /// 讓 FEditor 當系統的預設終端機，或還原。
    SetDefaultTerminal(bool),
    /// 雙按檔案時，讓選到的類別預設用 FEditor 開啟（總開關）。
    SetFileAssoc(bool),
    /// 勾選或取消某一類檔案（`file_assoc::GROUPS` 的名稱）。
    SetFileAssocGroup(String, bool),
    /// 手動選這個專案（專案資料夾）用的執行環境；`None` 是回到自動搜尋。
    SetRuntime(String, Option<String>),
    /// 手動選專案命令：（`project_cmd::command_choice_key`, 命令的 id；`None` 回到自動）。
    SetProjectCommand(String, Option<String>),
    /// 丟掉這個資料夾的搜尋結果重新搜尋。
    RefreshRuntime(PathBuf),
    /// 把第 i 支巨集適用的檔案類型設成這些（空的是所有檔案；改檔頭的 `@lang`）。
    SetMacroLangs(usize, Vec<String>),
    /// 打開設定面板的「快捷鍵」頁（看內建與巨集的快捷鍵）。
    ShowShortcuts,
    /// 在瀏覽器開啟巨集的說明文件。
    OpenMacroDocs,
    /// 在終端機執行目前的檔案（用偵測到的執行環境）。
    RunFile,
    /// 設定這個檔案（完整路徑）執行時的命令列參數；空白就是沒有參數。
    SetRunArgs(String, String),
    /// 某個檔案類型自己的 Tab 欄數；`None` 是拿掉個別設定、回到預設的。
    SetLanguageTabWidth(String, Option<u8>),
    /// 這個檔案類型（`None` 是純文字）的自動換行：`Some` 開或關，`None` 移除個別設定。
    SetLanguageWordWrap(Option<String>, Option<bool>),
    SetOutputPane(bool),
    /// 預覽與編輯區同步捲動開或關。
    SetPreviewSync(bool),
    /// 替某個檔案類型指定括號內斷行的風格；`None` 是移除個別設定（用語言本身的預設）。
    SetLanguageWrapStyle(String, Option<syntax::WrapStyle>),
    SetTerminalFontSize(f32),
    SetTerminalMinContrast(f32),
    SetTerminalTitleSpinner(bool),
    SetTerminalShell(String),
    SetTerminalCtrlW(bool),
    SetDefaultTerminalAsk(bool),
    /// 設定編輯區的字型家族；`None` 表示作業系統預設的等寬字型。
    SetFontFamily(Option<String>),
    SetTerminalFontFamily(Option<String>),
    /// 編輯區的顯示選項（空白字元、行號、目前行、自動換行）。
    SetView(settings::ViewOptions),
    /// 狀態列欄號裡，全形字（中日韓文字等）算 1 欄還是 2 欄。
    SetWideCols(u8),
    SetPaneNav(settings::PaneNav),
    /// 介面語言：跟隨系統、中文、英文。
    SetLanguage(feditor_core::i18n::LangChoice),
    CloseTab(usize),
    NextTab,
    PrevTab,
    /// 某個窗格的分頁列上的操作（切換、關閉、改名）。先讓那個窗格取得焦點，再照一般的分頁操作處理。
    PaneTab(panes::PaneId, pane_ops::TabCmd),
    /// 關閉窗格：裡面的分頁一起關閉（有未儲存的文件先問）。
    ClosePane(panes::PaneId),
    /// 開啟或關閉有焦點的窗格的預覽。
    TogglePreview,
    /// 新增一個終端機（用設定裡的預設終端機）。
    NewTerminal,
    /// 新增一個終端機，指定要執行的 shell（程式加參數）。
    NewTerminalWith(String),
    /// 新增一個以系統管理員身分執行的終端機（按住 Ctrl 點「新增終端機」或下拉清單裡的 shell）；
    /// `None` 用設定裡的預設終端機。
    NewTerminalElevated(Option<String>),
    /// 關閉一個預覽窗格。
    ClosePreview(panes::PaneId),
    /// 開啟預覽外掛的資料夾。
    OpenPreviewsDir,
    /// 預覽裡點了指向本機檔案的連結：在編輯器開啟。
    OpenLocalFile(PathBuf),
    /// 開始拖曳一個預覽窗格。
    BeginPreviewDrag(panes::PaneId),
    /// 開始拖尋找面板的標題（換停靠的邊）。
    BeginSearchDrag,
    /// 把預覽窗格（第一個）搬到一般窗格（第二個）的某一側。
    MovePreview(panes::PaneId, panes::PaneId, panes::Side),
    /// 開始拖曳某個窗格的某個分頁。
    BeginTabDrag(panes::PaneId, usize),
    /// 把某個窗格的某個分頁搬到別處（放進另一個窗格，或切出新窗格）。
    MoveTab(panes::PaneId, usize, pane_ops::Target),
    /// 在同一個窗格的分頁列裡調整順序：把第幾個分頁搬到插入位置（0..=分頁數，是搬之前的位置）。
    ReorderTab(panes::PaneId, usize, usize),
    /// 把某個窗格的分頁依標籤名稱排序（第二個值為 true 是降冪）。
    SortTabs(panes::PaneId, bool),
    /// 展開或收起巨集面板。
    ToggleMacroMenu,
    RunMacroEntry(usize),
    EditMacro(usize),
    RenameMacro(usize),
    DeleteMacro(usize),
    /// 開始（或取消）等待使用者按下這支巨集的新快捷鍵。
    CaptureShortcut(usize),
    ToggleRecord,
    /// 把 Tab 換成空白（`to_tabs` 為 false），或把行首縮排的空白換成 Tab。
    ConvertIndent {
        to_tabs: bool,
    },
    /// 排列格式：依語言重排縮排、去行尾空白（JSON 重新排版）。
    Reformat,
    /// 用（前, 後）兩段文字包住每個選取。
    Wrap(String, String),
    /// 開啟「最近開啟」清單裡的檔案（完整路徑）。
    OpenRecent(String),
    /// 清除「最近開啟」清單。
    ClearRecent,
    /// 按 Enter 時依語言自動加深／減淺縮排。
    SetAutoIndent(bool),
    OpenMacroDir,
    /// Ctrl+Shift+F：用資料夾範圍開啟尋找面板（已經是資料夾範圍就關掉）。
    ToggleFolderSearch,
    RunFolderSearch,
    StopFolderSearch,
    PickSearchFolder,
    /// 搜尋範圍：`true` 是資料夾，`false` 是目前文件。
    SetFolderScope(bool),
    /// 開啟（以目前編輯區的選取為範圍）或關閉「只在選取範圍內搜尋」。
    SetFindScope(bool),
    /// 右鍵功能表：剪下、複製、貼上（貼上要等系統送來剪貼簿的內容，下一個畫面才處理）。
    EditorCut,
    EditorCopy,
    EditorPaste,
    /// 右鍵功能表：執行一個編輯指令（見 `editor::commands`）。
    EditorCommand(&'static str),
    /// 右鍵功能表：轉換選取的文字（大小寫、行排序、去掉外層包覆…）。
    EditorTransform(editor_menu::Transform),
    /// 搜尋結果右鍵功能表：把一段文字複製到剪貼簿。
    CopyText(String),
    /// 搜尋結果右鍵功能表：在檔案管理員中顯示這個檔案。
    RevealPath(PathBuf),
    /// 搜尋結果右鍵功能表：把這個檔案從結果中拿掉。
    ExcludeHitFile(PathBuf),
    /// 終端機右鍵功能表：把一段文字開在新的分頁（新文件）。
    OpenTextInTab(String),
    /// 分頁右鍵功能表：關閉窗格裡的一批分頁（保留 `CloseKeep` 指定的），有未儲存的逐一詢問。
    CloseTabs(panes::PaneId, pane_ops::CloseKeep),
    /// 分頁右鍵功能表：複製第幾個分頁的檔案路徑（第三個值為真只複製檔名）。
    CopyTabPath(panes::PaneId, usize, bool),
    /// 分頁右鍵功能表：在檔案管理員中顯示這個分頁的檔案。
    RevealTab(panes::PaneId, usize),
    /// 分頁右鍵功能表：在新的終端機開啟這個分頁的檔案所在的資料夾。
    OpenTerminalAtTab(panes::PaneId, usize),
    /// 把一對自訂的前後文字加進「用文字包住」選單（存在設定檔）。
    AddCustomWrap(String, String),
    /// 從「用文字包住」選單移除第幾個自訂項目。
    RemoveCustomWrap(usize),
    /// 把「用文字包住」選單裡第幾個自訂項目改成這一對。
    UpdateCustomWrap(usize, String, String),
    /// 右鍵功能表：拿掉每個選取外面（或選取本身兩端）的這一對前後文字。
    UnwrapWith(String, String),
    /// 右鍵功能表：開啟尋找面板，範圍限定在目前選取的文字。
    FindInSelection,
    /// 右鍵功能表：搜尋這段文字（選取的文字或游標下的單字）；`folder` 為真是在資料夾中搜尋。
    FindText { text: String, folder: bool },
    /// 右鍵功能表：用系統的方式開游標下的網址。
    OpenWebLink(String),
    /// 資料夾範圍是否包含子資料夾。
    SetRecursive(bool),
    /// 打開搜尋結果的第幾筆。
    GotoHit(usize),
}

/// 背景掃描出來的字型資訊。
struct FontScan {
    /// 系統上所有等寬字型家族的名稱。
    families: Vec<String>,
    /// 作業系統預設的等寬字型家族名稱。
    default_name: Option<String>,
}

/// 這份文件目前生效的語言名稱（見 [`App::doc_lang`]）。
fn document_lang(doc: &Document) -> Option<&'static str> {
    if doc.terminal.is_some() {
        return None;
    }
    let path = doc.path.as_deref();
    let lang = syntax::resolve(doc.lang, path, &doc.buffer).or_else(|| {
        // 沒有副檔名的檔案（`deploy`）：自動模式下看 shebang 判斷是什麼腳本；使用者指定了純文字就不猜
        if doc.lang != syntax::LangChoice::Auto {
            return None;
        }
        let n = doc.buffer.len_chars().min(400);
        if n == 0 {
            None
        } else {
            syntax::detect(&doc.buffer.slice(0..n))
        }
    })?;
    Some(lang.name)
}

/// 設定編輯區（與輸出窗格）使用的等寬字級。
fn apply_font_size(ctx: &egui::Context, size: f32) {
    ctx.all_styles_mut(|style| {
        if let Some(font) = style.text_styles.get_mut(&egui::TextStyle::Monospace) {
            font.size = size;
        }
    });
}

const OPEN: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::O);
const SAVE: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
const SAVE_AS: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    },
    egui::Key::S,
);
const NEW: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::N);
const RERUN: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F5);
const FIND: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F);
const REPLACE: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::H);
const FIND_NEXT: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F3);
const UNDO: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
const REDO: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    },
    egui::Key::Z,
);
const REDO_Y: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Y);
const FIND_PREV: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::F3);
/// 開關預覽。不用 Ctrl+Shift+V：egui 會把它當成貼上。
const TOGGLE_PREVIEW: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    },
    egui::Key::P,
);
const FIND_IN_FILES: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    },
    egui::Key::F,
);
const CLOSE_TAB: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::W);
const NEXT_TAB: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::CTRL, egui::Key::Tab);
const PREV_TAB: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers {
        shift: true,
        ..egui::Modifiers::CTRL
    },
    egui::Key::Tab,
);

struct App {
    /// 有焦點的窗格、它目前作用中分頁的文件與編輯狀態；這個窗格的其他分頁放在 `tabs` 裡（見 `tabs.rs`）。
    doc: Document,
    /// 有焦點的窗格的分頁集。沒有焦點的窗格放在 `layout.others`（見 `pane_ops.rs`）。
    tabs: tabs::TabSet,
    /// 窗格版面（分割視窗）。
    layout: panes::Layout<tabs::TabSet>,
    /// 正在拖曳的分頁。
    tab_drag: Option<pane_ops::TabDrag>,
    /// 換了有焦點的窗格：下一個畫面把鍵盤焦點也移過去。
    pending_editor_focus: bool,
    /// 鍵盤焦點在預覽窗格上（點了預覽窗格）：縮放快捷鍵調的是預覽的字級，不是編輯區的。
    preview_focused: bool,
    /// 預覽窗格有輸入焦點時按下的瀏覽鍵（Home／End／PageUp…），由預覽窗格這一幀換成捲動位置。
    preview_nav: Option<preview_pane::PreviewNav>,
    /// 怎麼顯示系統的選檔交談窗（測試時換掉）。
    file_dialogs: file_dialog::Backend,
    /// 選檔交談窗開著，在背景等結果（Linux）；這段時間介面照常重畫，但不接受操作。
    picking: Option<(file_dialog::Waiting, AfterPick)>,
    /// 巨集跳出對話框、停下來等回答。
    macro_run: Option<MacroRun>,
    /// 預覽窗格（窗格編號 → 狀態）。預覽窗格也是版面裡的葉子，但不在 `layout.others`。
    previews: std::collections::HashMap<panes::PaneId, preview_pane::PreviewPane>,
    /// 按 Ctrl+` 從編輯區跳進終端機之前所在的（窗格, 分頁），繞完一圈之後回到這裡。
    terminal_return: Option<(panes::PaneId, usize)>,
    /// 這台機器上偵測到的 shell（工具列的下拉清單與設定面板用）。
    shells: Vec<terminal::ShellOption>,
    /// 每個 shell 的圖示材質（第一次畫的時候才讀）。
    shell_icons: shell_icons::ShellIcons,
    /// 使用者的預覽外掛（設定資料夾的 `previews/*.js`）。
    preview_plugins: Vec<std::sync::Arc<preview::Plugin>>,
    /// 上一個畫面每個窗格的位置（切預覽時用來判斷放不放得下）。
    pane_rects: Vec<(panes::PaneId, egui::Rect)>,
    last_macro: Option<PathBuf>,
    /// 最近開啟的檔案要不要通知作業系統（Windows 的跳躍清單、macOS 的 Dock）：只有正式啟動才開，測試不會動到真的系統。
    os_recent_enabled: bool,
    /// 「用文字包住選取」自訂欄位的內容（前面、後面；\n 代表換行）。
    /// 最後一個回答的對話框裡，單選項目選了第幾個（錄製的巨集要不要限定檔案類型）。
    modal_choice: usize,
    log: Vec<(LogKind, String)>,
    last_title: String,
    /// 命令列給的路徑（從檔案總管、Finder 的右鍵選單或「開啟檔案」帶進來的）：第一個畫面才開，
    /// 這樣資料夾的「開啟檔案」交談窗出現時主視窗已經在了。
    startup_paths: Vec<PathBuf>,
    /// 別的 FEditor 啟動時轉交過來的路徑（從檔案總管、Finder 的右鍵選單開檔案時，已經開著就不另開新視窗）。
    incoming: Option<std::sync::mpsc::Receiver<single_instance::Request>>,
    /// 命令列 `檔案:行:欄` 指定的位置：檔案開好之後跳過去。
    startup_goto: Vec<cli::Target>,
    /// `feditor install` 的請求：一次只問一個，前一個的對話框關了才輪到下一個。
    pending_installs: std::collections::VecDeque<single_instance::InstallRequest>,
    /// 各類已安裝的檔案（主檔名），依 [`ext_install::Kind::index`]；設定面板打開時、安裝或移除之後重新列出。
    installed_ext: [Vec<String>; ext_install::Kind::ALL.len()],
    /// 每個範例會套用還是略過（「範例」頁用），和 `installed_ext` 一起更新。
    examples: Vec<example_pack::Entry>,
    /// 轉交來的、要等檔案關閉才回覆的請求（還沒開檔的）。
    pending_waits: Vec<wait_files::Waiter>,
    /// 開好了、在等檔案都關閉的請求：全部關了就回覆對方（`feditor --wait`），回覆裡帶結束碼（見 `wait_files`）。
    waiters: Vec<wait_files::Waiter>,
    /// 加入／移除右鍵選單（測試時換成不碰系統的替身）。
    shell_menu_backend: fn(bool, &shell_integration::Labels) -> Result<(), String>,
    /// 在 `~/.local/bin` 加入／移除 `feditor` 指令（測試時換成不碰系統的替身）。
    cli_backend: fn(bool) -> Result<(), String>,
    desktop_backend: fn(bool) -> Result<(), String>,
    /// 區網訊息的監聽（設定開著才有）與它收到的要求。
    lan_server: Option<lan::NetServer>,
    lan_rx: Option<std::sync::mpsc::Receiver<single_instance::Request>>,
    /// 伺服器和畫面共用的狀態（配對碼、這台的名稱、通訊錄有沒有被配對改過）。
    lan_state: Option<std::sync::Arc<lan::ServerState>>,
    /// 區網訊息開著、卻沒辦法監聽時的原因（埠被別的視窗用了…）；在設定面板「區網」頁與輸出面板都會顯示。
    /// 這時**不改設定**（設定檔是所有 FEditor 視窗共用的，這個視窗開不起來不代表別的視窗也不該開）。
    lan_error: Option<String>,
    /// 「新增配對」時查到的、這台可以讓另一台連過來的位址（要執行外部指令，所以只在按下去那一刻查一次）。
    lan_addresses: Vec<String>,
    /// 通訊錄檔案的位置（測試會換成暫存的）與畫面上用的副本。
    lan_book_path: Option<PathBuf>,
    lan_book: lan_machines::Book,
    /// 設定面板「配對到另一台」的輸入欄（位址、配對碼、別名），以及正在改名的那一台（識別碼、新名稱）。
    lan_form: std::cell::RefCell<(String, String, String)>,
    lan_rename: std::cell::RefCell<Option<(String, String)>>,
    /// 背景配對的結果。
    lan_pair_tx: std::sync::mpsc::Sender<Result<lan_machines::Machine, String>>,
    lan_pair_rx: std::sync::mpsc::Receiver<Result<lan_machines::Machine, String>>,
    /// FEditor 是不是系統的預設終端機（啟動時問系統，之後由設定面板的開關更新；不記在設定檔，見 `default_terminal`）。
    default_terminal: bool,
    /// 設成或取消系統的預設終端機（測試時換成不碰系統的替身）。
    default_terminal_backend: fn(bool) -> Result<(), String>,
    /// 開始或停止等系統交程式過來（測試時換成不碰系統的替身）。
    handoff_backend: fn(&mut Self, &egui::Context) -> Result<(), String>,
    /// 等系統把主控台程式交過來（是預設終端機時才有）。
    #[cfg(windows)]
    handoffs: Option<handoff::Listening>,
    /// macOS 會把命令列參數再當成「要開啟的檔案」送一次：這些是要編輯的，不能當成 Finder 雙按而執行。
    #[cfg(target_os = "macos")]
    cli_paths: Vec<PathBuf>,
    /// 在 Finder 雙按、等著問使用者要不要執行的檔案。
    pending_runs: std::collections::VecDeque<PathBuf>,
    /// 在預覽裡點的或系統交過來、等著問使用者要不要連線的 `ssh://` 網址（還沒檢查過）。
    pending_ssh: std::collections::VecDeque<String>,
    /// `feditor --open-terminal`、`feditor -e` 要開的終端機，下一個畫面開。
    pending_terminals: Vec<cli::RunArgs>,
    /// 讓選到的檔案類別預設用 FEditor 開啟（測試時換成不碰系統的替身）。
    assoc_backend:
        fn(&std::collections::BTreeSet<String>, bool) -> Result<file_assoc::Outcome, String>,
    /// 開啟系統的「預設應用程式」頁（測試時換成不開視窗的替身）。
    open_default_apps: fn(),
    /// 自動搜尋的執行環境（Python 的虛擬環境等）：背景搜尋與快取。
    runtime: runtime_env::Resolver,
    /// 專案命令（`cargo run`、`uv run`…）的背景搜尋與快取，見 `project_cmd`。
    project_runtime: project_cmd::Resolver,
    /// 使用者的專案命令規則放在哪裡；`None` 只用內建的（測試不能受這台機器上的檔案影響）。
    project_rules_dir: Option<PathBuf>,
    /// 「執行目前檔案」上次用的終端機（識別編號）；還在就重複使用，不會每次都多開一個。
    run_terminal: Option<u64>,
    allow_close: bool,
    /// 目前顯示中的確認對話框，以及使用者回答之後要接著做的事。
    modal: Option<Pending>,
    /// 關閉視窗（或關閉窗格）時，使用者已經選了「不儲存」的分頁：（窗格, 分頁編號）。
    close_skipped: Vec<(panes::PaneId, usize)>,
    /// 正在問未儲存的文件、問完要關閉的窗格。
    closing_pane: Option<panes::PaneId>,
    find: FindState,
    /// 下一個畫面要把鍵盤焦點放到搜尋框。
    focus_find: bool,
    /// 編輯區的游標、選取與輸入法狀態。
    editor: EditorState,
    settings: Settings,
    /// 背景掃描出來的等寬字型清單；掃描完成前是 `None`。
    font_scan: Arc<Mutex<Option<FontScan>>>,
    /// 設定有尚未寫入磁碟的變更（最後一次變更的時間）。字級會連續變動，所以延遲一下再存。
    settings_dirty_since: Option<Instant>,
    /// Ctrl＋滾輪縮放量的累積值（見 [`zoom_steps`]）。
    zoom_accum: f32,
    /// 設定面板是否展開。
    settings_open: bool,
    /// 輸出面板收合時，因為新的錯誤或巨集輸出而暫時展開。只在這次執行有效，不寫進設定。
    output_peek: bool,
    /// 剛觸發過的巨集快捷鍵的按鍵：接下來幾個影格裡，等於這個鍵的字元事件要丟掉（見 [`drop_key_text`]）。
    swallow_text: Option<(egui::Key, u8)>,
    /// 所有可選的配色（內建加上 `themes` 資料夾裡的自訂配色）。
    schemes: Vec<scheme::Scheme>,
    /// 正在編輯的配色：工作副本，改動立刻預覽，按「儲存」才寫成檔案。
    scheme_edit: Option<scheme::Scheme>,
    /// 設定按鈕在畫面上的位置（面板要貼在它的下方）。
    settings_anchor: Option<egui::Rect>,
    /// 下一次畫設定面板時要切到的那一頁（「查看快捷鍵」鈕設的）；畫面函式只有 `&self`，所以用 `Cell`。
    settings_tab_request: std::cell::Cell<Option<usize>>,
    /// 使用者的巨集清單（來自巨集資料夾）。
    macros: Vec<macro_lib::MacroEntry>,
    /// 「關閉其他分頁」等進行到一半時，還沒處理的分頁編號（都在有焦點的窗格，由小到大排，從最後面一個一個取）。
    closing_tabs: Vec<usize>,
    /// 編輯區右鍵功能表裡自訂的包覆文字。
    menu_text: editor_menu::CustomText,
    /// 巨集面板是否展開，以及巨集按鈕的位置。
    macro_open: bool,
    macro_anchor: Option<egui::Rect>,
    /// 正在等使用者替第幾支巨集按下新的快捷鍵。
    capturing_shortcut: Option<usize>,
    /// 跨檔搜尋。
    folder: folder_search::FolderSearch,
    /// 尋找面板停在視窗的哪一邊、多大。
    dock: search_dock::SearchDock,
    /// 要不要把開啟的分頁記到工作階段檔（測試時關掉，免得寫到使用者的設定資料夾）。
    session_enabled: bool,
    /// 上次檢查外部變更的時間，以及當時視窗有沒有焦點。
    last_disk_check: Instant,
    was_focused: bool,
    /// 監看已開啟檔案所在的資料夾（第一次畫面更新時才建立，測試裡沒有）。
    watcher: Option<watcher::FileWatcher>,
}

impl App {
    fn new(initial: Option<PathBuf>, settings: Settings) -> Self {
        terminal::set_show_title_spinner(settings.terminal_title_spinner);
        // 尋找面板上次的位置、大小與表格分隔比例
        let dock = search_dock::SearchDock::from_settings(&settings);
        let mut folder = folder_search::FolderSearch::default();
        folder.split = settings.search_split;
        let pair_channel = std::sync::mpsc::channel();
        let mut app = Self {
            doc: Document::new(),
            tabs: tabs::TabSet::new(),
            layout: panes::Layout::default(),
            tab_drag: None,
            // 剛啟動：鍵盤焦點要給有焦點的窗格（框線標藍色的那個），不然看起來有焦點卻打不了字
            pending_editor_focus: true,
            preview_focused: false,
            preview_nav: None,
            file_dialogs: Default::default(),
            picking: None,
            macro_run: None,
            previews: Default::default(),
            terminal_return: None,
            shells: terminal::detect_shells(),
            shell_icons: Default::default(),
            preview_plugins: Vec::new(),
            pane_rects: Vec::new(),
            last_macro: None,
            modal_choice: 0,
            os_recent_enabled: false,
            log: Vec::new(),
            last_title: String::new(),
            startup_paths: Vec::new(),
            incoming: None,
            startup_goto: Vec::new(),
            pending_installs: std::collections::VecDeque::new(),
            installed_ext: Default::default(),
            examples: Vec::new(),
            pending_waits: Vec::new(),
            waiters: Vec::new(),
            shell_menu_backend: apply_shell_menu,
            cli_backend: cli_command::apply,
            desktop_backend: desktop_entry::apply,
            lan_server: None,
            lan_rx: None,
            lan_state: None,
            lan_error: None,
            lan_addresses: Vec::new(),
            lan_book_path: lan_machines::Book::default_path(),
            lan_book: lan_machines::Book::default(),
            lan_form: Default::default(),
            lan_rename: Default::default(),
            lan_pair_tx: pair_channel.0,
            lan_pair_rx: pair_channel.1,
            default_terminal: false,
            default_terminal_backend: default_terminal::apply,
            handoff_backend: Self::sync_handoffs_with_system,
            #[cfg(windows)]
            handoffs: None,
            #[cfg(target_os = "macos")]
            cli_paths: Vec::new(),
            pending_runs: Default::default(),
            pending_ssh: Default::default(),
            pending_terminals: Vec::new(),
            assoc_backend: file_assoc::apply,
            open_default_apps: file_assoc::open_default_apps_page,
            runtime: runtime_env::Resolver::default(),
            project_runtime: project_cmd::Resolver::default(),
            project_rules_dir: None,
            run_terminal: None,
            allow_close: false,
            modal: None,
            close_skipped: Vec::new(),
            closing_pane: None,
            find: FindState::default(),
            focus_find: false,
            editor: EditorState::default(),
            settings,
            font_scan: Arc::new(Mutex::new(None)),
            settings_dirty_since: None,
            zoom_accum: 0.0,
            settings_open: false,
            output_peek: false,
            swallow_text: None,
            schemes: scheme::builtins(),
            scheme_edit: None,
            settings_anchor: None,
            settings_tab_request: std::cell::Cell::new(None),
            macros: Vec::new(),
            menu_text: editor_menu::CustomText::default(),
            closing_tabs: Vec::new(),
            macro_open: false,
            macro_anchor: None,
            capturing_shortcut: None,
            folder,
            dock,
            session_enabled: false,
            last_disk_check: Instant::now(),
            was_focused: true,
            watcher: None,
        };
        app.refresh_macros();
        app.refresh_schemes();
        app.refresh_preview_plugins();
        if let Some(path) = initial {
            app.open_path(&path);
        }
        app
    }

    /// 啟動時檢查已安裝的 Agent skill 有沒有比這一版舊；有就跳出訊息窗，可以全部更新或打開設定面板。
    fn check_outdated_skills(&mut self) {
        if self.modal.is_some() {
            return;
        }
        let outdated = agent_skill::outdated();
        if outdated.is_empty() {
            return;
        }
        let list: Vec<String> = outdated
            .iter()
            .map(|&(si, ai)| {
                format!("{} → {}", agent_skill::SKILLS[si].name, agent_skill::AGENTS[ai].name)
            })
            .collect();
        let spec = modal::Spec::new(
            t("Skill 有新版本"),
            tf!(
                "已安裝的 Agent skill 比這一版 FEditor 附的舊：\n{}\n\n要現在更新嗎？",
                list.join("\n")
            ),
        )
        .button(t("全部更新(&U)"), modal::Answer::Yes)
        .button(t("開啟設定(&S)"), modal::Answer::No)
        .button(t("稍後(&L)"), modal::Answer::Cancel);
        self.modal = Some(Pending::new(spec, Then::SkillUpdate));
    }

    fn push(&mut self, kind: LogKind, text: impl Into<String>) {
        // 輸出面板收合時，錯誤與巨集的輸出（console.log）不能讓人錯過：暫時展開
        if matches!(kind, LogKind::Error | LogKind::Output) {
            self.output_peek = true;
        }
        self.log.push((kind, text.into()));
    }

    /// 輸出面板現在是不是展開的（使用者展開了，或是剛有錯誤／巨集輸出而暫時展開）。
    /// 設定裡關掉輸出面板時永遠是收合的，連暫時展開也不會有。
    fn output_expanded(&self) -> bool {
        self.settings.output_pane && (self.settings.show_output || self.output_peek)
    }

    /// 展開／收合輸出面板。暫時展開中按下去就是收合，並一併清掉暫時展開。輸出面板關掉時什麼都不做。
    fn toggle_output(&mut self) {
        if !self.settings.output_pane {
            return;
        }
        let next = !self.output_expanded();
        self.output_peek = false;
        if self.settings.show_output != next {
            self.settings.show_output = next;
            self.mark_settings_dirty();
        }
    }

    // ── 設定 ────────────────────────────────────────────────

    /// 在背景執行緒掃描系統上的等寬字型。要逐一開啟字型檔檢查，家族多時要花幾秒，
    /// 所以不能擋住啟動；掃完會要求重畫，設定面板就會出現清單。
    fn start_font_scan(&self, ctx: egui::Context) {
        let slot = Arc::clone(&self.font_scan);
        std::thread::spawn(move || {
            let scan = FontScan {
                families: fonts::list_monospace_families(),
                default_name: fonts::default_monospace_name(),
            };
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(scan);
            }
            ctx.request_repaint();
        });
    }

    /// 記下「設定有變更、還沒存檔」。字級會隨著拖曳連續變動，所以不是每次都寫磁碟，
    /// 而是停下來一小段時間後才寫（見 `ui()`），關閉視窗時一定會寫。
    /// 尋找面板的位置、大小與兩個表格的分隔比例有變就記進設定（儲存有延遲合併，拖曳中不會一直寫檔）。
    fn sync_search_dock_settings(&mut self) {
        let (dock, split) = (&self.dock, self.folder.split);
        let s = &mut self.settings;
        let far = |a: f32, b: f32| (a - b).abs() > 0.5;
        let split_changed = match (s.search_split, split) {
            (Some(a), Some(b)) => (a - b).abs() > 0.002,
            (a, b) => a != b,
        };
        if s.search_dock_edge != dock.edge
            || far(s.search_dock_width, dock.width)
            || far(s.search_dock_height, dock.height)
            || split_changed
        {
            s.search_dock_edge = dock.edge;
            s.search_dock_width = dock.width;
            s.search_dock_height = dock.height;
            s.search_split = split;
            self.mark_settings_dirty();
        }
    }

    fn mark_settings_dirty(&mut self) {
        self.settings_dirty_since = Some(Instant::now());
    }

    /// 把尚未存檔的設定寫入磁碟。
    fn flush_settings(&mut self) {
        if self.settings_dirty_since.take().is_some() {
            if let Err(e) = self.settings.save() {
                self.push(LogKind::Warn, tf!("無法儲存設定：{e}", e = e));
            }
        }
    }

    // ── 尋找與取代 ──────────────────────────────────────────

    /// 整份文字被換掉（新文件、開檔、重新載入）：游標與搜尋狀態都要重來。
    fn text_replaced(&mut self) {
        self.find.invalidate();
        self.find.scope = None;
        // 錄製中換了文件：錄製不中斷
        let recording = self.editor.recording.take();
        self.editor = EditorState::default();
        self.editor.recording = recording;
    }

    /// 編輯區目前的選取範圍（位元組）。
    fn editor_selection(&self) -> Range<usize> {
        let buf = &self.doc.buffer;
        let range = self.editor.sel.range();
        buf.char_to_byte(range.start.min(buf.len_chars()))
            ..buf.char_to_byte(range.end.min(buf.len_chars()))
    }

    /// 把編輯區的選取設成 `chars`（字元範圍），並讓畫面捲到那裡。
    fn select_chars(&mut self, chars: Range<usize>) {
        let buf = &mut self.doc.buffer;
        self.editor.set_caret(buf, chars.start, false);
        self.editor.set_caret(buf, chars.end, true);
        // 由搜尋的「捲到可見處」負責捲動（置中），不要再追著游標捲
        self.editor.scroll_to_caret = false;
    }

    /// 搜尋後把找到的那一筆選起來，這樣接著打字就是取代它。
    fn select_found(&mut self) {
        if let Some(chars) = self.find.current_chars.clone() {
            self.select_chars(chars);
        }
    }

    /// 搜尋的起點：向前找從選取的尾端算起，向後找從選取的開頭算起。
    fn search_anchor(&mut self, backward: bool) -> usize {
        let sel = self.editor_selection();
        if backward {
            return sel.start;
        }
        // 目前選的正好是一個空比對：要多跳過一個字元，否則會一直停在原地
        if sel.is_empty() && self.find.current.as_ref() == Some(&sel) {
            return self.doc.text()[sel.end..]
                .chars()
                .next()
                .map_or(sel.end, |c| sel.end + c.len_utf8());
        }
        sel.end
    }

    fn find_step(&mut self, backward: bool) {
        if self.find.query.is_empty() {
            self.folder.open = true;
            self.focus_find = true;
            return;
        }
        let from = self.search_anchor(backward);
        let App { doc, find, .. } = self;
        find.find(doc.text(), from, backward);
        self.select_found();
    }

    /// F3／Shift+F3：資料夾範圍時在結果表格裡走到上一筆或下一筆，否則在目前文件裡找。
    fn find_next_or_hit(&mut self, backward: bool) {
        if self.folder.open && self.folder.folder {
            if let Some(i) = self.folder.step(backward) {
                self.goto_hit(i);
                // 開檔不要把輸入焦點搶去給編輯區：在搜尋框連按 Enter 要能一路走下去
                self.pending_editor_focus = false;
            }
        } else {
            self.find_step(backward);
        }
    }

    /// 搜尋字串或選項改變：從目前選取的起點重新找，這樣邊打字邊縮小時不會跳走。
    fn find_changed(&mut self) {
        let from = self.editor_selection().start;
        let App { doc, find, .. } = self;
        find.find(doc.text(), from, false);
        self.select_found();
    }

    /// 打開尋找面板。`folder` 指定搜尋範圍（`None` 表示面板已經開著就維持原範圍，剛打開則是目前文件）；
    /// `replace` 為 true 時一併展開取代欄。
    fn open_search(&mut self, ctx: &egui::Context, folder: Option<bool>, replace: bool) {
        // 在編輯區按快捷鍵時，若選取了一小段單行文字，就帶入搜尋框
        let editor_focused = ctx.memory(|m| m.has_focus(editor_id(self.layout.focus)));
        let picked = editor_focused
            .then(|| self.editor.selected_text(&self.doc.buffer))
            .flatten()
            .filter(|s| !s.is_empty() && !s.contains('\n') && s.chars().count() <= 200);

        let scope = folder.unwrap_or(self.folder.open && self.folder.folder);
        if scope != self.folder.folder {
            self.folder.folder = scope;
            self.folder.clear();
        }
        self.folder.open = true;
        if scope {
            self.sync_search_dir();
        }
        if replace {
            self.find.show_replace = true;
        }
        self.focus_find = true;
        self.folder.table_focus = false;
        if let Some(q) = picked {
            self.find.query = q;
            if !scope {
                self.find_changed();
            }
        }
        ctx.request_repaint();
    }

    /// 選取離開了命中的那一筆（使用者點了別的地方）：命中的底色就拿掉，不留在畫面上。
    fn drop_stale_highlight(&mut self) {
        if let Some(h) = &self.find.current_chars {
            if self.editor.sel.range() != *h {
                self.find.current_chars = None;
                self.find.reveal = false;
            }
        }
    }

    /// 結果出齊之後，表格先捲到「目前畫面上」的那一筆：編輯區選取的那一筆，沒有就是游標所在行或之後
    /// 第一個命中（資料夾範圍只看目前這個檔案的結果），不要停在第一列。每次搜尋只做一次。
    fn anchor_results(&mut self) {
        if self.folder.anchored || self.folder.is_running() || self.folder.hits.is_empty() {
            return;
        }
        self.folder.anchored = true;
        self.sync_table_selection();
        if let Some(i) = self.folder.selected {
            self.folder.scroll_to = Some((i, true));
            return;
        }
        let buf = &self.doc.buffer;
        let caret = buf.line_of_char(self.editor.sel.head.min(buf.len_chars()));
        let mut target = None;
        for (i, h) in self.folder.hits.iter().enumerate() {
            if !self.folder.text_scope && !same_file(self.doc.path.as_deref(), &h.path) {
                continue;
            }
            target = Some(i);
            if h.line >= caret {
                break;
            }
        }
        match target {
            Some(i) => {
                // 資料夾範圍：游標不在命中上時，把目前檔案裡最近的那一筆選起來、捲到可見處
                // （焦點留在搜尋面板，不搶去給編輯區）
                if self.folder.folder {
                    self.goto_hit(i);
                    self.pending_editor_focus = false;
                }
                self.folder.scroll_to = Some((i, true));
            }
            // 資料夾範圍而且目前的檔案沒有命中：直接開啟第一筆（焦點留在搜尋面板，不搶去給編輯區）
            None if self.folder.folder => {
                self.goto_hit(0);
                self.pending_editor_focus = false;
                self.folder.scroll_to = Some((0, true));
            }
            None => {}
        }
    }

    /// 重新搜尋或換搜尋範圍之前：取消目前命中的反白（編輯區的標示，以及停在那一筆上的選取）。
    fn clear_hit_highlight(&mut self) {
        if let Some(hit) = self.find.current_chars.clone() {
            if self.editor.sel.range() == hit {
                let head = self.editor.sel.head;
                self.editor.set_caret(&mut self.doc.buffer, head, false);
            }
        }
        self.find.invalidate();
    }

    /// 資料夾範圍的預設資料夾：作用中分頁的檔案所在的資料夾（沒有檔案就用目前的工作資料夾）。
    fn default_search_dir(&self) -> String {
        self.doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.to_owned())
            .or_else(|| std::env::current_dir().ok())
            .map(|d| d.display().to_string())
            .unwrap_or_default()
    }

    /// 使用者沒有自己指定資料夾時，搜尋的資料夾跟著作用中的分頁走。
    fn sync_search_dir(&mut self) {
        if !self.folder.dir_custom || self.folder.dir.trim().is_empty() {
            self.folder.dir_custom = false;
            let dir = self.default_search_dir();
            if self.folder.dir != dir {
                self.folder.dir = dir;
            }
        }
    }

    /// 目前文件範圍：搜尋條件或文件內容變了就重搜（搜尋在背景執行緒，結果一邊找一邊出現）；
    /// 並讓表格選取的那一列跟著編輯區選取的那一筆走。
    fn refresh_doc_search(&mut self, ctx: &egui::Context) {
        if !self.folder.open || self.folder.folder {
            return;
        }
        if self.doc.terminal.is_some() || self.find.query.is_empty() {
            if self.folder.stamp.is_some() || !self.folder.hits.is_empty() {
                self.folder.clear();
            }
            return;
        }
        let opts = self.find.opts;
        let want = folder_search::Stamp {
            query: self.find.query.clone(),
            options: (opts.case_sensitive, opts.whole_word, opts.regex),
            path: self.doc.path.clone(),
            revision: self.doc.buffer.revision(),
            len: self.doc.buffer.len_bytes(),
            scope: self.find.scope.clone(),
        };
        let current = self.folder.stamp.clone();
        if current.as_ref() != Some(&want) {
            // 很大的文件：只在搜尋條件改了的時候重搜，打字時不要每個字都掃一遍
            let only_text_changed = current.as_ref().is_some_and(|s| {
                s.query == want.query
                    && s.options == want.options
                    && s.path == want.path
                    && s.scope == want.scope
            });
            if only_text_changed && want.len > find::STATS_MAX_BYTES {
                self.folder.stamp = Some(want);
            } else {
                let label = self.doc.name();
                let path = self.doc.path.clone().unwrap_or_default();
                let text = self.doc.text().to_owned();
                let within = want.scope.as_ref().map(|s| {
                    let buf = &self.doc.buffer;
                    buf.char_to_byte(s.start.min(buf.len_chars()))
                        ..buf.char_to_byte(s.end.min(buf.len_chars()))
                });
                self.folder
                    .start_text(ctx, &label, path, text, &want.query, opts, within);
                self.folder.stamp = Some(want);
            }
        }
    }

    /// 表格選取的那一列跟著編輯區選取的那一筆走。目前文件範圍：選取離開命中就沒有選取的列；
    /// 資料夾範圍：只認目前這個檔案的結果，而且選取離開命中時保留原本的列（鍵盤移動才不會失去位置）。
    fn sync_table_selection(&mut self) {
        if self.folder.hits.is_empty() || self.folder.is_running() {
            return;
        }
        let sel = self.editor.sel.range();
        let buf = &self.doc.buffer;
        let found = if sel.is_empty() || sel.end > buf.len_chars() {
            None
        } else {
            let line = buf.line_of_char(sel.start);
            let start = buf.line_start(line);
            let doc_path = self.doc.path.as_deref();
            let text_scope = self.folder.text_scope;
            self.folder.hits.iter().position(|h| {
                h.line == line
                    && start + h.range.start == sel.start
                    && start + h.range.end == sel.end
                    && (text_scope || same_file(doc_path, &h.path))
            })
        };
        if found.is_some() || self.folder.text_scope {
            self.folder.selected = found;
        }
    }

    fn close_find(&mut self, ctx: &egui::Context) {
        self.folder.stop();
        self.folder.open = false;
        // 找到的那一筆已經是選取狀態；把鍵盤焦點帶回編輯區，方便直接打字取代
        ctx.memory_mut(|m| m.request_focus(editor_id(self.layout.focus)));
    }

    /// 「取代這一筆」：資料夾範圍時取代表格裡選取的那一筆（開啟那個檔案、在分頁裡取代，可以復原）。
    fn replace_one_action(&mut self) {
        if !self.folder.folder {
            self.replace_one();
            return;
        }
        let Some(i) = self.folder.selected else {
            self.folder.status = t("請先在結果表格裡選取要取代的那一筆").to_owned();
            return;
        };
        let Some(path) = self.folder.hits.get(i).map(|h| h.path.clone()) else {
            return;
        };
        self.goto_hit(i);
        if self.doc.path.as_deref() != Some(path.as_path()) {
            return; // 檔案打不開（原因已經記在輸出面板）
        }
        self.replace_one();
        // 只重搜這個檔案，換掉它在表格裡的那幾列，並接著走到下一筆
        let text = self.doc.text().to_owned();
        let (query, opts) = (self.find.query.clone(), self.find.opts);
        self.folder.refresh_file(&path, &text, &query, opts);
        if let Some(next) = self.folder.selected {
            self.goto_hit(next);
        }
    }

    /// 「全部取代」：資料夾範圍時先問過再做（磁碟上的檔案無法復原）。
    fn replace_all_action(&mut self) {
        if !self.folder.folder {
            self.replace_all();
            return;
        }
        if self.find.searcher().is_err() {
            self.folder.status = t("請輸入要搜尋的文字").to_owned();
            return;
        }
        if self.folder.is_running() {
            self.folder.status = t("搜尋還沒結束，請等結果出齊再全部取代").to_owned();
            return;
        }
        if self.folder.truncated {
            self.folder.status = t("結果太多、只列出了一部分，請縮小範圍後再全部取代").to_owned();
            return;
        }
        let paths = self.folder.distinct_paths();
        if paths.is_empty() {
            self.push(LogKind::Info, t("沒有可取代的內容"));
            return;
        }
        let open = paths
            .iter()
            .filter(|p| self.find_open_path(p).is_some())
            .count();
        let spec = modal::Spec::new(
            t("全部取代"),
            tf!(
                "要把 {count} 個檔案裡符合「{query}」的文字全部換成「{repl}」嗎？\n\n其中 {open} 個已經開在分頁裡，會改在分頁內進行（可以復原，尚未存檔）；其餘 {rest} 個會直接寫入磁碟，無法復原。",
                count = paths.len(),
                query = self.find.query,
                repl = self.find.replacement,
                open = open,
                rest = paths.len() - open
            ),
        )
        .button(t("全部取代(&R)"), modal::Answer::Yes)
        .button(t("取消(&C)"), modal::Answer::Cancel);
        self.modal = Some(Pending::new(spec, Then::ReplaceInFolder));
    }

    /// 在結果裡的每個檔案做全部取代：開在分頁裡的改分頁內容，其他的直接改磁碟上的檔案；做完重新搜尋。
    fn replace_in_folder(&mut self) {
        let Ok(searcher) = self.find.searcher() else {
            return;
        };
        let replacement = self.find.replacement.clone();
        let (query, opts) = (self.find.query.clone(), self.find.opts);
        let (mut files, mut total) = (0usize, 0usize);
        for path in self.folder.distinct_paths() {
            // 換完之後這個檔案現在的內容：用來更新表格裡它的那幾列（開在分頁裡的看分頁，其他的看磁碟）
            let now = if self.find_open_path(&path).is_some() {
                self.open_path(&path);
                if self.doc.path.as_deref() != Some(path.as_path()) {
                    continue;
                }
                let App { doc, find, .. } = self;
                if let Ok(n) = find.replace_all(&mut doc.buffer) {
                    if n > 0 {
                        doc.sync();
                        files += 1;
                        total += n;
                    }
                }
                Some(self.doc.text().to_owned())
            } else {
                match feditor_core::grep::replace_in_file(&path, &searcher, &replacement) {
                    Ok(n) => {
                        if n > 0 {
                            files += 1;
                            total += n;
                        }
                        feditor_core::fileio::read_file(&path)
                            .ok()
                            .map(|(_, d)| d.text)
                    }
                    Err(e) => {
                        self.push(LogKind::Warn, tf!("無法取代「{}」：{}", path.display(), e));
                        None
                    }
                }
            };
            if let Some(text) = now {
                self.folder.refresh_file(&path, &text, &query, opts);
            }
        }
        self.push(
            LogKind::Info,
            tf!(
                "已在 {files} 個檔案取代 {total} 筆",
                files = files,
                total = total
            ),
        );
        self.folder.status = tf!(
            "已在 {files} 個檔案取代 {total} 筆",
            files = files,
            total = total
        );
    }

    fn replace_one(&mut self) {
        let selection = self.editor_selection();
        let App {
            doc, find, editor, ..
        } = self;
        if let Some(replaced) = find.replace_current(&mut doc.buffer, selection) {
            doc.sync();
            editor.set_caret(&mut doc.buffer, replaced.end, false);
        }
        self.select_found();
    }

    fn replace_all(&mut self) {
        let App { doc, find, .. } = self;
        match find.replace_all(&mut doc.buffer) {
            Ok(0) => self.push(LogKind::Info, t("沒有可取代的內容")),
            Ok(n) => {
                self.doc.sync();
                // 整份文字都換過了，原本的選取範圍已經沒有意義：收成游標
                let head = self.editor.sel.head;
                self.editor.set_caret(&mut self.doc.buffer, head, false);
                self.push(LogKind::Info, tf!("已取代 {n} 筆", n = n));
            }
            // 搜尋字串是空的或規則有誤：交給搜尋流程去顯示錯誤
            Err(_) => self.find_changed(),
        }
    }
    // ── 檔案 ────────────────────────────────────────────────

    /// 對作用中的文件顯示「要儲存嗎？」對話框；答案由 [`App::resolve_modal`] 處理。
    fn ask_save(&mut self, then: Then, before: &str) {
        self.ask_save_with(then, before, false);
    }

    /// 顯示一個只有「知道了」的告知對話框。
    fn show_notice(&mut self, title: &str, message: String) {
        let spec = modal::Spec::new(title, message).button(t("知道了(&O)"), modal::Answer::Yes);
        self.modal = Some(Pending::new(spec, Then::Notice));
    }

    /// 同 [`App::ask_save`]；`discard_all` 時多一個「全部不儲存」鈕（關閉視窗而且還有別的文件也沒存）。
    fn ask_save_with(&mut self, then: Then, before: &str, discard_all: bool) {
        let spec = modal::Spec::new(
            t("尚未儲存"),
            tf!(
                "「{}」有尚未儲存的修改。要在{}之前儲存嗎？",
                self.doc.name(),
                before
            ),
        )
        .button(t("儲存(&S)"), modal::Answer::Yes)
        .button(t("不儲存(&N)"), modal::Answer::No);
        let spec = if discard_all {
            spec.button(t("全部不儲存(&A)"), modal::Answer::NoToAll)
        } else {
            spec
        };
        self.modal = Some(Pending::new(
            spec.button(t("取消(&C)"), modal::Answer::Cancel),
            then,
        ));
    }

    /// 錄製結束：請使用者為巨集命名（預設名稱不與現有的重複）。`text`／`error` 用在輸入有誤、重新詢問時。
    fn ask_recording_name(&mut self, source: String, text: Option<String>, error: Option<String>) {
        let text = text.unwrap_or_else(|| self.unused_macro_name());
        let mut spec = modal::Spec::new(t("儲存錄好的巨集"), t("為這支巨集取個名字："))
            .button(t("儲存(&S)"), modal::Answer::Yes)
            .button(t("放棄(&D)"), modal::Answer::No)
            .no_dismiss(); // Esc 或點到外面不關閉，免得錄好的東西一不小心就丟了
        // 目前的檔案有語言時，可以把巨集限定在這一種檔案；輸入有誤重新詢問時，保留使用者剛才的選擇
        let mut input = modal::Input::new(text);
        if let Some(lang) = self.doc_lang() {
            let selected = if error.is_some() {
                self.modal_choice
            } else {
                0
            };
            input = input.with_choices(
                vec![t("所有檔案").to_owned(), tf!("只有 {} 檔案", lang)],
                selected,
            );
        }
        spec.error = error;
        self.modal = Some(Pending::new(spec, Then::SaveRecording(source)).with_input(input));
    }

    /// 錄好的巨集要限定的檔案類型：對話框選了「只有 X 檔案」就是目前檔案的語言，否則是空的（所有檔案）。
    fn recording_langs(&self) -> Vec<String> {
        if self.modal_choice == 1 {
            self.doc_lang()
                .map(|l| vec![l.to_owned()])
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    }

    /// 把第 `i` 支巨集適用的檔案類型設成 `langs`（空的是所有檔案）：改寫檔頭的 `@lang`。
    /// 快捷鍵會和別支適用範圍重疊的巨集衝突時不改，說明原因。
    fn set_macro_langs(&mut self, i: usize, langs: Vec<String>) {
        let Some(entry) = self.macros.get(i).cloned() else {
            return;
        };
        if let Some(sc) = entry.shortcut.as_ref() {
            let same = |a: &egui::KeyboardShortcut| {
                a.logical_key == sc.logical_key && a.modifiers == sc.modifiers
            };
            if let Some(other) = self.macros.iter().enumerate().find(|(j, m)| {
                *j != i
                    && m.shortcut.as_ref().is_some_and(same)
                    && macro_lib::scopes_overlap(&langs, &m.langs)
            }) {
                let message = tf!(
                    "「{}」也用了 {}，適用範圍重疊；請先換掉其中一個的快捷鍵",
                    other.1.name,
                    macro_lib::format_shortcut(sc)
                );
                self.push(LogKind::Warn, message);
                return;
            }
        }
        let result = std::fs::read_to_string(&entry.path)
            .and_then(|src| std::fs::write(&entry.path, macro_lib::set_header_langs(&src, &langs)));
        match result {
            Ok(()) => {
                let scope = if langs.is_empty() {
                    t("所有檔案").to_owned()
                } else {
                    langs.join(", ")
                };
                self.push(
                    LogKind::Info,
                    tf!("巨集「{}」的適用範圍設為：{}", entry.name, scope),
                );
            }
            Err(e) => self.push(
                LogKind::Error,
                tf!("無法更新 {}：{}", entry.path.display(), e),
            ),
        }
        self.refresh_macros();
    }

    /// 巨集「適用的檔案類型」下拉清單的內容：「所有檔案」加上目前支援的每一種語言（可以多選）；
    /// 勾選或取消就回傳新的類型清單。巨集檔頭寫了清單裡沒有的名稱（例如自訂語言檔被刪了）時，照樣列在最前面讓使用者取消。
    fn macro_types_menu(ui: &mut egui::Ui, i: usize, current: &[String]) -> Option<Action> {
        let mut action = None;
        if ui
            .selectable_label(current.is_empty(), t("所有檔案"))
            .clicked()
        {
            action = Some(Action::SetMacroLangs(i, Vec::new()));
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(280.0)
            .show(ui, |ui| {
                for name in macro_type_names(current) {
                    let mut checked = current.iter().any(|c| c.eq_ignore_ascii_case(&name));
                    if ui.checkbox(&mut checked, name.as_str()).changed() {
                        action = Some(Action::SetMacroLangs(
                            i,
                            toggled_langs(current, &name, checked),
                        ));
                    }
                }
            });
        action
    }

    /// 「錄製的巨集」、「錄製的巨集 2」…：第一個還沒被用掉的顯示名稱。
    fn unused_macro_name(&self) -> String {
        let taken = |n: &str| self.macros.iter().any(|m| m.name == n);
        let base = t("錄製的巨集");
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|n| !taken(n))
            .expect("名稱一定找得到")
    }

    fn ask_rename_macro(&mut self, i: usize, text: Option<String>, error: Option<String>) {
        let Some(entry) = self.macros.get(i) else {
            return;
        };
        let text = text.unwrap_or_else(|| entry.name.clone());
        let mut spec = modal::Spec::new(t("重新命名巨集"), tf!("「{}」的新名稱：", entry.name))
            .button(t("重新命名(&R)"), modal::Answer::Yes)
            .button(t("取消(&C)"), modal::Answer::Cancel);
        spec.error = error;
        self.modal =
            Some(Pending::new(spec, Then::RenameMacro(i)).with_input(modal::Input::new(text)));
    }

    /// 雙按分頁：沒有檔案的文件走「另存新檔」，有檔案的就問新檔名（只改檔名，留在同一個資料夾）。
    fn start_rename_tab(&mut self, i: usize, ctx: &egui::Context) {
        if i >= self.tabs.len() {
            return;
        }
        self.switch_tab(i);
        if self.doc.terminal.is_some() {
            self.ask_rename_terminal(None);
        } else if self.doc.path.is_none() {
            self.save_as(AfterSave::SaveSession, ctx);
        } else {
            self.ask_rename_file(None, None);
        }
    }

    /// 雙按終端機分頁：問新名字（留空就改回預設的「終端機 N」）。
    fn ask_rename_terminal(&mut self, text: Option<String>) {
        let Some(terminal) = self.doc.terminal.as_ref() else {
            return;
        };
        // 預填的是自己取的名字（沒有就是預設名稱），不能帶上資料夾，不然存下去就變成自訂名字了
        let old = terminal
            .custom_name()
            .map_or_else(|| terminal.default_title(), str::to_owned);
        let number = terminal.number();
        let text = text.unwrap_or_else(|| old.clone());
        let len = text.chars().count();
        let spec = modal::Spec::new(
            t("重新命名終端機"),
            tf!(
                "「{old}」的新名稱（留空就改回預設的「終端機 {n}」）：",
                old = old,
                n = number
            ),
        )
        .button(t("重新命名(&R)"), modal::Answer::Yes)
        .button(t("取消(&C)"), modal::Answer::Cancel);
        self.modal = Some(
            Pending::new(spec, Then::RenameTerminal)
                .with_input(modal::Input::new(text).select(0..len)),
        );
    }

    fn ask_rename_file(&mut self, text: Option<String>, error: Option<String>) {
        let old = self.doc.name();
        let text = text.unwrap_or_else(|| old.clone());
        // 一開始只選主檔名，改名時副檔名不會被蓋掉
        let stem = match text.rfind('.') {
            Some(p) if p > 0 => text[..p].chars().count(),
            _ => text.chars().count(),
        };
        let mut spec = modal::Spec::new(
            t("重新命名檔案"),
            tf!("「{old}」的新檔名（檔案留在同一個資料夾）：", old = old),
        )
        .button(t("重新命名(&R)"), modal::Answer::Yes)
        .button(t("取消(&C)"), modal::Answer::Cancel);
        spec.error = error;
        self.modal = Some(
            Pending::new(spec, Then::RenameFile)
                .with_input(modal::Input::new(text).select(0..stem)),
        );
    }

    /// 把作用中文件的檔案改名。別的分頁已經開著同名檔案時拒絕，免得兩個分頁指到同一個檔案。
    fn rename_active_file(&mut self, name: &str) -> Result<(), String> {
        let old = self.doc.path.clone().ok_or(t("這份文件還沒有存成檔案"))?;
        document::validate_file_name(name)?;
        let target = old.with_file_name(name);
        if target != old {
            if let Some(other) = self.find_open_path(&target) {
                if other != (self.layout.focus, self.tabs.active()) {
                    return Err(tf!("另一個分頁已經開著「{name}」", name = name));
                }
            }
        }
        let renamed = self.doc.rename_file(name)?;
        if renamed != old {
            self.push(LogKind::Info, tf!("已將檔案重新命名為 {name}", name = name));
            self.find.invalidate();
            self.save_session();
        }
        Ok(())
    }

    /// 錄好的巨集以 `name` 為名存進巨集庫。
    fn save_recording(&mut self, source: &str, name: &str, langs: &[String]) {
        let Some(dir) = macro_lib::macros_dir() else {
            self.push(LogKind::Error, t("找不到設定資料夾，無法儲存錄好的巨集"));
            return;
        };
        match macro_lib::save_named(&dir, name, source, langs) {
            Ok(path) => {
                self.last_macro = Some(path);
                self.refresh_macros();
                self.push(
                    LogKind::Info,
                    tf!("已儲存錄好的巨集「{name}」；按 F5 重新執行，或到巨集面板重新命名、設快捷鍵、編輯", name = name),
                );
            }
            Err(e) => self.push(LogKind::Error, tf!("無法儲存錄好的巨集：{e}", e = e)),
        }
    }

    /// 使用者回答了確認對話框：接著做原本被擋住的事。`text` 是對話框文字框裡最後的內容。
    fn resolve_modal(
        &mut self,
        then: Then,
        answer: modal::Answer,
        text: Option<String>,
        ctx: &egui::Context,
    ) {
        use modal::Answer::{No, Yes};
        let typed = text
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        // 巨集相關的對話框關掉之後，鍵盤焦點回到編輯區（錄完巨集接著打字）
        if matches!(
            then,
            Then::SaveRecording(_) | Then::RenameMacro(_) | Then::DeleteMacro(_)
        ) {
            self.pending_editor_focus = true;
        }
        match then {
            Then::Notice => {}
            Then::SkillUpdate => match answer {
                Yes => self.skill_update_all(),
                No => {
                    self.settings_open = true;
                    self.refresh_installed();
                    self.settings_tab_request.set(Some(SKILL_TAB));
                }
                _ => {}
            },
            Then::InstallExtension(job) => self.finish_install(*job, answer, ctx),
            Then::RunFile(path) => match answer {
                Yes => self.run_file_in_terminal(&path),
                modal::Answer::Always => {
                    self.settings.default_terminal_ask = false;
                    self.mark_settings_dirty();
                    self.run_file_in_terminal(&path);
                }
                No => self.open_path(&path),
                _ => {}
            },
            Then::ConnectSsh(target) => {
                if answer == Yes {
                    self.connect_ssh(&target);
                }
            }
            Then::MacroDialog => {
                let answer = match answer {
                    Yes => Some(true),
                    No => Some(false),
                    _ => None,
                };
                if let Some(run) = self.macro_run.take() {
                    run.running.answer(answer);
                    self.continue_macro(run.running, run.doc);
                }
            }
            Then::ReplaceInFolder => {
                if answer == Yes {
                    self.replace_in_folder();
                }
            }
            Then::SaveRecording(source) => match answer {
                Yes if typed.is_empty() => {
                    self.ask_recording_name(
                        source,
                        Some(String::new()),
                        Some(t("名稱不能是空的").to_owned()),
                    );
                }
                Yes => {
                    // 選了「只有 X 檔案」：寫進 @lang，之後只在這種檔案上適用
                    let langs = self.recording_langs();
                    self.save_recording(&source, &typed, &langs);
                }
                _ => self.push(LogKind::Info, t("已放棄錄好的巨集")),
            },
            Then::RenameMacro(i) => {
                if answer == Yes {
                    if typed.is_empty() {
                        self.ask_rename_macro(
                            i,
                            Some(String::new()),
                            Some(t("名稱不能是空的").to_owned()),
                        );
                    } else if let Some(entry) = self.macros.get(i).cloned() {
                        match macro_lib::rename(&entry.path, &typed) {
                            Ok(()) => {
                                self.refresh_macros();
                                self.push(
                                    LogKind::Info,
                                    tf!("已將巨集「{}」重新命名為「{}」", entry.name, typed),
                                );
                            }
                            Err(e) => {
                                self.push(LogKind::Error, tf!("無法重新命名巨集：{e}", e = e))
                            }
                        }
                    }
                }
            }
            Then::SaveSchemeAs => {
                if answer == Yes {
                    let result = match scheme::themes_dir() {
                        Some(dir) => self.save_scheme_as(&dir, &typed),
                        None => Err(t("找不到設定資料夾，無法儲存配色").to_owned()),
                    };
                    if let Err(e) = result {
                        self.ask_scheme_name(Some(typed), Some(e));
                    } else {
                        self.apply_schemes(ctx);
                    }
                }
            }
            Then::RenameTerminal => {
                if answer == Yes {
                    if let Some(terminal) = self.doc.terminal.as_mut() {
                        terminal.set_custom_name(&typed);
                    }
                    self.save_session(); // 名字也要記進工作階段
                }
            }
            Then::RenameFile => {
                if answer == Yes {
                    if let Err(e) = self.rename_active_file(&typed) {
                        self.ask_rename_file(Some(typed), Some(e));
                    }
                }
            }
            Then::CloseTab => match answer {
                Yes => self.save_then(AfterSave::CloseTab, ctx),
                No => {
                    self.close_active_tab();
                    self.next_tab_close();
                }
                // 取消：後面還沒處理的分頁也都不關了
                _ => self.closing_tabs.clear(),
            },
            Then::CloseRunningTerminal => {
                // 取消時鍵盤焦點要回到終端機（關閉時由換分頁處理）
                self.pending_editor_focus = true;
                if answer == Yes {
                    self.close_active_tab();
                    self.next_tab_close();
                } else {
                    self.closing_tabs.clear();
                }
            }
            Then::ClosePane => {
                match answer {
                    // 儲存／不儲存：這一份處理完了，把它的分頁關掉（最後一個分頁關掉時窗格也跟著關）
                    Yes => return self.save_then(AfterSave::ClosePane, ctx),
                    No => self.close_active_tab(),
                    // 全部不儲存：剩下的也都不問了，直接關
                    modal::Answer::NoToAll => return self.finish_close_pane(),
                    _ => return self.cancel_close_pane(), // 取消：窗格留著
                }
                self.next_pane_close_prompt();
            }
            Then::CloseWindow => {
                match answer {
                    Yes => return self.save_then(AfterSave::CloseWindow, ctx),
                    No => self
                        .close_skipped
                        .push((self.layout.focus, self.tabs.active())),
                    // 全部不儲存：剩下的也都不問了，直接關
                    modal::Answer::NoToAll => return self.close_now(ctx),
                    _ => return, // 取消：不關了
                }
                self.next_close_prompt(ctx);
            }
            Then::Reload(enc) => {
                if answer == Yes {
                    self.do_reload(enc);
                }
            }
            Then::DeleteMacro(i) => {
                if answer == Yes {
                    self.do_delete_macro(i);
                }
            }
            // 檔案被別的程式改了，而且自己也有修改：「是」重新載入，其他一律保留自己的
            Then::External => self.handle_external_change(|_| answer == Yes),
        }
    }

    /// 關閉視窗：依序問每個有未儲存修改的分頁；都處理完了才真的關。
    fn next_close_prompt(&mut self, ctx: &egui::Context) {
        let next = self
            .all_dirty()
            .into_iter()
            .find(|k| !self.close_skipped.contains(k));
        match next {
            Some((pane, i)) => {
                // 除了這一份，還有別的還沒問過的：多給一個「全部不儲存」
                let remaining = self
                    .all_dirty()
                    .into_iter()
                    .filter(|k| !self.close_skipped.contains(k))
                    .count();
                self.focus_pane(pane);
                self.switch_tab(i);
                self.ask_save_with(Then::CloseWindow, t("關閉"), remaining > 1);
            }
            None => self.close_now(ctx),
        }
    }

    /// 真的關閉視窗（不再詢問）。
    fn close_now(&mut self, ctx: &egui::Context) {
        self.close_skipped.clear();
        self.allow_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// 目前這份文件能不能「在終端機執行」、用哪份規則找執行環境：不是終端機分頁、已經存成檔案、
    /// 而且是 Python，或是能判斷出直譯器的 shell 腳本（見 [`runtime_env::rule_for_file`]）。
    fn run_rule(&self) -> Option<&'static runtime_env::Rule> {
        let lang = self.run_lang()?;
        runtime_env::rule_for_file(
            lang,
            self.doc.path.as_deref()?,
            &self.doc.buffer.line_text(0),
        )
    }

    /// 目前這份文件的語言名稱（語法上色的語言）：不是終端機分頁、已經存成檔案才有。
    fn run_lang(&self) -> Option<&'static str> {
        self.doc.path.as_ref()?;
        self.doc_lang()
    }

    /// 作用中文件目前生效的語言名稱（狀態列「語言」顯示的那個）：終端機分頁、純文字、認不出來的是 `None`。
    /// 沒存檔的文件也有（看內容猜）。巨集的適用範圍（`@lang`）比對的就是它。
    fn doc_lang(&self) -> Option<&'static str> {
        document_lang(&self.doc)
    }

    /// 這份文件的專案命令（`cargo run`、`uv run`…）：語言有提供者才找；第一次問會在背景搜尋，回傳 `None`。
    fn project_commands(
        &self,
        ctx: &egui::Context,
    ) -> Option<std::sync::Arc<project_cmd::ProjectResolved>> {
        let lang = self.run_lang().filter(|l| self.project_runtime.supports(l))?;
        self.project_runtime
            .get(ctx, lang, self.doc.path.as_deref()?)
    }

    /// 重讀使用者的專案命令規則（設定資料夾下的 `project-commands`）；內建的規則一直都在。壞掉的檔案略過並提示。
    fn load_project_rules(&mut self) {
        let Some(dir) = self.project_rules_dir.as_deref() else {
            return;
        };
        let (rules, messages) = project_rules::Rules::load(Some(dir));
        self.project_runtime.set_rules(rules);
        for m in messages {
            self.push(LogKind::Warn, m);
        }
    }

    /// 能不能「在終端機執行」目前的檔案：有直譯器規則（Python、shell 腳本），或找到了能執行的專案命令（Rust 的 Cargo 專案…）。
    fn can_run(&self, ctx: &egui::Context) -> bool {
        self.run_rule().is_some()
            || self
                .project_commands(ctx)
                .is_some_and(|p| !p.commands.is_empty())
    }

    /// 在終端機執行目前的檔案：有未儲存的修改先存檔。用什麼執行見 [`project_cmd::active`]：
    /// 手動選的專案命令、狀態列上選定（或自動找到）的直譯器、最後才是第一個專案命令。
    fn run_current_file(&mut self, ctx: &egui::Context) {
        let rule = self.run_rule();
        let lang = self.run_lang().filter(|l| self.project_runtime.supports(l));
        let Some(path) = self
            .doc
            .path
            .clone()
            .filter(|_| rule.is_some() || lang.is_some())
        else {
            let message = if self.doc.path.is_none() {
                t("請先儲存檔案再執行")
            } else {
                t(
                    "這個檔案不能在終端機執行：支援 Python、有 shebang 或副檔名明確的 shell 腳本（.sh、.zsh、.ps1、.bat…），以及有專案設定檔的專案（Rust、Python、JavaScript…）",
                )
            };
            self.push(LogKind::Info, message.to_owned());
            return;
        };
        if self.doc.dirty && !self.save() {
            return; // 存檔失敗或取消：不要執行舊的內容
        }
        let Some(dir) = path.parent() else { return };
        let root = runtime_env::project_root(dir).display().to_string();
        let manual = rule.and_then(|r| {
            self.settings
                .runtime_choices
                .get(&runtime_env::choice_key(r, &root))
                .cloned()
        });
        let manual_command = lang.and_then(|l| {
            self.settings
                .runtime_choices
                .get(&project_cmd::command_choice_key(l, &root))
                .cloned()
        });
        let interpreters = rule.map(|r| self.runtime.get(ctx, r, dir));
        let project = if lang.is_some() {
            self.project_commands(ctx)
        } else {
            None
        };
        if interpreters.as_ref().is_some_and(Option::is_none)
            || (lang.is_some() && project.is_none())
        {
            self.push(
                LogKind::Info,
                t("正在搜尋執行環境，請稍後再按一次").to_owned(),
            );
            return;
        }
        let interpreters = interpreters.flatten();
        let extra = self
            .settings
            .run_args
            .get(&path.display().to_string())
            .cloned()
            .unwrap_or_default();
        match project_cmd::active(
            manual_command.as_deref(),
            manual.as_deref(),
            interpreters.as_deref(),
            project.as_deref(),
        ) {
            project_cmd::Active::Command(command) => {
                let command = command.clone();
                self.run_project_command(&command, &path, &extra);
            }
            project_cmd::Active::Interpreter(item) => {
                let candidate = item.candidate.clone();
                self.run_in_terminal(
                    &candidate.program.to_string_lossy(),
                    &candidate.args,
                    &path,
                    &extra,
                );
            }
            project_cmd::Active::None => {
                // 有命令但沒有一個可以自動用（npm 的腳本）：請使用者先選
                if project.as_ref().is_some_and(|p| !p.commands.is_empty()) {
                    self.push(
                        LogKind::Info,
                        t("請先在狀態列的執行環境清單選一個專案命令，再按執行").to_owned(),
                    );
                    return;
                }
                let notice = project.as_ref().and_then(|p| p.notices.first());
                match (rule, notice) {
                    (_, Some(notice)) => self.push(LogKind::Warn, notice_text(notice)),
                    (Some(rule), None) => {
                        self.push(LogKind::Warn, tf!("找不到可以執行 {} 的直譯器", rule.label))
                    }
                    (None, None) => self.push(
                        LogKind::Warn,
                        tf!("找不到可以執行 {} 檔案的專案設定", lang.unwrap_or_default()),
                    ),
                }
            }
        }
    }

    /// 套用「預設開啟」的設定（總開關 `on`、類別 `groups`）。成功才記進設定；失敗就維持原樣並顯示錯誤。
    /// 有些副檔名沒辦法由程式設成預設（Windows：使用者已經自己選過），會提示使用者到系統設定確認。
    fn update_file_assoc(&mut self, on: bool, groups: std::collections::BTreeSet<String>) {
        let was_on = self.settings.file_assoc;
        match (self.assoc_backend)(&groups, on) {
            Ok(outcome) => {
                self.settings.file_assoc = on;
                self.settings.file_assoc_groups = groups;
                self.mark_settings_dirty();
                if on && !outcome.blocked.is_empty() {
                    let hint = if cfg!(windows) {
                        t(
                            "請到「設定 → 應用程式 → 預設應用程式」，找到 FEditor，把這些副檔名改成 FEditor。",
                        )
                    } else {
                        t(
                            "macOS 需要用打包好的 FEditor.app（放在「應用程式」資料夾）才能設定；請確認後再試一次。",
                        )
                    };
                    self.show_notice(
                        t("有些檔案要請你自己確認"),
                        tf!("下面這些副檔名沒辦法由 FEditor 直接設成預設程式（你已經在系統裡自己選過，系統不允許程式改掉）：\n\n{}\n\n{}", outcome.blocked.join(" "), hint),
                    );
                    if !was_on {
                        // 剛打開這個功能：順手開啟系統的預設應用程式頁，直接停在 FEditor（只有 Windows 有這一頁）
                        (self.open_default_apps)();
                    }
                }
            }
            Err(e) => self.push(LogKind::Error, tf!("無法更新檔案關聯：{}", e)),
        }
    }

    /// 是系統的預設終端機時開始等系統交程式過來，不是就停掉（只有 Windows 需要）。
    fn sync_handoffs(&mut self, ctx: &egui::Context) -> Result<(), String> {
        (self.handoff_backend)(self, ctx)
    }

    #[cfg(windows)]
    fn sync_handoffs_with_system(&mut self, ctx: &egui::Context) -> Result<(), String> {
        if !self.default_terminal {
            self.adopt_waiting_programs(ctx); // 已經收下的不能丟掉，不然那個程式會被關掉
            self.handoffs = None;
        } else if self.handoffs.is_none() {
            let ctx = ctx.clone();
            self.handoffs = Some(handoff::Listening::start(move || ctx.request_repaint())?);
        }
        Ok(())
    }

    #[cfg(not(windows))]
    fn sync_handoffs_with_system(&mut self, _: &egui::Context) -> Result<(), String> {
        Ok(())
    }

    /// 把系統交過來、還沒處理的程式各開一個分頁；有沒有收到。
    #[cfg(windows)]
    fn adopt_waiting_programs(&mut self, ctx: &egui::Context) -> bool {
        let mut any = false;
        while let Some(handoff) = self.handoffs.as_ref().and_then(handoff::Listening::take) {
            self.adopt_program(ctx, handoff);
            any = true;
        }
        any
    }

    /// 設成系統的預設終端機，或還原。登記成功但沒辦法接收程式時要取消登記，
    /// 不然之後每個主控台程式都得等 FEditor 接手失敗，才退回系統自己的視窗。
    fn set_default_terminal(&mut self, on: bool, ctx: &egui::Context) -> Result<(), String> {
        (self.default_terminal_backend)(on)?;
        self.default_terminal = on;
        self.sync_handoffs(ctx).inspect_err(|_| {
            if on && (self.default_terminal_backend)(false).is_ok() {
                self.default_terminal = false;
            }
        })
    }

    /// 在 Finder 雙按了可以執行的檔案（FEditor 是預設終端機時）：問要執行還是編輯，一次問一個。
    /// 預設要問：Finder 的「打開方式 → FEditor」送來的事件和雙按完全一樣，而 FEditor 本來是編輯器，
    /// 想看內容的人不該因此把程式跑起來。使用者選了「一律執行」（或在設定取消「執行前先詢問」）就直接執行，
    /// 要編輯時改用「開啟檔案」或 `feditor 檔案`。
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    fn ask_next_run(&mut self) {
        if !self.settings.default_terminal_ask {
            while let Some(path) = self.pending_runs.pop_front() {
                self.run_file_in_terminal(&path);
            }
            return;
        }
        if self.modal.is_some() {
            return;
        }
        let Some(path) = self.pending_runs.pop_front() else {
            return;
        };
        let spec = modal::Spec::new(t("要在終端機執行這個檔案嗎？"), path.display().to_string())
            .button(t("執行(&R)"), modal::Answer::Yes)
            .button(t("一律執行，不再詢問(&A)"), modal::Answer::Always)
            .button(t("編輯(&E)"), modal::Answer::No)
            .button(t("取消(&C)"), modal::Answer::Cancel);
        self.modal = Some(Pending::new(spec, Then::RunFile(path)));
    }

    /// 排進等著問的 `ssh://` 網址；同一個已經在等就不重複排。
    fn queue_ssh(&mut self, urls: Vec<String>) {
        for url in urls {
            if !self.pending_ssh.contains(&url) {
                self.pending_ssh.push_back(url);
            }
        }
    }

    /// 點了 `ssh://` 連結（在預覽裡，或 macOS 上 FEditor 是預設終端機時）：問過才連線，一次問一個。
    /// 網頁也能送來這種網址，預覽的文件也不一定是自己寫的，所以和執行檔案不同，**一律要問**，
    /// 不受「執行前先詢問」影響；格式不對的只說明，不連線。
    fn ask_next_ssh(&mut self) {
        if self.modal.is_some() {
            return;
        }
        let Some(url) = self.pending_ssh.pop_front() else {
            return;
        };
        let Some(target) = ssh_url::Target::parse(&url) else {
            // 內容不可信：控制字元不顯示，太長就截斷
            let shown: String = url.chars().filter(|c| !c.is_control()).take(200).collect();
            self.show_notice(
                t("無法開啟這個 ssh 網址"),
                tf!("網址的格式不對，或含有不允許的字元，所以沒有連線：\n{}", shown),
            );
            return;
        };
        // 分行列出：寫成「使用者@主機」的話，`trusted.com@evil.com` 會讓人看錯主機
        let mut message = tf!("主機：{}", target.host);
        if let Some(user) = &target.user {
            message.push_str(&format!("\n{}", tf!("使用者：{}", user)));
        }
        if let Some(port) = target.port {
            message.push_str(&format!("\n{}", tf!("連接埠：{}", port)));
        }
        message.push_str("\n\n");
        message.push_str(t("連結可能來自別人寫的文件、網頁或其他程式，請確認是你認得的主機。"));
        let spec = modal::Spec::new(t("要用 SSH 連線嗎？"), message)
            .button(t("連線(&N)"), modal::Answer::Yes)
            .button(t("取消(&C)"), modal::Answer::Cancel);
        self.modal = Some(Pending::new(spec, Then::ConnectSsh(target)));
    }

    /// 設定裡有開「預設開啟」時，啟動時再套用一次（程式搬了位置也會跟上）。
    fn sync_file_assoc(&mut self) {
        if self.settings.file_assoc
            && let Err(e) = (self.assoc_backend)(&self.settings.file_assoc_groups, true)
        {
            self.push(LogKind::Warn, tf!("無法更新檔案關聯：{}", e));
        }
    }

    /// 設定裡有開 feditor 指令時，把它更新成目前的執行檔位置（程式搬了位置也會跟上）。
    fn sync_cli_command(&mut self) {
        if self.settings.cli_command
            && let Err(e) = (self.cli_backend)(true)
        {
            self.push(LogKind::Warn, tf!("無法更新 feditor 指令：{}", e));
        }
    }

    /// 這台在區網訊息裡的名稱：設定裡有就用，沒有就是主機名稱。
    fn lan_my_name(&self) -> String {
        if self.settings.lan_name.is_empty() {
            lan::default_machine_name()
        } else {
            self.settings.lan_name.clone()
        }
    }

    /// 重讀通訊錄（畫面上顯示的那份）。
    fn lan_reload_book(&mut self) {
        if let Some(path) = &self.lan_book_path {
            self.lan_book = lan_machines::Book::load_from(path);
        }
    }

    /// 讓區網訊息的監聽和設定一致：開著就監聽（通訊錄沒有這台的識別碼先產生一個），關了或埠改了就停掉重來。
    /// 開不起來（埠被另一個視窗佔用…）時**不改設定**：設定檔是所有 FEditor 視窗共用的，這個視窗開不起來，
    /// 不該連累別的視窗；只記下原因（`lan_error`），顯示在輸出面板與設定面板的「區網」頁。
    fn sync_lan(&mut self, ctx: &egui::Context) {
        let port_changed = self
            .lan_server
            .as_ref()
            .is_some_and(|s| s.port() != self.settings.lan_port);
        if !self.settings.lan_enabled || port_changed {
            self.lan_server = None;
            self.lan_rx = None;
            self.lan_state = None;
        }
        if !self.settings.lan_enabled {
            self.lan_error = None;
            return;
        }
        if self.lan_server.is_some() {
            return;
        }
        let Some(path) = self.lan_book_path.clone() else {
            self.lan_fail(t("找不到使用者設定目錄，區網訊息沒辦法開啟").to_owned());
            return;
        };
        // 識別碼：第一次用的時候產生，存進通訊錄
        let mut book = lan_machines::Book::load_from(&path);
        if book.self_id.is_empty() {
            book.self_id = lan_machines::new_id();
            if let Err(e) = book.save_to(&path) {
                self.lan_fail(e);
                return;
            }
        }
        self.lan_book = book;
        let state = lan::ServerState::new(path, self.lan_my_name());
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = ctx.clone();
        match lan::listen(
            self.settings.lan_port,
            state.clone(),
            tx,
            std::sync::Arc::new(move || wake.request_repaint()),
        ) {
            Ok(server) => {
                self.lan_server = Some(server);
                self.lan_rx = Some(rx);
                self.lan_state = Some(state);
                self.lan_error = None;
            }
            Err(e) if e.in_use => self.lan_fail(tf!(
                "埠 {} 已經被別的程式使用（常常是另一個 FEditor 視窗），這個視窗沒有在接收區網訊息。把那個視窗關掉再按「重試」，或改用別的埠",
                self.settings.lan_port
            )),
            Err(e) => self.lan_fail(e.message),
        }
    }

    /// 區網訊息開不起來：記下原因、輸出面板顯示警告；設定不動。
    fn lan_fail(&mut self, message: String) {
        self.push(LogKind::Warn, message.clone());
        self.lan_error = Some(message);
    }

    /// 設定裡有開桌面整合時，把 .desktop 更新成目前的執行檔位置（程式搬了位置也會跟上）。
    fn sync_desktop_entry(&mut self) {
        if self.settings.desktop_entry
            && let Err(e) = (self.desktop_backend)(true)
        {
            self.push(LogKind::Warn, tf!("無法更新桌面整合：{}", e));
        }
    }

    /// 設定裡有開右鍵選單時，把它更新成目前的執行檔位置與介面語言（程式搬了位置、換了語言都會跟上）。
    fn sync_shell_menu(&mut self) {
        if self.settings.shell_menu
            && let Err(e) = (self.shell_menu_backend)(true, &shell_menu_labels())
        {
            self.push(
                LogKind::Warn,
                tf!("無法更新{}的右鍵選單：{}", file_manager_name(), e),
            );
        }
    }

    /// 依作用中那份文件的檔案類型，設好 Tab 欄寬與「用空白取代 Tab」（見 `feditor_core::motion::tab_width`）。
    fn apply_tab_settings(&self) {
        let language = if self.doc.terminal.is_some() {
            None
        } else {
            syntax::resolve(self.doc.lang, self.doc.path.as_deref(), &self.doc.buffer)
                .map(|l| l.name)
        };
        feditor_core::motion::set_tab_width(self.settings.tab_width_for(language));
        feditor_core::motion::set_tab_uses_spaces(self.settings.tab_spaces);
        feditor_core::motion::set_auto_indent(self.settings.auto_indent);
        let view = self.settings.view;
        feditor_core::motion::set_wrap_margin(view.ruler.then_some(view.ruler_column as usize));
    }

    /// 作用中的是空白、沒存過、沒改過的文件：開新檔案時直接用掉它，不要多出一個空分頁。
    fn is_pristine(&self) -> bool {
        self.doc.terminal.is_none()
            && self.doc.path.is_none()
            && !self.doc.dirty
            && self.doc.buffer.is_empty()
    }

    /// 幫還沒有檔案的文件編序號（「未命名 1」「未命名 2」…）：每份取開著的未命名文件裡最小的空號，
    /// 存成檔案的文件讓出號碼。要在每個畫面和分頁變動時呼叫（很便宜）。
    fn number_untitled_docs(&mut self) {
        let mut docs: Vec<&mut Document> = vec![&mut self.doc];
        docs.extend(self.tabs.docs_mut(true)); // 有焦點的窗格：作用中那格是占位，真的內容是 self.doc
        for set in self.layout.others.values_mut() {
            docs.extend(set.docs_mut(false));
        }
        let mut used = std::collections::HashSet::new();
        for doc in docs.iter_mut() {
            if !doc.is_untitled() {
                doc.untitled_number = 0; // 已經有檔案或是終端機：號碼讓出來
            } else if doc.untitled_number > 0 {
                used.insert(doc.untitled_number);
            }
        }
        let mut next = 1;
        for doc in docs
            .iter_mut()
            .filter(|d| d.is_untitled() && d.untitled_number == 0)
        {
            while used.contains(&next) {
                next += 1;
            }
            doc.untitled_number = next;
            used.insert(next);
        }
    }

    /// 分頁換了：搜尋結果屬於上一個分頁，作廢。
    fn tab_changed(&mut self) {
        self.number_untitled_docs();
        // 換了分頁（切換、新增、開啟、關閉都算）：鍵盤焦點回到編輯區，可以直接打字
        self.pending_editor_focus = true;
        self.find.invalidate();
        self.find.scope = None; // 選取範圍屬於原本的那份文件
        self.find.reveal = false;
        self.save_session();
    }

    // ── 工作階段與外部變更 ──────────────────────────────────

    fn save_session(&self) {
        if self.session_enabled {
            self.session_all().save();
        }
    }

    /// 把上次開著的檔案開回來（游標也放回原位）。
    fn restore_session(&mut self) {
        self.restore_from(&session::Session::load());
    }

    fn restore_from(&mut self, session: &session::Session) {
        // 有存窗格版面：整個版面還原（已經不存在的檔案略過）
        if self.restore_session_layout(session) {
            return;
        }
        // 沒有版面（舊版的工作階段）或只有一個窗格：全部開在目前的窗格
        let focus = session
            .panes
            .iter()
            .find(|p| p.id == session.focus)
            .or(session.panes.first());
        let mut active_tab = None;
        for pane in &session.panes {
            for (i, (path, caret)) in pane.files.iter().enumerate() {
                if !path.exists() {
                    continue;
                }
                self.open_path(path);
                let n = self.doc.buffer.len_chars();
                self.editor.sel = editor::model::Selection::collapsed((*caret).min(n));
                self.editor.scroll_to_caret = true;
                if focus.is_some_and(|f| std::ptr::eq(f, pane)) && i == pane.active {
                    active_tab = Some(self.tabs.active());
                }
            }
        }
        if let Some(i) = active_tab {
            self.switch_tab(i);
        }
    }
    /// 作用中的檔案被別的程式改了：沒有未儲存的修改就直接重新載入；有的話問使用者
    /// （`ask` 收到檔名，回傳 `true` 表示要重新載入、捨棄自己的修改）。
    fn handle_external_change(&mut self, ask: impl FnOnce(&str) -> bool) {
        if !self.doc.changed_on_disk() {
            return;
        }
        let name = self.doc.name();
        if self.doc.dirty && !ask(&name) {
            // 使用者要保留自己的版本：記下磁碟版本，不要每秒都再問一次
            self.doc.accept_disk_version();
            self.push(
                LogKind::Warn,
                tf!(
                    "{name} 已被其他程式修改，目前保留編輯器裡的版本",
                    name = name
                ),
            );
            return;
        }
        let sel = self.editor.sel;
        match self.doc.reload_with(self.doc.format.encoding) {
            Ok(warnings) => {
                self.find.invalidate();
                self.editor.sel = sel;
                self.editor.extra.clear();
                self.editor.clamp(&self.doc.buffer);
                self.push(
                    LogKind::Info,
                    tf!("{name} 已被其他程式修改，已自動重新載入", name = name),
                );
                for w in warnings {
                    self.push(LogKind::Warn, w);
                }
            }
            Err(e) => {
                self.doc.accept_disk_version();
                self.push(
                    LogKind::Error,
                    tf!("無法重新載入 {name}：{e}", name = name, e = e),
                );
            }
        }
    }

    /// 所有窗格裡所有有檔案的分頁，檔案的路徑。
    fn open_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self
            .tabs
            .session_entries(Some((&self.doc, &self.editor)))
            .into_iter()
            .map(|(p, ..)| p)
            .collect();
        for set in self.layout.others.values() {
            paths.extend(set.session_entries(None).into_iter().map(|(p, ..)| p));
        }
        paths
    }

    /// 讓監看的資料夾跟著開著的檔案走，並回傳有沒有（穩定下來的）檔案系統事件。
    fn watch_files(&mut self, ctx: &egui::Context) -> bool {
        let paths = self.open_paths();
        let w = self
            .watcher
            .get_or_insert_with(|| watcher::FileWatcher::new(ctx.clone()));
        w.sync(watcher::watch_dirs(paths.iter().map(PathBuf::as_path)));
        let changed = w.take_changes();
        if w.pending() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        changed
    }

    /// 沒有顯示在畫面上的分頁（其他窗格、同窗格的其他分頁）：檔案被刪了就標記；被改了，沒有未儲存的修改就直接重新載入，
    /// 有的話標記起來，切換到那個分頁時再問（見 [App::check_external_changes]）。
    fn check_background_docs(&mut self) {
        let mut logs: Vec<(LogKind, String)> = Vec::new();
        let tabs = self.tabs.background_mut(true);
        let others = self
            .layout
            .others
            .values_mut()
            .flat_map(|s| s.background_mut(false));
        for tab in tabs.chain(others) {
            watcher::refresh_background_tab(tab, &mut logs);
        }
        for (kind, msg) in logs {
            self.push(kind, msg);
        }
    }

    fn check_external_changes(&mut self) {
        if self.doc.poll_disk() == document::DiskChange::Gone {
            let name = self.doc.name();
            self.push(
                LogKind::Warn,
                tf!(
                    "{name} 已被刪除或移走，分頁裡的內容仍然保留；存檔會重新建立這個檔案",
                    name = name
                ),
            );
        }
        if self.is_asking() {
            return;
        }
        if self.doc.dirty && self.doc.changed_on_disk() {
            let spec = modal::Spec::new(
                t("檔案已被修改"),
                tf!(
                    "「{}」已被其他程式修改，而且你在編輯器裡也有尚未儲存的修改。要重新載入嗎？（會捨棄你的修改）",
                    self.doc.name()
                ),
            )
            .button(t("重新載入(&R)"), modal::Answer::Yes)
            .button(t("保留我的版本(&K)"), modal::Answer::No);
            self.modal = Some(Pending::new(spec, Then::External));
        } else {
            // 沒有未儲存的修改：直接重新載入，不會詢問
            self.handle_external_change(|_| false);
        }
    }

    /// 新增一份空白文件（開在新分頁）。已經有空白的未命名分頁也照開：每份有自己的序號（「未命名 2」），
    /// 要多開幾份由使用者決定。（開檔案時才會重用作用中的空白分頁，見 [`App::open_path`]。）
    fn new_document(&mut self) {
        self.tabs
            .push(&mut self.doc, &mut self.editor, Document::new());
        self.tab_changed();
    }

    fn switch_tab(&mut self, i: usize) {
        if self.tabs.switch(&mut self.doc, &mut self.editor, i) {
            self.tab_changed();
            self.check_external_changes();
        }
    }

    /// 關閉分頁；有未儲存的修改時先切過去詢問。
    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.switch_tab(i);
        if self.doc.dirty {
            self.ask_save(Then::CloseTab, t("關閉分頁"));
        } else if self
            .doc
            .terminal
            .as_ref()
            .is_some_and(|t| t.has_running_program())
        {
            // 終端機裡有程式在跑（shell 本身不算）：關掉會連它一起結束，先確認
            let spec = modal::Spec::new(
                t("關閉終端機"),
                t("這個終端機裡還有程式正在執行，關閉分頁會讓它一起結束。要關閉嗎？"),
            )
            .button(t("關閉終端機(&T)"), modal::Answer::Yes)
            .button(t("取消(&C)"), modal::Answer::Cancel);
            self.modal = Some(Pending::new(spec, Then::CloseRunningTerminal));
        } else {
            self.close_active_tab();
        }
    }

    fn close_active_tab(&mut self) {
        // 有多個窗格時，窗格裡最後一個分頁關掉就連窗格一起關（不留空白文件）
        if self.tabs.len() == 1 && self.tab_pane_count() > 1 {
            self.remove_focused_pane();
            return;
        }
        let i = self.tabs.active();
        self.tabs.close(&mut self.doc, &mut self.editor, i);
        self.tab_changed();
    }

    /// 關閉窗格 `pane` 裡 `keep` 以外的分頁：有未儲存的修改、或終端機裡還有程式在跑，就逐一詢問；
    /// 中途按「取消」，已經關掉的不會回來，還沒處理的留著。
    fn close_tabs_except(&mut self, pane: panes::PaneId, keep: pane_ops::CloseKeep) {
        if self.is_asking() || self.set_ref(pane).is_none() {
            return;
        }
        self.focus_pane(pane);
        self.closing_tabs = (0..self.tabs.len()).filter(|&i| !keep.keeps(i)).collect();
        self.next_tab_close();
    }

    /// 接著關下一個等著關的分頁（由後往前關，前面的編號才不會因為關掉後面的而位移）。
    /// 碰到要詢問的就停下來，等回答之後由 [`App::resolve_modal`] 再接著呼叫。
    fn next_tab_close(&mut self) {
        while let Some(i) = self.closing_tabs.pop() {
            self.close_tab(i);
            if self.modal.is_some() {
                return;
            }
        }
    }

    /// 在檔案管理員中顯示檔案（Windows 與 macOS 會選取它，其他系統開它所在的資料夾）。
    fn reveal_in_file_manager(&mut self, path: &std::path::Path) {
        let mut command;
        if cfg!(windows) {
            command = std::process::Command::new("explorer");
            command.arg(format!("/select,{}", path.display()));
        } else if cfg!(target_os = "macos") {
            command = std::process::Command::new("open");
            command.arg("-R").arg(path);
        } else {
            command = std::process::Command::new("xdg-open");
            command.arg(path.parent().unwrap_or(path));
        }
        if let Err(e) = command.spawn() {
            self.push(LogKind::Error, tf!("無法開啟 {}：{}", path.display(), e));
        }
    }

    /// 檔案交談窗預設要開的資料夾：目前檔案所在的資料夾；終端機分頁用它目前的工作資料夾。
    /// 還沒存檔的文件、或資料夾已經不存在時回傳 `None`，由系統決定。
    fn dialog_dir(&self) -> Option<PathBuf> {
        let dir = match (&self.doc.terminal, &self.doc.path) {
            (Some(term), _) => term.cwd()?,
            (None, Some(path)) => path.parent()?.to_path_buf(),
            (None, None) => return None,
        };
        dir.is_dir().then_some(dir)
    }

    fn open(&mut self, ctx: &egui::Context) {
        let request = file_dialog::Request {
            title: t("開啟檔案").to_owned(),
            dir: self.dialog_dir(),
            kind: file_dialog::Kind::OpenFiles,
        };
        self.pick_paths(request, AfterPick::Open(Vec::new()), ctx);
    }

    /// 顯示系統的選檔交談窗，選好（或取消）之後做 `then`。Linux 在背景等，這裡會立刻返回，
    /// 結果由 [`App::poll_picking`] 接手；其他系統等到選好才返回。
    fn pick_paths(&mut self, request: file_dialog::Request, then: AfterPick, ctx: &egui::Context) {
        let file_dialog::Backend { run, background } = self.file_dialogs;
        if background {
            let waiting = file_dialog::Waiting::start(run, request, ctx.clone());
            self.picking = Some((waiting, then));
        } else {
            let paths = run(request);
            self.paths_picked(then, paths, ctx);
        }
    }

    /// 背景的選檔交談窗有結果了就接著處理。每個畫面呼叫一次。
    fn poll_picking(&mut self, ctx: &egui::Context) {
        // 有對話框在等回答時先不處理，免得把它蓋掉
        if self.modal.is_none()
            && let Some(paths) = self.picking.as_ref().and_then(|(w, _)| w.poll())
            && let Some((_, then)) = self.picking.take()
        {
            self.paths_picked(then, paths, ctx);
        }
    }

    /// 在選檔交談窗選好了；`paths` 是空的表示使用者取消。
    fn paths_picked(&mut self, then: AfterPick, paths: Vec<PathBuf>, ctx: &egui::Context) {
        match then {
            AfterPick::Open(folders) => {
                self.pending_editor_focus = true;
                for path in paths {
                    self.open_path_recent(&path);
                }
                self.pick_in_folders(folders, ctx);
            }
            AfterPick::SaveAs { doc, after } => {
                self.pending_editor_focus = true;
                let saved = paths.first().is_some_and(|path| self.save_as_to(&doc, path));
                self.after_save(after, saved, ctx);
            }
            AfterPick::RunMacro => {
                self.pending_editor_focus = true;
                if let Some(path) = paths.into_iter().next() {
                    self.run_macro_file(path);
                }
            }
            AfterPick::SearchFolder => {
                if let Some(dir) = paths.first() {
                    self.folder.dir = dir.display().to_string();
                    self.folder.dir_custom = true;
                }
            }
            AfterPick::Skill { skill, install } => {
                if let Some(dir) = paths.into_iter().next() {
                    self.skill_install_to(skill, dir.display().to_string(), dir, install);
                }
            }
        }
    }

    /// 有對話框或系統的選檔交談窗在等回答：這時不要開檔案、換分頁或再問別的。
    fn is_asking(&self) -> bool {
        self.modal.is_some() || self.picking.is_some() || self.macro_run.is_some()
    }

    /// 記下剛開啟（或另存）的檔案：移到「最近開啟」的最前面，並通知作業系統（跳躍清單、Dock）。
    fn remember_recent(&mut self, path: &std::path::Path) {
        let Some(text) = recent::push(&mut self.settings.recent_files, path) else {
            return;
        };
        self.mark_settings_dirty();
        if self.os_recent_enabled {
            recent_os::update(
                &self.settings.recent_files,
                Some(std::path::Path::new(&text)),
            );
        }
    }

    /// 從「最近開啟」拿掉一個檔案（開不了的）。
    fn forget_recent(&mut self, path: &str) {
        recent::remove(&mut self.settings.recent_files, path);
        self.mark_settings_dirty();
        if self.os_recent_enabled {
            recent_os::update(&self.settings.recent_files, None);
        }
    }

    /// 清除「最近開啟」。
    fn clear_recent(&mut self) {
        if self.settings.recent_files.is_empty() {
            return;
        }
        self.settings.recent_files.clear();
        self.mark_settings_dirty();
        if self.os_recent_enabled {
            recent_os::clear();
        }
        self.push(LogKind::Info, t("已清除最近開啟的檔案"));
    }

    /// 程式啟動時把清單同步給作業系統（上次的清單、或換了版本之後執行檔的位置變了）。
    fn sync_recent_os(&self) {
        if self.os_recent_enabled && !self.settings.recent_files.is_empty() {
            recent_os::update(&self.settings.recent_files, None);
        }
    }

    /// 使用者要開的檔案（選檔交談窗、拖進視窗、檔案總管轉交、跳躍清單、Dock）：開起來，成功就記進「最近開啟」。
    /// 還原上次的分頁、搜尋結果、巨集編輯這些不是使用者「開檔案」的動作，不走這裡，所以不會把清單搞亂。
    fn open_path_recent(&mut self, path: &std::path::Path) {
        self.open_path(path);
        if self.find_open_path(path).is_some() {
            self.remember_recent(path);
        }
    }

    /// 開啟指定路徑：已經開著就切過去，否則開在新分頁（作用中是空白文件時直接用它）。
    fn open_path(&mut self, path: &std::path::Path) {
        if let Some((pane, i)) = self.find_open_path(path) {
            self.focus_pane(pane);
            self.switch_tab(i);
            self.push(
                LogKind::Info,
                tf!("{} 已經開啟，切換到該分頁", self.doc.name()),
            );
            return;
        }
        match Document::open(path) {
            Ok((doc, warnings)) => {
                if self.is_pristine() {
                    self.doc = doc;
                    self.text_replaced();
                    // 直接用掉空白文件、沒有換分頁：也要把鍵盤焦點移進編輯區（不然焦點還在剛才點的「開啟」鈕上）
                    self.pending_editor_focus = true;
                } else {
                    self.tabs.push(&mut self.doc, &mut self.editor, doc);
                    self.tab_changed();
                }
                self.push(
                    LogKind::Info,
                    tf!(
                        "已開啟 {}（{}，{}）",
                        self.doc.name(),
                        self.doc.format.encoding_label(),
                        self.doc.format.line_ending.label()
                    ),
                );
                for w in warnings {
                    self.push(LogKind::Warn, w);
                }
                self.save_session();
            }
            Err(e) => self.push(LogKind::Error, tf!("無法開啟 {}：{}", path.display(), e)),
        }
    }
    /// 從檔案總管拖進視窗的檔案：每個都用 [`App::open_path`] 開（已開著的切過去，最後一個成為作用中分頁）。
    /// 拖進來的是資料夾：以它為起點顯示「開啟檔案」交談窗，讓使用者選要開哪些檔案（取消就什麼都不開）。
    /// 檔案先開，再依序問每個資料夾。同一個路徑只處理一次；有對話框正在等回答時不處理，免得換了分頁。
    fn open_dropped(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if self.is_asking() {
            return;
        }
        let mut seen: Vec<PathBuf> = Vec::new();
        let mut folders: Vec<PathBuf> = Vec::new();
        for path in paths {
            if seen.contains(&path) {
                continue;
            }
            seen.push(path.clone());
            if path.is_dir() {
                folders.push(path);
            } else if path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                self.open_new_file(&path);
            } else {
                self.open_path_recent(&path);
            }
        }
        self.pick_in_folders(folders, ctx);
    }

    /// 以第一個資料夾為起點顯示「開啟檔案」交談窗；其餘的等這一個選完再問。
    fn pick_in_folders(&mut self, mut folders: Vec<PathBuf>, ctx: &egui::Context) {
        if folders.is_empty() {
            return;
        }
        let request = file_dialog::Request {
            title: t("開啟檔案").to_owned(),
            dir: Some(folders.remove(0)),
            kind: file_dialog::Kind::OpenFiles,
        };
        self.pick_paths(request, AfterPick::Open(folders), ctx);
    }

    /// 命令列指定了還不存在的檔案（`feditor new.txt`）：開一份空白文件，分頁用指定的檔名、標成尚未儲存，
    /// 存檔時才建立檔案。已經有同一個路徑的新檔案開著就切過去。
    fn open_new_file(&mut self, path: &std::path::Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Err(e) = document::validate_file_name(name)
        {
            self.push(LogKind::Error, tf!("無法開啟 {}：{}", path.display(), e));
            return;
        }
        if let Some((pane, i)) = self.find_open_path(&path) {
            self.focus_pane(pane);
            self.switch_tab(i);
            return;
        }
        let doc = Document::new_with_path(path.clone());
        if self.is_pristine() {
            self.doc = doc;
            self.text_replaced();
            self.pending_editor_focus = true;
        } else {
            self.tabs.push(&mut self.doc, &mut self.editor, doc);
            self.tab_changed();
        }
        self.push(
            LogKind::Info,
            tf!(
                "「{}」還不存在，已開啟空白文件，存檔時才會建立檔案",
                self.doc.name()
            ),
        );
        if let Some(dir) = path.parent().filter(|d| !d.is_dir()) {
            self.push(
                LogKind::Warn,
                tf!("資料夾 {} 不存在，存檔時會失敗", dir.display()),
            );
        }
        self.save_session();
    }

    /// 儲存到文件自己的檔案，回傳是否成功。還沒有檔案的文件要用 [`App::save_then`]。
    fn save(&mut self) -> bool {
        let result = self.doc.save();
        self.report_save(result)
    }

    /// 儲存，還沒有檔案的文件走「另存新檔」；有結果之後做 `after`。
    fn save_then(&mut self, after: AfterSave, ctx: &egui::Context) {
        match self.doc.save() {
            Err(SaveDocError::NoPath) => self.save_as(after, ctx),
            result => {
                let saved = self.report_save(result);
                self.after_save(after, saved, ctx);
            }
        }
    }

    fn report_save(&mut self, result: Result<(), SaveDocError>) -> bool {
        match result {
            Ok(()) => {
                self.push(LogKind::Info, tf!("已儲存 {}", self.doc.name()));
                true
            }
            Err(e) => {
                self.push(LogKind::Error, tf!("儲存失敗：{e}", e = e));
                false
            }
        }
    }

    fn save_as(&mut self, after: AfterSave, ctx: &egui::Context) {
        let request = file_dialog::Request {
            title: t("另存新檔").to_owned(),
            dir: self.dialog_dir(),
            kind: file_dialog::Kind::SaveFile(self.doc.name()),
        };
        let doc = self.doc_key();
        self.pick_paths(request, AfterPick::SaveAs { doc, after }, ctx);
    }

    fn doc_key(&self) -> DocKey {
        (self.doc.path.clone(), self.doc.untitled_number)
    }

    /// 把作用中的文件存到選好的路徑。等待時作用中的文件換掉了（不再是 `doc`）就不存，免得把別份文件寫進去。
    fn save_as_to(&mut self, doc: &DocKey, path: &std::path::Path) -> bool {
        if self.doc.terminal.is_some() || self.doc_key() != *doc {
            self.push(LogKind::Error, t("選檔時換了分頁，沒有儲存；請再另存一次"));
            return false;
        }
        let result = self.doc.save_as(path.to_path_buf());
        let saved = self.report_save(result);
        if saved {
            self.remember_recent(path);
        }
        saved
    }

    /// 存檔有結果了，接著做原本等著的事；沒存成功（失敗或取消另存）就停下來，不關任何東西。
    fn after_save(&mut self, after: AfterSave, saved: bool, ctx: &egui::Context) {
        match after {
            AfterSave::Nothing => {}
            AfterSave::SaveSession => {
                if saved {
                    self.save_session();
                }
            }
            AfterSave::CloseTab => {
                if saved {
                    self.close_active_tab();
                    self.next_tab_close();
                } else {
                    self.closing_tabs.clear();
                }
            }
            AfterSave::ClosePane => {
                if saved {
                    self.close_active_tab();
                    self.next_pane_close_prompt();
                } else {
                    self.cancel_close_pane();
                }
            }
            AfterSave::CloseWindow => {
                if saved {
                    self.next_close_prompt(ctx);
                }
            }
        }
    }

    fn reload(&mut self, encoding: &'static Encoding) {
        if self.doc.dirty {
            let spec = modal::Spec::new(t("重新載入"), t("重新載入會捨棄尚未儲存的修改，確定嗎？"))
                .button(t("重新載入(&R)"), modal::Answer::Yes)
                .button(t("取消(&C)"), modal::Answer::Cancel);
            self.modal = Some(Pending::new(spec, Then::Reload(encoding)));
        } else {
            self.do_reload(encoding);
        }
    }

    fn do_reload(&mut self, encoding: &'static Encoding) {
        match self.doc.reload_with(encoding) {
            Ok(warnings) => {
                self.text_replaced();
                self.push(
                    LogKind::Info,
                    tf!("已以 {} 重新載入", self.doc.format.encoding_label()),
                );
                for w in warnings {
                    self.push(LogKind::Warn, w);
                }
            }
            Err(e) => self.push(LogKind::Error, tf!("重新載入失敗：{e}", e = e)),
        }
    }

    // ── 巨集 ────────────────────────────────────────────────

    fn pick_and_run_macro(&mut self, ctx: &egui::Context) {
        let request = file_dialog::Request {
            title: t("選擇要執行的 JavaScript 巨集").to_owned(),
            dir: None,
            kind: file_dialog::Kind::OpenFile("JavaScript", "js"),
        };
        self.pick_paths(request, AfterPick::RunMacro, ctx);
    }

    fn run_macro_file(&mut self, path: PathBuf) {
        if self.macro_run.is_some() {
            return; // 上一支還停在對話框
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.last_macro = Some(path.clone());

        let source = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                self.push(
                    LogKind::Error,
                    tf!("無法讀取 {name}：{e}", name = name, e = e),
                );
                return;
            }
        };

        self.push(LogKind::Info, tf!("執行 {name}", name = name));
        let path_text = self.doc.path.as_ref().map(|p| p.display().to_string());
        let doc = self.doc_key();
        let copy = self.doc.buffer.display_copy();
        let mut shown = EditorState::default();
        shown.sel = self.editor.sel;
        let buffer = std::mem::replace(&mut self.doc.buffer, copy);
        let state = std::mem::replace(&mut self.editor, shown);
        let running = macros::Running::start(source, buffer, state, path_text);
        self.continue_macro(running, doc);
    }

    /// 等巨集跑到下一個對話框或結束。
    fn continue_macro(&mut self, running: macros::Running, doc: DocKey) {
        let (buffer, state, report) = match running.next() {
            Some(macros::Event::Ask(dialog)) => {
                self.macro_run = Some(MacroRun {
                    running,
                    doc,
                    dialog,
                });
                return self.ask_macro_dialog();
            }
            Some(macros::Event::Done(done)) => *done,
            None => {
                self.push(LogKind::Error, t("巨集意外中斷，沒有修改文件"));
                return;
            }
        };
        self.pending_editor_focus = true;
        if self.doc.terminal.is_some() || self.doc_key() != doc {
            self.push(LogKind::Error, t("巨集執行時換了分頁，沒有套用修改"));
            return;
        }
        self.doc.buffer = buffer;
        self.editor = state;
        self.macro_finished(report);
    }

    /// 顯示巨集在等的對話框。別的對話框開著時先不顯示，等它關掉（每個畫面會再試一次）。
    fn ask_macro_dialog(&mut self) {
        let Some(run) = self.macro_run.as_ref().filter(|_| self.modal.is_none()) else {
            return;
        };
        let spec = modal::Spec::new(t("巨集"), run.dialog.message.as_str());
        let spec = if run.dialog.confirm {
            spec.button(t("是(&Y)"), modal::Answer::Yes)
                .button(t("否(&N)"), modal::Answer::No)
        } else {
            spec.button(t("確定(&O)"), modal::Answer::Yes)
        };
        let spec = spec.button(t("停止巨集(&S)"), modal::Answer::Cancel).no_dismiss();
        self.modal = Some(Pending::new(spec, Then::MacroDialog));
    }

    fn macro_finished(&mut self, report: macros::MacroReport) {
        for line in report.output {
            self.push(LogKind::Output, line);
        }
        match report.error {
            None => {
                if self.doc.sync() {
                    self.find.invalidate();
                }
                self.push(LogKind::Info, t("完成"));
            }
            Some(e) => {
                self.push(LogKind::Error, e);
                if report.rolled_back {
                    // 修改已經全部退回，文字與執行前相同，不算有未儲存的修改
                    self.doc.mark_synced();
                    self.push(LogKind::Info, t("巨集失敗，已還原所有修改"));
                }
            }
        }
    }
    // ── 動作分派 ────────────────────────────────────────────

    fn handle(&mut self, action: Action, ctx: &egui::Context) {
        // 作用中的分頁是終端機：這些針對文字文件的動作沒有意義
        if self.doc.terminal.is_some()
            && matches!(
                action,
                Action::Save
                    | Action::SaveAs
                    | Action::Reload(_)
                    | Action::Undo
                    | Action::Redo
                    | Action::ReplaceOne
                    | Action::ReplaceAll
            )
        {
            return;
        }
        // 這些動作多半是按工具列或面板上的按鈕觸發的：按完之後鍵盤焦點還留在按鈕上，要交還編輯區，
        // 使用者才能接著打字；不然得再點一下編輯區，而點了就會清掉原本的選取
        let refocus_editor = matches!(
            action,
            Action::ToggleRecord
                | Action::Save
                | Action::SaveAs
                | Action::RerunMacro
                | Action::RunMacroEntry(_)
                | Action::Reload(_)
                | Action::TogglePreview
                | Action::Wrap(..)
                | Action::EditorCut
                | Action::EditorCopy
                | Action::EditorPaste
                | Action::EditorCommand(_)
                | Action::EditorTransform(_)
                | Action::UnwrapWith(..)
                | Action::SetRuntime(..)
                | Action::SetProjectCommand(..)
                | Action::RefreshRuntime(_)
        );
        if refocus_editor {
            self.pending_editor_focus = true;
        }
        match action {
            Action::New => self.new_document(),
            Action::Open => self.open(ctx),
            Action::Save => {
                self.save_then(AfterSave::Nothing, ctx);
            }
            Action::SaveAs => {
                self.save_as(AfterSave::Nothing, ctx);
            }
            Action::RunMacro => self.pick_and_run_macro(ctx),
            Action::RerunMacro => {
                if let Some(path) = self.last_macro.clone() {
                    self.run_macro_if_applicable(path);
                }
            }
            Action::SetMacroLangs(i, langs) => self.set_macro_langs(i, langs),
            Action::ShowShortcuts => {
                self.macro_open = false;
                self.capturing_shortcut = None;
                self.settings_open = true;
                self.refresh_installed();
                self.settings_tab_request.set(Some(SHORTCUTS_TAB));
            }
            Action::OpenMacroDocs => ctx.open_url(egui::OpenUrl::new_tab(macro_docs_url(
                feditor_core::i18n::is_english(),
            ))),
            Action::ClearLog => self.log.clear(),
            Action::ToggleOutput => self.toggle_output(),
            Action::SetOutputPane(on) => {
                if self.settings.output_pane != on {
                    self.settings.output_pane = on;
                    self.output_peek = false;
                    self.mark_settings_dirty();
                }
            }
            Action::SetPreviewSync(on) => {
                if self.settings.preview_sync_scroll != on {
                    self.settings.preview_sync_scroll = on;
                    self.mark_settings_dirty();
                }
            }
            Action::Reload(enc) => self.reload(enc),
            // 作用中的分頁是終端機：尋找就是搜尋終端機的畫面
            Action::Find { .. } if self.doc.terminal.is_some() => {
                if let Some(terminal) = self.doc.terminal.as_mut() {
                    terminal.open_search();
                }
            }
            Action::Find { replace } => self.open_search(ctx, None, replace),
            Action::FindNext => self.find_next_or_hit(false),
            Action::FindPrev => self.find_next_or_hit(true),
            Action::FindChanged => self.find_changed(),
            Action::ReplaceOne => self.replace_one_action(),
            Action::ReplaceAll => self.replace_all_action(),
            Action::CloseFind => self.close_find(ctx),
            Action::Undo => {
                self.editor.undo(&mut self.doc.buffer);
                self.doc.sync();
                self.find.invalidate();
            }
            Action::Redo => {
                self.editor.redo(&mut self.doc.buffer);
                self.doc.sync();
                self.find.invalidate();
            }
            Action::SetTheme(choice) => {
                self.settings.theme = choice;
                ctx.set_theme(choice);
                self.mark_settings_dirty();
            }
            Action::SetScheme(dark, name) => {
                self.settings.set_scheme_name(dark, &name);
                self.scheme_edit = None; // 換了配色，編輯到一半的就放掉
                self.apply_schemes(ctx);
                self.mark_settings_dirty();
            }
            Action::EditScheme => self.start_scheme_edit(ctx),
            Action::OpenThemesDir => self.open_folder(scheme::themes_dir()),
            Action::SetFontSize(size) => {
                let size = clamp_font_size(size);
                if size != self.settings.font_size {
                    self.settings.font_size = size;
                    apply_font_size(ctx, size);
                    self.mark_settings_dirty();
                }
            }
            Action::ToggleFolderSearch => self.toggle_folder_search(ctx),
            Action::RunFolderSearch => {
                self.clear_hit_highlight();
                let (query, opts) = (self.find.query.clone(), self.find.opts);
                self.folder.start(ctx, &query, opts);
            }
            Action::StopFolderSearch => self.folder.stop(),
            Action::PickSearchFolder => self.pick_search_folder(ctx),
            Action::SetFindScope(on) => {
                if !on {
                    self.find.scope = None;
                    self.find_changed();
                } else {
                    let sel = self.editor.sel.range();
                    if sel.is_empty() {
                        self.push(LogKind::Info, t("請先選取要搜尋的文字範圍"));
                    } else {
                        self.find.scope = Some(sel);
                        self.find_changed();
                    }
                }
            }
            Action::EditorCut => {
                if self.doc.terminal.is_none() {
                    self.editor.clamp(&self.doc.buffer);
                    if let Some(text) = self.editor.cut(&mut self.doc.buffer) {
                        ctx.copy_text(text);
                        self.doc.sync();
                        self.find.invalidate();
                    }
                }
            }
            Action::EditorCopy => {
                if self.doc.terminal.is_none() {
                    if let Some(text) = self.editor.selected_text(&self.doc.buffer) {
                        ctx.copy_text(text);
                    }
                }
            }
            // 系統剪貼簿的內容由 eframe 讀好後，下一個畫面以貼上事件送給編輯區（焦點已經交還）
            Action::EditorPaste => {
                if self.doc.terminal.is_none() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
            }
            Action::EditorCommand(name) => {
                if self.doc.terminal.is_none() {
                    self.editor.clamp(&self.doc.buffer);
                    if self.editor.command(&mut self.doc.buffer, name) == Some(true) {
                        self.doc.sync();
                        self.find.invalidate();
                    }
                }
            }
            Action::EditorTransform(transform) => {
                if self.doc.terminal.is_none() {
                    use editor::transform as tr;
                    use editor_menu::Transform;
                    self.editor.clamp(&self.doc.buffer);
                    let (editor, buffer) = (&mut self.editor, &mut self.doc.buffer);
                    let changed = match transform {
                        Transform::Case(kind) => {
                            editor.transform_selections(buffer, |s| tr::change_case(s, kind))
                        }
                        Transform::SortLines { descending } => {
                            editor.transform_lines(buffer, |l| tr::sort_lines(l, descending))
                        }
                        Transform::DedupeLines => editor.transform_lines(buffer, tr::dedupe_lines),
                        Transform::ReverseLines => {
                            editor.transform_lines(buffer, tr::reverse_lines)
                        }
                        Transform::Unwrap => editor.unwrap_selections(buffer, None),
                    };
                    if changed {
                        self.doc.sync();
                        self.find.invalidate();
                    } else {
                        let message = match transform {
                            Transform::Unwrap => t("選取的外面沒有成對的引號或括號"),
                            Transform::Case(_) => t("選取的文字沒有需要轉換的字母"),
                            _ => t("這些行不需要重排"),
                        };
                        self.push(LogKind::Info, message.to_owned());
                    }
                }
            }
            Action::CopyText(text) => ctx.copy_text(text),
            Action::RevealPath(path) => self.reveal_in_file_manager(&path),
            Action::ExcludeHitFile(path) => self.folder.exclude_path(&path),
            Action::OpenTextInTab(text) => {
                let mut doc = Document::new();
                doc.buffer = feditor_core::Buffer::from_text(&text);
                self.tabs.push(&mut self.doc, &mut self.editor, doc);
                self.tab_changed();
            }
            Action::CloseTabs(pane, keep) => self.close_tabs_except(pane, keep),
            Action::CopyTabPath(pane, i, name_only) => {
                if let Some(path) = self.pane_tab_path(pane, i) {
                    let text = if name_only {
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    } else {
                        path.display().to_string()
                    };
                    ctx.copy_text(text);
                }
            }
            Action::RevealTab(pane, i) => {
                if let Some(path) = self.pane_tab_path(pane, i) {
                    self.reveal_in_file_manager(&path);
                }
            }
            Action::OpenTerminalAtTab(pane, i) => {
                let dir = self
                    .pane_tab_path(pane, i)
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .filter(|d| d.is_dir());
                if let Some(dir) = dir {
                    self.focus_pane(pane);
                    let _ = self.open_terminal(None, Some(dir), None);
                }
            }
            Action::AddCustomWrap(prefix, suffix) => {
                let pair = (prefix, suffix);
                let list = &mut self.settings.custom_wraps;
                if !(pair.0.is_empty() && pair.1.is_empty())
                    && !list.contains(&pair)
                    && list.len() < settings::MAX_CUSTOM_WRAPS
                {
                    list.push(pair);
                    self.mark_settings_dirty();
                }
            }
            Action::RemoveCustomWrap(i) => {
                if i < self.settings.custom_wraps.len() {
                    self.settings.custom_wraps.remove(i);
                    // 正在修改的項目被移除就取消修改；排在後面的項目編號往前移
                    self.menu_text.wrap_editing = match self.menu_text.wrap_editing {
                        Some(j) if j == i => None,
                        Some(j) if j > i => Some(j - 1),
                        other => other,
                    };
                    self.mark_settings_dirty();
                }
            }
            Action::UpdateCustomWrap(i, prefix, suffix) => {
                let pair = (prefix, suffix);
                let list = &mut self.settings.custom_wraps;
                let duplicate = list.iter().enumerate().any(|(j, p)| j != i && *p == pair);
                if i < list.len() && !(pair.0.is_empty() && pair.1.is_empty()) && !duplicate {
                    list[i] = pair;
                    self.menu_text.wrap_editing = None;
                    self.mark_settings_dirty();
                }
            }
            Action::UnwrapWith(prefix, suffix) => {
                if self.doc.terminal.is_none() && !(prefix.is_empty() && suffix.is_empty()) {
                    self.editor.clamp(&self.doc.buffer);
                    let (editor, buffer) = (&mut self.editor, &mut self.doc.buffer);
                    if editor.unwrap_selections(buffer, Some((&prefix, &suffix))) {
                        self.doc.sync();
                        self.find.invalidate();
                    } else {
                        self.push(LogKind::Info, t("選取的外面沒有這一對前後文字").to_owned());
                    }
                }
            }
            Action::FindInSelection => {
                if self.doc.terminal.is_none() && !self.editor.sel.is_empty() {
                    // 開面板時編輯區的選取會被帶進搜尋框；這裡要的是「範圍」，不要動到搜尋的文字
                    let query = self.find.query.clone();
                    self.open_search(ctx, Some(false), false);
                    self.find.query = query;
                    self.handle(Action::SetFindScope(true), ctx);
                }
            }
            Action::FindText { text, folder } => {
                if self.doc.terminal.is_none() && !text.is_empty() {
                    self.open_search(ctx, Some(folder), false);
                    self.find.query = text;
                    if folder {
                        self.find.scope = None; // 資料夾範圍不能再限定選取範圍
                        self.handle(Action::RunFolderSearch, ctx);
                    } else {
                        self.find_changed();
                    }
                }
            }
            Action::OpenWebLink(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            Action::SetFolderScope(on) => {
                self.clear_hit_highlight();
                if on {
                    self.find.scope = None; // 資料夾範圍不能再限定選取範圍
                }
                self.folder.folder = on;
                self.folder.clear();
                if on {
                    self.sync_search_dir();
                }
            }
            Action::SetRecursive(on) => self.folder.recursive = on,
            Action::GotoHit(i) => {
                self.goto_hit(i);
                // 從表格選的：鍵盤焦點留在表格（上下鍵繼續移動），不要被開檔搶去給編輯區
                self.pending_editor_focus = false;
                self.folder.table_focus = true;
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            Action::ToggleMacroMenu => {
                self.macro_open = !self.macro_open;
                if self.macro_open {
                    self.settings_open = false;
                    self.refresh_macros();
                } else {
                    self.capturing_shortcut = None;
                }
            }
            Action::RunMacroEntry(i) => {
                self.macro_open = false;
                self.run_macro_entry(i);
            }
            Action::EditMacro(i) => {
                self.macro_open = false;
                if let Some(path) = self.macros.get(i).map(|m| m.path.clone()) {
                    self.open_path(&path);
                }
            }
            Action::RenameMacro(i) => {
                self.macro_open = false;
                self.ask_rename_macro(i, None, None);
            }
            Action::DeleteMacro(i) => self.delete_macro(i),
            Action::CaptureShortcut(i) => {
                self.capturing_shortcut = if self.capturing_shortcut == Some(i) {
                    None
                } else {
                    Some(i)
                };
            }
            Action::ToggleRecord => self.toggle_record(),
            Action::ConvertIndent { to_tabs } => {
                if self.doc.terminal.is_none() {
                    // 用作用中文件的檔案類型的 Tab 欄寬（apply_tab_settings 每個畫面都設好了）
                    let name = if to_tabs {
                        "spacesToTabs"
                    } else {
                        "tabsToSpaces"
                    };
                    self.editor.clamp(&self.doc.buffer);
                    if self.editor.command(&mut self.doc.buffer, name) == Some(true) {
                        self.doc.sync();
                        self.find.invalidate();
                    } else {
                        let message = if to_tabs {
                            t("沒有可以換成 Tab 的縮排空白")
                        } else {
                            t("沒有 Tab 需要換成空白")
                        };
                        self.push(LogKind::Info, message.to_owned());
                    }
                    self.pending_editor_focus = true;
                }
            }
            Action::Reformat => {
                if self.doc.terminal.is_none() {
                    self.editor.clamp(&self.doc.buffer);
                    if self.editor.command(&mut self.doc.buffer, "reformat") == Some(true) {
                        self.doc.sync();
                        self.find.invalidate();
                    } else {
                        self.push(LogKind::Info, t("沒有需要重排的內容").to_owned());
                    }
                    self.pending_editor_focus = true;
                }
            }
            Action::OpenRecent(path) => {
                let file = PathBuf::from(&path);
                self.open_path(&file);
                if self.find_open_path(&file).is_some() {
                    self.remember_recent(&file); // 移到最前面
                } else {
                    // 檔案不見了或開不了（原因已經顯示在輸出面板）：從清單拿掉
                    self.forget_recent(&path);
                    self.push(
                        LogKind::Warn,
                        tf!("「{}」開不了，已從最近開啟的清單移除", path),
                    );
                }
            }
            Action::ClearRecent => self.clear_recent(),
            Action::Wrap(prefix, suffix) => {
                if self.doc.terminal.is_none() {
                    self.editor.clamp(&self.doc.buffer);
                    if self
                        .editor
                        .wrap_selections(&mut self.doc.buffer, &prefix, &suffix)
                    {
                        self.doc.sync();
                        self.find.invalidate();
                    }
                }
            }
            Action::SetAutoIndent(on) => {
                if on != self.settings.auto_indent {
                    self.settings.auto_indent = on;
                    self.mark_settings_dirty();
                }
            }
            Action::OpenMacroDir => self.open_macro_dir(),
            Action::PaneTab(pane, cmd) => {
                self.focus_pane(pane);
                match cmd {
                    pane_ops::TabCmd::Switch(i) => {
                        self.switch_tab(i);
                        // 點的就是目前的分頁時 switch_tab 什麼也不做，也要把鍵盤焦點還給編輯區
                        self.pending_editor_focus = true;
                    }
                    pane_ops::TabCmd::Close(i) => self.close_tab(i),
                    pane_ops::TabCmd::Rename(i) => self.start_rename_tab(i, ctx),
                }
            }
            Action::ClosePane(pane) => self.request_close_pane(pane),
            Action::TogglePreview => self.toggle_preview(),
            Action::NewTerminal => self.new_terminal(),
            Action::NewTerminalWith(shell) => self.new_terminal_with(Some(shell)),
            Action::NewTerminalElevated(shell) => self.new_terminal_elevated(shell),

            Action::ClosePreview(id) => self.close_preview(id),
            Action::OpenPreviewsDir => self.open_folder(preview::previews_dir()),
            Action::OpenSyntaxDir => self.open_folder(syntax::syntax_dir()),
            Action::OpenProjectRulesDir => self.open_folder(project_rules::rules_dir()),
            Action::ShowExample(example) => {
                let spec = modal::Spec::new(example.file, example.about());
                let spec = with_file_content(spec, example.kind, example.file, example.content, self.settings.view.syntax)
                    .button(t("知道了(&O)"), modal::Answer::Yes);
                self.modal = Some(Pending::new(spec, Then::Notice));
            }
            Action::ApplyExamples => self.apply_examples(&|kind| kind.dir(), ctx),
            Action::RemoveExtension(kind, name) => self.begin_remove(kind, &name, None, None),
            Action::OpenLocalFile(path) => {
                if path.is_dir() {
                    self.open_folder(Some(path));
                } else if path.is_file() {
                    self.open_path(&path);
                } else {
                    self.push(
                        LogKind::Warn,
                        tf!("找不到連結指向的檔案：{path}", path = path.display()),
                    );
                }
            }
            Action::BeginPreviewDrag(id) => self.begin_preview_drag(id),
            Action::BeginSearchDrag => self.dock.dragging = true,
            Action::MovePreview(id, target, side) => self.move_preview(id, target, side),
            Action::BeginTabDrag(pane, i) => self.begin_tab_drag(pane, i),
            Action::MoveTab(pane, i, target) => self.move_tab(pane, i, target),
            Action::ReorderTab(pane, from, to) => self.reorder_tab(pane, from, to),
            Action::SortTabs(pane, descending) => self.sort_tabs(pane, descending),
            Action::CloseTab(i) => self.close_tab(if i == usize::MAX {
                self.tabs.active()
            } else {
                i
            }),
            Action::NextTab => self.switch_tab(self.tabs.neighbor(true)),
            Action::PrevTab => self.switch_tab(self.tabs.neighbor(false)),
            Action::SetView(view) => {
                if view != self.settings.view {
                    self.settings.view = view;
                    self.mark_settings_dirty();
                }
            }
            Action::SetLanguage(choice) => {
                if choice != self.settings.language {
                    self.settings.language = choice;
                    feditor_core::i18n::apply(choice);
                    self.sync_shell_menu(); // 右鍵選單的文字跟著語言
                    self.mark_settings_dirty();
                }
            }
            Action::SetWideCols(n) => {
                let n = n.clamp(1, 2);
                if n != self.settings.wide_cols {
                    self.settings.wide_cols = n;
                    self.mark_settings_dirty();
                }
            }
            Action::SetPaneNav(p) => {
                if p != self.settings.pane_nav {
                    self.settings.pane_nav = p;
                    self.mark_settings_dirty();
                }
            }
            Action::SetTabWidth(width) => {
                let width = width.clamp(settings::MIN_TAB_COLUMNS, settings::MAX_TAB_COLUMNS);
                if width != self.settings.tab_width {
                    self.settings.tab_width = width;
                    self.mark_settings_dirty();
                }
            }
            Action::SetDefaultTerminal(on) => {
                if on != self.default_terminal
                    && let Err(e) = self.set_default_terminal(on, ctx)
                {
                    self.show_notice(t("沒有設定成功"), e);
                }
            }
            Action::SetFileAssoc(on) => {
                if on != self.settings.file_assoc {
                    let groups = self.settings.file_assoc_groups.clone();
                    self.update_file_assoc(on, groups);
                }
            }
            Action::SetFileAssocGroup(key, on) => {
                let mut groups = self.settings.file_assoc_groups.clone();
                if on {
                    groups.insert(key);
                } else {
                    groups.remove(&key);
                }
                if groups != self.settings.file_assoc_groups {
                    self.update_file_assoc(self.settings.file_assoc, groups);
                }
            }
            Action::SetProjectCommand(key, choice) => {
                match choice {
                    Some(id) => {
                        self.settings.runtime_choices.insert(key, id);
                    }
                    None => {
                        self.settings.runtime_choices.remove(&key);
                    }
                }
                self.mark_settings_dirty();
            }
            Action::SetRuntime(project, choice) => {
                // 改選直譯器（或回到自動）就不再用手動選的專案命令：命令的鍵是「專案#cmd:語言」，直譯器的鍵是專案本身
                let command_prefix = format!("{project}#cmd:");
                self.settings
                    .runtime_choices
                    .retain(|k, _| !k.starts_with(&command_prefix));
                match choice {
                    Some(program) => {
                        self.settings.runtime_choices.insert(project, program);
                    }
                    None => {
                        self.settings.runtime_choices.remove(&project);
                    }
                }
                self.mark_settings_dirty();
            }
            Action::RefreshRuntime(dir) => {
                self.runtime.refresh(Some(&dir));
                self.load_project_rules();
                self.project_runtime.refresh();
            }
            Action::RunFile => self.run_current_file(ctx),
            Action::SetRunArgs(file, args) => {
                if args.trim().is_empty() {
                    self.settings.run_args.remove(&file);
                } else {
                    self.settings.run_args.insert(file, args);
                }
                self.mark_settings_dirty();
            }
            Action::SetCliCommand(on) => {
                if on != self.settings.cli_command {
                    match (self.cli_backend)(on) {
                        Ok(()) => {
                            self.settings.cli_command = on;
                            self.mark_settings_dirty();
                            if on {
                                let dir = cli_command::bin_dir()
                                    .map(|d| d.display().to_string())
                                    .unwrap_or_else(|| "~/.local/bin".to_owned());
                                let message = if cfg!(windows) {
                                    tf!(
                                        "已確認 {} 在使用者的 PATH 裡（本來就有的不會重複加入）。\n\n已經開著的終端機要關掉重開才會生效；FEditor 內建的終端機會繼承 FEditor 自己的環境，要重新啟動 FEditor 才拿得到。之後在終端機輸入 feditor 檔案 就能開啟檔案。",
                                        dir
                                    )
                                } else {
                                    tf!(
                                        "已在 {} 建立 feditor 指令。\n\n請確認這個資料夾在 PATH 裡，否則終端機找不到指令。如果還沒有，把下面這行加到 ~/.zshrc（bash 用 ~/.bashrc）之後重開終端機：\n\nexport PATH=\"$HOME/.local/bin:$PATH\"\n\n之後在終端機輸入 feditor 檔案 就能開啟檔案。",
                                        dir
                                    )
                                };
                                self.show_notice(t("已加入 feditor 指令"), message);
                            }
                        }
                        Err(e) => self.push(LogKind::Error, tf!("無法更新 feditor 指令：{}", e)),
                    }
                }
            }
            Action::SetDesktopEntry(on) => {
                if on != self.settings.desktop_entry {
                    match (self.desktop_backend)(on) {
                        Ok(()) => {
                            self.settings.desktop_entry = on;
                            self.mark_settings_dirty();
                            if on {
                                self.show_notice(
                                    t("已加入桌面整合"),
                                    t("已把 FEditor 加進應用程式選單，並設定檔案管理員裡執行檔的圖示。\n\n之後搬動 FEditor 的位置，下次啟動時會自動更新；如果檔案管理員的圖示沒有馬上出現，重新整理視窗即可。")
                                        .to_owned(),
                                );
                            }
                        }
                        Err(e) => self.push(LogKind::Error, tf!("無法更新桌面整合：{}", e)),
                    }
                }
            }
            Action::SetLanEnabled(on) => {
                self.settings.lan_enabled = on;
                self.mark_settings_dirty();
                self.sync_lan(ctx);
            }
            Action::SetLanPort(port) => {
                self.settings.lan_port = port.max(1024);
                self.mark_settings_dirty();
                self.sync_lan(ctx);
            }
            Action::SetLanName(name) => {
                // 空的就用主機名稱；不合格的名稱先不存（輸入到一半）
                if name.trim().is_empty() || lan_machines::clean_name(&name).is_ok() {
                    self.settings.lan_name = name.trim().to_owned();
                    self.mark_settings_dirty();
                    if let Some(state) = &self.lan_state {
                        *state.name.lock().unwrap_or_else(|e| e.into_inner()) = self.lan_my_name();
                    }
                }
            }
            Action::LanNewPairing => {
                self.lan_addresses = lan::local_addresses(self.settings.lan_port);
                if let Some(state) = &self.lan_state {
                    *state.offer.lock().unwrap_or_else(|e| e.into_inner()) = Some(lan::Offer::new());
                }
            }
            Action::LanRetry => self.sync_lan(ctx),
            Action::LanCancelPairing => {
                if let Some(state) = &self.lan_state {
                    *state.offer.lock().unwrap_or_else(|e| e.into_inner()) = None;
                }
            }
            Action::LanRemoveMachine(id) => {
                if let Some(path) = self.lan_book_path.clone() {
                    let mut book = lan_machines::Book::load_from(&path);
                    book.machines.retain(|m| m.id != id);
                    match book.save_to(&path) {
                        Ok(()) => self.lan_book = book,
                        Err(e) => self.push(LogKind::Error, e),
                    }
                }
            }
            Action::LanRenameMachine(id, new_name) => {
                if let Some(path) = self.lan_book_path.clone() {
                    let mut book = lan_machines::Book::load_from(&path);
                    let result = book
                        .find_by_id(&id)
                        .map(|m| m.name.clone())
                        .ok_or_else(|| t("沒有這台機器").to_owned())
                        .and_then(|old| book.rename(&old, &new_name))
                        .and_then(|()| book.save_to(&path));
                    match result {
                        Ok(()) => {
                            self.lan_book = book;
                            *self.lan_rename.borrow_mut() = None;
                        }
                        Err(e) => self.push(LogKind::Error, e),
                    }
                }
            }
            Action::LanPair(host, code, alias) => {
                let (tx, wake) = (self.lan_pair_tx.clone(), ctx.clone());
                let alias = (!alias.trim().is_empty()).then(|| alias.trim().to_owned());
                lan::pair_in_background(host, code, alias, self.lan_my_name(), move |result| {
                    let _ = tx.send(result);
                    wake.request_repaint();
                });
            }
            Action::SkillInstall(skill, agent, install) => self.skill_install(skill, agent, install, ctx),
            Action::SkillUpdateAll => self.skill_update_all(),
            Action::SetShellMenu(on) => {
                if on != self.settings.shell_menu {
                    match (self.shell_menu_backend)(on, &shell_menu_labels()) {
                        Ok(()) => {
                            self.settings.shell_menu = on;
                            self.mark_settings_dirty();
                        }
                        Err(e) => self.push(
                            LogKind::Error,
                            tf!("無法更新{}的右鍵選單：{}", file_manager_name(), e),
                        ),
                    }
                }
            }
            Action::SetTabSpaces(on) => {
                if on != self.settings.tab_spaces {
                    self.settings.tab_spaces = on;
                    self.mark_settings_dirty();
                }
            }
            Action::SetLanguageTabWidth(name, width) => {
                match width {
                    Some(w) => {
                        self.settings.tab_widths.insert(
                            name,
                            w.clamp(settings::MIN_TAB_COLUMNS, settings::MAX_TAB_COLUMNS),
                        );
                    }
                    None => {
                        self.settings.tab_widths.remove(&name);
                    }
                }
                self.mark_settings_dirty();
            }
            Action::SetLanguageWordWrap(name, on) => {
                self.settings.set_word_wrap_for(name.as_deref(), on);
                self.mark_settings_dirty();
            }
            Action::SetLanguageWrapStyle(name, style) => {
                match style {
                    Some(s) => {
                        self.settings.wrap_styles.insert(name, s);
                    }
                    None => {
                        self.settings.wrap_styles.remove(&name);
                    }
                }
                self.mark_settings_dirty();
            }
            Action::SetTerminalFontSize(size) => {
                let size = if size.is_finite() {
                    clamp_font_size(size)
                } else {
                    DEFAULT_TERMINAL_FONT_SIZE
                };
                if size != self.settings.terminal_font_size {
                    self.settings.terminal_font_size = size;
                    self.mark_settings_dirty();
                }
            }
            Action::SetTerminalMinContrast(ratio) => {
                let ratio = if ratio.is_finite() {
                    ratio.clamp(MIN_TERMINAL_CONTRAST, MAX_TERMINAL_CONTRAST)
                } else {
                    DEFAULT_TERMINAL_MIN_CONTRAST
                };
                if ratio != self.settings.terminal_min_contrast {
                    self.settings.terminal_min_contrast = ratio;
                    self.mark_settings_dirty();
                }
            }
            Action::SetTerminalTitleSpinner(on) => {
                if self.settings.terminal_title_spinner != on {
                    self.settings.terminal_title_spinner = on;
                    terminal::set_show_title_spinner(on);
                    self.mark_settings_dirty();
                }
            }
            Action::SetAgentResume(on) => {
                if self.settings.agent_resume != on {
                    self.settings.agent_resume = on;
                    self.mark_settings_dirty();
                }
            }
            Action::OpenAgentTable => match agent_resume::ensure_file() {
                Ok(path) => self.open_path(&path),
                Err(e) => self.push(LogKind::Error, e),
            },
            Action::SetDefaultTerminalAsk(on) => {
                if self.settings.default_terminal_ask != on {
                    self.settings.default_terminal_ask = on;
                    self.mark_settings_dirty();
                }
            }
            Action::SetTerminalCtrlW(on) => {
                if self.settings.terminal_ctrl_w_closes != on {
                    self.settings.terminal_ctrl_w_closes = on;
                    self.mark_settings_dirty();
                }
            }
            Action::SetTerminalShell(shell) => {
                // 不去掉前後空白：使用者正在輸入框裡打字，空白是下一個詞的開頭（用到的時候才會忽略）
                let shell = shell.replace(['\r', '\n'], " ");
                if shell != self.settings.terminal_shell {
                    self.settings.terminal_shell = shell;
                    self.mark_settings_dirty();
                }
            }
            Action::SetPreviewFontSize(size) => {
                let size = if size.is_finite() {
                    clamp_font_size(size)
                } else {
                    DEFAULT_PREVIEW_FONT_SIZE
                };
                if size != self.settings.preview_font_size {
                    self.settings.preview_font_size = size;
                    self.mark_settings_dirty();
                }
            }
            Action::SetFontFamily(family) => {
                if family != self.settings.font_family {
                    self.settings.font_family = family;
                    install_fonts(ctx, &self.settings);
                    self.mark_settings_dirty();
                }
            }
            Action::SetTerminalFontFamily(family) => {
                if family != self.settings.terminal_font_family {
                    self.settings.terminal_font_family = family;
                    install_fonts(ctx, &self.settings);
                    self.mark_settings_dirty();
                }
            }
        }
    }

    // ── 畫面 ────────────────────────────────────────────────

    fn toolbar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            tight_buttons(ui);
            // 自繪標題列時工具列比按鈕高（圖示 32 加上下各 5 的留白），按鈕在這個高度裡垂直置中
            ui.set_min_height(window_chrome::BAR_HEIGHT);
            // 設定鈕和三顆視窗按鈕固定靠右；其他群組依序排在圖示後面，
            // 放不下時從最後一組開始收進「更多」的下拉清單
            let full_clip = ui.clip_rect();
            let toolbar_rect = ui.max_rect();
            let separator_width = if window_chrome::CUSTOM { 9.0 } else { 0.0 };
            let left_limit = toolbar_rect.right()
                - window_chrome::right_width()
                - separator_width
                - icons::BUTTON_HEIGHT;
            ui.set_clip_rect(full_clip.intersect(egui::Rect::everything_left_of(left_limit)));
            // 自繪標題列：整條工具列可以拖曳視窗（先登記，按鈕才會蓋在它上面），最左邊是應用程式圖示
            if window_chrome::EXTENDED {
                let bar = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::vec2(ui.available_width(), window_chrome::BAR_HEIGHT),
                );
                window_chrome::drag_area(ui, bar);
                if window_chrome::CUSTOM {
                    // Linux 的系統設定可能把視窗按鈕放在左邊
                    if window_chrome::buttons(ui, window_chrome::Side::Left) {
                        group_separator(ui);
                    }
                    window_chrome::app_icon(ui);
                }
                // macOS：左邊讓給紅黃綠按鈕
                let inset = window_chrome::left_inset(ui.ctx());
                if inset > 0.0 {
                    ui.add_space(inset);
                }
            }

            // 各群組的寬度記在上一個畫面：量過之後才知道放不放得下（第一個畫面全部照畫，下一個畫面就會收進「更多」）
            let groups = Self::TOOLBAR_GROUPS;
            let widths_id = ui.make_persistent_id("toolbar_group_widths");
            let known: Vec<f32> = ui
                .data(|d| d.get_temp(widths_id))
                .unwrap_or_else(|| vec![0.0; groups]);
            let spacing = ui.spacing().item_spacing.x;
            let separator = 1.0 + spacing; // 群組之間的分隔線（前一個元件後面的間距已經算在群組寬度裡）
            let available = left_limit - ui.cursor().min.x;
            let total =
                |n: usize| known[..n].iter().sum::<f32>() + n.saturating_sub(1) as f32 * separator;
            let mut visible = groups;
            if known.iter().all(|w| *w > 0.0) && total(groups) > available {
                let reserve = separator + icons::BUTTON_HEIGHT + spacing; // 分隔線與「更多」鈕
                visible = (0..groups)
                    .rev()
                    .find(|&n| total(n) + reserve <= available)
                    .unwrap_or(0);
            }
            let mut measured = known.clone();
            for group in 0..visible {
                if group > 0 {
                    group_separator(ui);
                }
                let x0 = ui.cursor().min.x;
                if let Some(a) = self.toolbar_group(ui, group) {
                    action = Some(a);
                }
                measured[group] = ui.cursor().min.x - x0;
            }
            if measured
                .iter()
                .zip(&known)
                .any(|(a, b)| (a - b).abs() > 0.5)
            {
                ui.ctx().request_repaint();
            }
            ui.data_mut(|d| d.insert_temp(widths_id, measured));

            if visible < groups {
                if visible > 0 {
                    group_separator(ui);
                }
                let overflow = icons::button(ui, Icon::Overflow, t("更多工具"), true);
                let settings_before = self.settings_open;
                // 點到清單裡的按鈕不會自動關閉（裡面有自己的下拉選單，點下拉不能把整份清單關掉），
                // 所以有動作或展開了設定面板時自己關
                egui::Popup::menu(&overflow)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        tight_buttons(ui);
                        for group in visible..groups {
                            let mut group_action = None;
                            ui.horizontal(|ui| group_action = self.toolbar_group(ui, group));
                            if group_action.is_some() || self.settings_open != settings_before {
                                ui.close();
                            }
                            if group_action.is_some() {
                                action = group_action;
                            }
                        }
                    });
                // 收進「更多」的巨集鈕：巨集面板展開在「更多」鈕下面
                if visible <= Self::TOOLBAR_MACRO_GROUP {
                    self.macro_anchor = Some(overflow.rect);
                }
            }

            // 固定在最右邊：設定鈕，再右邊是三顆視窗按鈕（由右往左排，所以先畫視窗按鈕）
            ui.set_clip_rect(full_clip);
            let right_rect = egui::Rect::from_min_max(
                egui::pos2(left_limit, toolbar_rect.top()),
                egui::pos2(
                    toolbar_rect.right(),
                    toolbar_rect.top() + window_chrome::BAR_HEIGHT,
                ),
            );
            let right_builder = egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center));
            ui.scope_builder(right_builder, |ui| {
                if window_chrome::CUSTOM && window_chrome::buttons(ui, window_chrome::Side::Right) {
                    group_separator(ui);
                }
                if let Some(a) = self.toolbar_group(ui, Self::TOOLBAR_SETTINGS_GROUP) {
                    action = Some(a);
                }
            });
        });
        action
    }

    /// 會依序排、放不下會收進「更多」的群組數：檔案、格式、尋找、終端機、預覽、巨集。
    const TOOLBAR_GROUPS: usize = 6;
    const TOOLBAR_MACRO_GROUP: usize = 5;
    /// 設定不在上面那些群組裡：固定畫在工具列最右邊（視窗按鈕的左邊），永遠不收進「更多」。
    const TOOLBAR_SETTINGS_GROUP: usize = 6;

    /// 畫工具列的第 `group` 組按鈕（索引見 [`Self::TOOLBAR_GROUPS`]），回傳按下去的動作。
    /// 放不下時整組改畫在「更多」的清單裡，所以每一組都要能獨立畫。
    fn toolbar_group(&mut self, ui: &mut egui::Ui, group: usize) -> Option<Action> {
        let mut action = None;
        match group {
            0 => {
                // 所有按鈕只顯示圖示，文字說明放在 tooltip
                if icons::button(ui, Icon::New, t("新增空白文件 (Ctrl+N)"), true).clicked() {
                    action = Some(Action::New);
                }
                // 「開啟」和旁邊的下拉箭頭同一組：中間不留縫。箭頭展開最近開啟的檔案
                let gap_open = ui.spacing().item_spacing.x;
                ui.spacing_mut().item_spacing.x = 0.0;
                if icons::button(ui, Icon::Open, t("開啟檔案 (Ctrl+O)"), true).clicked() {
                    action = Some(Action::Open);
                }
                let recent_button = icons::dropdown_button(
                    ui,
                    Icon::ChevronDown,
                    t("最近開啟的檔案"),
                    !self.settings.recent_files.is_empty(),
                );
                ui.spacing_mut().item_spacing.x = gap_open;
                menu_popup(
                    ui,
                    &recent_button,
                    egui::PopupCloseBehavior::CloseOnClick,
                    |ui| {
                        ui.set_min_width(260.0);
                        let font = egui::TextStyle::Button.resolve(ui.style());
                        for path in &self.settings.recent_files {
                            let (name, folder) = recent::name_and_folder(path);
                            // 檔名用一般的顏色，後面接淡色的資料夾（太長就留最後一段），滑鼠停上去看完整路徑
                            let mut job = egui::text::LayoutJob::default();
                            job.append(
                                &name,
                                0.0,
                                egui::TextFormat::simple(font.clone(), ui.visuals().text_color()),
                            );
                            if !folder.is_empty() {
                                job.append(
                                    &format!("   {}", recent::shorten_folder(&folder, 44)),
                                    0.0,
                                    egui::TextFormat::simple(
                                        font.clone(),
                                        ui.visuals().weak_text_color(),
                                    ),
                                );
                            }
                            if ui
                                .add(egui::Button::new(job))
                                .on_hover_text(path.as_str())
                                .clicked()
                            {
                                action = Some(Action::OpenRecent(path.clone()));
                            }
                        }
                        ui.separator();
                        if ui.button(t("清除最近開啟的檔案")).clicked() {
                            action = Some(Action::ClearRecent);
                        }
                    },
                );
                if icons::button(ui, Icon::Save, t("儲存 (Ctrl+S)"), true).clicked() {
                    action = Some(Action::Save);
                }
                if icons::button(ui, Icon::SaveAs, t("另存新檔 (Ctrl+Shift+S)"), true).clicked()
                {
                    action = Some(Action::SaveAs);
                }
            }
            1 => {
                // 轉換縮排：有選取只轉選到的行，沒有就轉整份文件；欄寬用這份文件的檔案類型的 Tab 欄數
                let editable = self.doc.terminal.is_none();
                if icons::button(
                    ui,
                    Icon::TabsToSpaces,
                    t("把 Tab 換成空白（依 Tab 欄數；有選取只轉選到的行，否則整份文件）"),
                    editable,
                )
                .clicked()
                {
                    action = Some(Action::ConvertIndent { to_tabs: false });
                }
                if icons::button(
                    ui,
                    Icon::SpacesToTabs,
                    t("把行首縮排的空白換成 Tab（依 Tab 欄數；有選取只轉選到的行，否則整份文件）"),
                    editable,
                )
                .clicked()
                {
                    action = Some(Action::ConvertIndent { to_tabs: true });
                }
                if icons::button(ui, Icon::Reformat, t("排列格式：依檔案類型重排縮排並去掉行尾空白，JSON 重新排版（有選取只處理選到的行，否則整份文件）"), editable).clicked() {
                action = Some(Action::Reformat);
            }
                // 用文字包住選取：常用的（引號、括號、Markdown）一點就套用，也可以自己寫前後兩段文字
                let wrap_button = icons::button(
                    ui,
                    Icon::Surround,
                    t("用文字包住選取的內容（引號、括號、程式碼區塊…）；沒有選取就插入一對"),
                    editable,
                );
                menu_popup(
                    ui,
                    &wrap_button,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        ui.set_min_width(230.0);
                        for preset in wrap_presets() {
                            if ui
                                .button(format!("{}   {}", preset.shown, preset.name))
                                .clicked()
                            {
                                action = Some(Action::Wrap(
                                    preset.prefix.to_owned(),
                                    preset.suffix.to_owned(),
                                ));
                                ui.close();
                            }
                        }
                        if editor_menu::custom_wrap_items(
                            ui,
                            &self.settings.custom_wraps,
                            &mut self.menu_text,
                            &mut action,
                        ) {
                            ui.close();
                        }
                        match editor_menu::pair_fields(
                            ui,
                            &mut self.menu_text.wrap_prefix,
                            &mut self.menu_text.wrap_suffix,
                            t("套用"),
                            Some((&self.settings.custom_wraps, self.menu_text.wrap_editing)),
                            &mut self.menu_text.focus_prefix,
                        ) {
                            Some(editor_menu::PairClick::Apply(prefix, suffix)) => {
                                action = Some(Action::Wrap(prefix, suffix));
                                ui.close();
                            }
                            Some(editor_menu::PairClick::Add(prefix, suffix)) => {
                                action = Some(Action::AddCustomWrap(prefix, suffix));
                            }
                            Some(editor_menu::PairClick::Update(i, prefix, suffix)) => {
                                action = Some(Action::UpdateCustomWrap(i, prefix, suffix));
                            }
                            None => {}
                        }
                    },
                );
            }
            2 => {
                let find_tip = t("尋找與取代 (Ctrl+F，取代 Ctrl+H，在資料夾中尋找 Ctrl+Shift+F)");
                if icons::toggle(ui, Icon::Search, find_tip, self.folder.open).clicked() {
                    action = Some(if self.folder.open {
                        Action::CloseFind
                    } else {
                        Action::Find { replace: false }
                    });
                }
            }
            3 => {
                // 這是「新增終端機」的動作鈕，不是顯示終端機的開關，所以不會有啟用狀態的樣式；
                // 按下去用設定裡的預設終端機，旁邊的下拉清單可以改選別的 shell 來新增
                // 主按鈕和下拉箭頭之間不留縫（間距是放在每個元件「後面」的，所以主按鈕放之前先設成 0、
                // 放完再還原），看起來才是同一組
                let gap = ui.spacing().item_spacing.x;
                if !self.shells.is_empty() {
                    ui.spacing_mut().item_spacing.x = 0.0;
                }
                // Windows：按住 Ctrl 點下去（和 Windows Terminal 一樣）開以系統管理員身分執行的終端機
                let new_tip = t("新增終端機 (Ctrl+Shift+`)；Ctrl+` 在編輯區與各終端機之間切換焦點");
                let new_tip = if cfg!(windows) {
                    format!("{new_tip}\n{}", t("按住 Ctrl 點擊：以系統管理員身分開啟"))
                } else {
                    new_tip.to_owned()
                };
                if icons::button(ui, Icon::Terminal, &new_tip, true).clicked() {
                    action = Some(if cfg!(windows) && ui.input(|i| i.modifiers.ctrl) {
                        Action::NewTerminalElevated(None)
                    } else {
                        Action::NewTerminal
                    });
                }
                ui.spacing_mut().item_spacing.x = gap;
                if !self.shells.is_empty() {
                    // 下拉箭頭的高度和其他工具按鈕一樣（灰底對齊），每一項前面是那個 shell 的圖示
                    let choose = icons::dropdown_button(
                        ui,
                        Icon::ChevronDown,
                        t("選擇 shell 來新增終端機"),
                        true,
                    );
                    let (configured, system) = (
                        self.settings.terminal_shell.clone(),
                        terminal::system_default_shell(),
                    );
                    let ctx = ui.ctx().clone();
                    menu_popup(ui, &choose, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                        no_hover_outline(ui);
                        // 寬度由最寬的那一項決定（放在「更多」面板裡時，可用寬度很大，不限制會被撐到整個視窗寬）
                        let widest =
                            shell_icons::rows_width(ui, self.shells.iter().map(|o| &*o.label));
                        flat_list(ui, |ui| {
                            ui.set_max_width(widest);
                            for option in &self.shells {
                                let selected =
                                    terminal::is_default_shell(option, &configured, &system); // 目前的預設終端機有選取的底色
                                let texture = self.shell_icons.get(&ctx, option);
                                if shell_icons::shell_row(
                                    ui,
                                    texture.as_ref(),
                                    &option.label,
                                    selected,
                                )
                                .clicked()
                                {
                                    // 同樣：按住 Ctrl 選這個 shell，就以系統管理員身分開
                                    action = Some(
                                        if cfg!(windows) && ui.input(|i| i.modifiers.ctrl) {
                                            Action::NewTerminalElevated(Some(option.command.clone()))
                                        } else {
                                            Action::NewTerminalWith(option.command.clone())
                                        },
                                    );
                                    ui.close();
                                }
                            }
                        });
                    });
                }
                // 在終端機執行目前的檔案：存成檔案、而且語言有執行環境規則（Python、shell 腳本），或找得到專案命令才能按
                let can_run = self.can_run(ui.ctx());
                let run_tip = if can_run {
                    t("在終端機執行目前的檔案（用狀態列上的執行環境；有未儲存的修改會先存檔）")
                } else {
                    t(
                        "在終端機執行目前的檔案（要先儲存成檔案，而且是 Python、有 shebang 或副檔名明確的 shell 腳本，或有專案設定檔的專案（Rust、Python、JavaScript…））",
                    )
                };
                ui.spacing_mut().item_spacing.x = 0.0; // 和下拉箭頭同一組：中間不留縫
                if icons::button(ui, Icon::RunFile, run_tip, can_run).clicked() {
                    action = Some(Action::RunFile);
                }
                ui.spacing_mut().item_spacing.x = gap;
                // 旁邊的下拉清單：這個檔案執行時的命令列參數（依檔案記住）
                let args_button = icons::dropdown_button(
                    ui,
                    Icon::ChevronDown,
                    t("設定執行時的命令列參數"),
                    can_run,
                );
                let file_key = self
                    .doc
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let current_args = self
                    .settings
                    .run_args
                    .get(&file_key)
                    .cloned()
                    .unwrap_or_default();
                // 裡面有文字欄：點在欄位上不能收合，只有點到外面（或按 Esc、按「執行」）才關
                menu_popup(
                    ui,
                    &args_button,
                    egui::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        no_hover_outline(ui);
                        ui.label(t("命令列參數（接在檔案後面，交給終端機的 shell 解析）"));
                        let mut text = current_args.clone();
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut text)
                                .desired_width(320.0)
                                .hint_text(t("例如 --port 8080 \"a b\"")),
                        );
                        if field.changed() {
                            action = Some(Action::SetRunArgs(file_key.clone(), text));
                        }
                        let enter =
                            field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui| {
                            if ui.button(t("執行")).clicked() || enter {
                                action = Some(Action::RunFile);
                                ui.close();
                            }
                            if ui
                                .add_enabled(!current_args.is_empty(), egui::Button::new(t("清除")))
                                .clicked()
                            {
                                action = Some(Action::SetRunArgs(file_key.clone(), String::new()));
                            }
                        });
                    },
                );
            }
            4 => {
                let preview_on = self.preview_id().is_some();
                if icons::toggle(ui, Icon::Preview, t("預覽 (Ctrl+Shift+P)"), preview_on).clicked()
                {
                    action = Some(Action::TogglePreview);
                }
            }
            5 => {
                let run = icons::toggle(
                    ui,
                    Icon::Run,
                    t("巨集：執行、設快捷鍵、編輯"),
                    self.macro_open,
                );
                self.macro_anchor = Some(run.rect);
                if run.clicked() {
                    action = Some(Action::ToggleMacroMenu);
                }
                let can_rerun = self.last_macro.is_some();
                if icons::button(ui, Icon::Rerun, t("重新執行上一個巨集 (F5)"), can_rerun).clicked()
                {
                    action = Some(Action::RerunMacro);
                }
                let recording = self.editor.is_recording();
                let (icon, tip) = if recording {
                    (Icon::Stop, t("停止錄製，並把錄下的操作存成巨集"))
                } else {
                    (
                        Icon::Record,
                        t("錄製巨集：記下之後的按鍵與輸入，可重複播放（滑鼠操作不會錄）"),
                    )
                };
                if icons::toggle(ui, icon, tip, recording).clicked() {
                    action = Some(Action::ToggleRecord);
                }
            }
            _ => {
                // 設定：固定在工具列最右邊。按下後展開設定面板（配色、字型、字級）。
                // 面板不用 egui 的 Popup：Popup 與下拉選單共用「同一時間只開一個」的狀態，
                // 面板裡一打開字型下拉，整個面板就被關掉了。所以面板用 Area 畫，自己決定何時關閉。
                let more = icons::toggle(
                    ui,
                    Icon::More,
                    t("設定（配色、字型、字級）"),
                    self.settings_open,
                );
                self.settings_anchor = Some(more.rect);
                if more.clicked() {
                    self.settings_open = !self.settings_open;
                    if self.settings_open {
                        // 使用者可能剛在 themes 資料夾放了新的配色檔
                        self.refresh_schemes();
                        self.refresh_preview_plugins();
                        self.refresh_installed();
                        self.shells = terminal::detect_shells(); // 使用者可能剛裝了新的 shell
                        self.apply_schemes(ui.ctx());
                    }
                }
            }
        }
        action
    }

    // ── 配色 ────────────────────────────────────────────────

    /// 重新讀取 `themes` 資料夾裡的自訂配色（開設定面板時、儲存後都會呼叫）。壞掉的檔案略過並提示。
    fn refresh_schemes(&mut self) {
        self.load_schemes(scheme::themes_dir());
    }

    fn load_schemes(&mut self, dir: Option<PathBuf>) {
        let (custom, messages) = dir.map(|d| scheme::load_custom(&d)).unwrap_or_default();
        self.schemes = scheme::combined(&custom);
        for m in messages {
            self.push(LogKind::Warn, m);
        }
    }

    /// 把目前選的配色套到 egui：淺色、深色各用自己選的；正在編輯的配色蓋過它所屬主題的選擇。
    fn apply_schemes(&self, ctx: &egui::Context) {
        let mut light =
            scheme::pick(&self.schemes, false, self.settings.scheme_name(false)).clone();
        let mut dark = scheme::pick(&self.schemes, true, self.settings.scheme_name(true)).clone();
        if let Some(edit) = &self.scheme_edit {
            if edit.dark {
                dark = edit.clone();
            } else {
                light = edit.clone();
            }
        }
        theme::apply(ctx, &light, &dark);
    }

    /// 開始編輯目前主題（深色或淺色）正在用的配色。
    fn start_scheme_edit(&mut self, ctx: &egui::Context) {
        let dark = ctx.global_style().visuals.dark_mode;
        let current = scheme::pick(&self.schemes, dark, self.settings.scheme_name(dark)).clone();
        self.scheme_edit = Some(current);
        self.settings_open = false;
    }

    /// 編輯中的配色在清單裡原本的樣子（「還原」用）。
    fn original_scheme(&self, edit: &scheme::Scheme) -> scheme::Scheme {
        scheme::pick(&self.schemes, edit.dark, &edit.name).clone()
    }

    /// 儲存正在編輯的自訂配色（寫回原檔）。
    fn save_scheme_edit(&mut self) {
        let Some(edit) = self.scheme_edit.clone() else {
            return;
        };
        let Some(dir) = scheme::themes_dir() else {
            self.push(LogKind::Error, t("找不到設定資料夾，無法儲存配色"));
            return;
        };
        match scheme::save_custom(&dir, &edit) {
            Ok(_) => {
                self.refresh_schemes();
                self.push(LogKind::Info, tf!("已儲存配色「{}」", edit.name));
            }
            Err(e) => self.push(LogKind::Error, tf!("無法儲存配色：{e}", e = e)),
        }
    }

    fn ask_scheme_name(&mut self, text: Option<String>, error: Option<String>) {
        let Some(edit) = &self.scheme_edit else {
            return;
        };
        let text = text.unwrap_or_else(|| tf!("{} 自訂", edit.name));
        let mode = if edit.dark { t("深色") } else { t("淺色") };
        let mut spec = modal::Spec::new(
            t("另存為自訂配色"),
            tf!("為這套{mode}配色取個名字：", mode = mode),
        )
        .button(t("儲存(&S)"), modal::Answer::Yes)
        .button(t("取消(&C)"), modal::Answer::Cancel);
        spec.error = error;
        self.modal =
            Some(Pending::new(spec, Then::SaveSchemeAs).with_input(modal::Input::new(text)));
    }

    /// 把正在編輯的配色以 `name` 另存成自訂配色檔（存在 `dir`），並設為這個主題使用的配色。
    /// 不能與內建配色同名（那樣會分不清），也不會覆蓋另一個自訂配色。
    fn save_scheme_as(&mut self, dir: &std::path::Path, name: &str) -> Result<(), String> {
        let edit = self.scheme_edit.clone().ok_or(t("沒有正在編輯的配色"))?;
        if name.trim().is_empty() {
            return Err(t("名稱不能是空的").to_owned());
        }
        if scheme::builtins()
            .iter()
            .any(|s| s.dark == edit.dark && s.name == name)
        {
            return Err(tf!("「{name}」是內建配色的名稱，請換一個", name = name));
        }
        let mut new = edit.clone();
        new.name = name.to_owned();
        new.builtin = false;
        // 與正在編輯的是同一套自訂配色就寫回原檔；否則一律另開新檔，絕不覆蓋別的配色
        let same_as_edit = !edit.builtin && edit.name == name;
        if !same_as_edit {
            new.path = None;
            let taken = self
                .schemes
                .iter()
                .any(|s| s.dark == edit.dark && !s.builtin && s.name == name);
            if taken {
                return Err(tf!("已經有名為「{name}」的自訂配色", name = name));
            }
        }
        scheme::save_custom(dir, &new).map_err(|e| tf!("無法儲存配色：{e}", e = e))?;
        self.load_schemes(Some(dir.to_path_buf()));
        self.settings.set_scheme_name(edit.dark, name);
        self.mark_settings_dirty();
        self.scheme_edit = None;
        self.push(
            LogKind::Info,
            tf!(
                "已儲存自訂配色「{}」，並設為{}主題的配色",
                name,
                if edit.dark { t("深色") } else { t("淺色") }
            ),
        );
        Ok(())
    }

    /// 配色編輯視窗：每種顏色一個色塊，改了立刻預覽。
    fn scheme_editor(&mut self, ctx: &egui::Context) {
        use scheme::{Group, Role};
        let Some(mut edit) = self.scheme_edit.take() else {
            return;
        };
        let mut open = true;
        let (mut changed, mut save, mut save_as, mut revert) = (false, false, false, false);
        let mode = if edit.dark { t("深色") } else { t("淺色") };
        // 預設開在右側：左邊的編輯區才看得到改色的預覽
        let right = ctx.content_rect().right();
        egui::Window::new(tf!("自訂{}配色：{}", mode, scheme::display_name(&edit.name)))
            .id(egui::Id::unique("scheme_editor"))
            .default_pos(egui::pos2((right - 380.0).max(8.0), 70.0))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                no_hover_outline(ui);
                ui.label(
                    egui::RichText::new(tf!(
                        "這是目前{mode}主題用的配色。改動會立刻預覽，按「儲存」或「另存為」才會留下來。\n要編輯另一種主題的配色，請先在設定面板切換外觀。",
                        mode = mode
                    ))
                    .small()
                    .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for group in Group::ALL {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(group.label()).strong());
                        egui::Grid::new(("scheme_group", group.label())).num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                            for role in Role::ALL.into_iter().filter(|r| r.group() == group) {
                                ui.label(role.label());
                                let c = edit.get(role);
                                let mut rgb = [c.r(), c.g(), c.b()];
                                if ui.color_edit_button_srgb(&mut rgb).changed() {
                                    edit.set(role, egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                                    changed = true;
                                }
                                ui.end_row();
                            }
                        });
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    // 內建配色不能直接覆寫，只能另存；自訂配色可以存回原檔
                    if ui.add_enabled(!edit.builtin, egui::Button::new(t("儲存"))).on_disabled_hover_text(t("內建配色不能覆寫，請用「另存為」")).clicked() {
                        save = true;
                    }
                    if ui.button(t("另存為…")).clicked() {
                        save_as = true;
                    }
                    if ui.button(t("還原")).on_hover_text(t("放棄這次的修改")).clicked() {
                        revert = true;
                    }
                });
            });
        if revert {
            edit = self.original_scheme(&edit);
            changed = true;
        }
        self.scheme_edit = open.then_some(edit);
        if changed || !open {
            self.apply_schemes(ctx); // 視窗關掉：scheme_edit 已清空，會回到清單裡選的配色
        }
        if save {
            self.save_scheme_edit();
        }
        if save_as {
            self.ask_scheme_name(None, None);
        }
    }

    // ── 巨集庫與錄製 ────────────────────────────────────────

    /// `feditor install`／`feditor uninstall`：檢查，沒問題就跳出確認對話框（預設按鈕是「取消」，免得使用者剛好在按 Enter 時誤動）。
    /// 檢查沒過、或安裝的內容和已安裝的一樣，直接回覆對方，不打擾使用者。
    fn begin_install(&mut self, request: single_instance::InstallRequest) {
        let single_instance::InstallRequest {
            kind,
            name,
            content,
            remove,
            reply,
            expired,
        } = request;
        if remove {
            self.begin_remove(kind, &name, Some(reply), Some(expired));
            return;
        }
        let Some(dir) = kind.dir() else {
            let _ = reply.send(Err(t("找不到使用者的設定資料夾，沒有安裝").to_owned()));
            return;
        };
        let plan = match ext_install::plan(kind, &name, &content, &dir) {
            Ok(plan) => plan,
            Err(e) => {
                self.push(LogKind::Error, tf!("沒有安裝{}：{}", kind.label(), e));
                let _ = reply.send(Err(tf!("{}檢查沒過，沒有安裝：{}", kind.label(), e)));
                return;
            }
        };
        if plan.existing == ext_install::Existing::Same {
            let _ = reply.send(Ok(tf!("已經安裝了（內容相同）：{}", plan.path.display())));
            return;
        }
        let overwrite = plan.existing == ext_install::Existing::Different;
        let mut message = String::new();
        message.push_str(&if overwrite {
            tf!("要安裝的位置已經有同名的檔案，安裝會覆蓋它：\n{}", plan.path.display())
        } else {
            tf!("會新增這個檔案：\n{}", plan.path.display())
        });
        let stem = plan.path.file_stem().unwrap_or_default().to_string_lossy();
        if kind == ext_install::Kind::Project && project_rules::is_builtin(&stem) {
            message.push_str("\n\n");
            message.push_str(t("這個檔名和內建的規則相同，安裝後會整份取代內建的規則。"));
        }
        let spec = modal::Spec::new(tf!("要安裝這個{}嗎？", kind.label()), message)
            .note(t("這是外部程式（例如 AI 程式助理）要求安裝的，請看過內容再按「安裝」。"));
        let file_name = plan.path.file_name().unwrap_or_default().to_string_lossy();
        let spec = with_file_content(spec, kind, &file_name, &plan.content, self.settings.view.syntax)
            .button(t("取消(&C)"), modal::Answer::Cancel)
            .button(if overwrite { t("覆蓋並安裝(&O)") } else { t("安裝(&I)") }, modal::Answer::Yes);
        self.modal = Some(Pending::new(
            spec,
            Then::InstallExtension(Box::new(InstallJob {
                action: JobAction::Install(plan),
                reply: Some(reply),
                expired: Some(expired),
            })),
        ));
    }

    /// 要移除一個裝進設定資料夾的檔案：跳出確認對話框（預設按鈕是「取消」）。`reply` 是等著的 `feditor uninstall`，
    /// 從設定面板按的移除沒有人在等（`None`）。找不到那個檔案就直接回覆對方，不打擾使用者。
    fn begin_remove(
        &mut self,
        kind: ext_install::Kind,
        name: &str,
        reply: Option<std::sync::mpsc::Sender<Result<String, String>>>,
        expired: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) {
        let tell = |result: Result<String, String>| {
            if let Some(tx) = &reply {
                let _ = tx.send(result);
            }
        };
        let Some(dir) = kind.dir() else {
            tell(Err(t("找不到使用者的設定資料夾，沒有移除").to_owned()));
            return;
        };
        // 語法檔：除了檔名（主檔名），也可以用檔案類型的名稱（下拉清單裡看到的）
        let mut name = name.to_owned();
        if kind == ext_install::Kind::Syntax && !ext_install::list(kind, &dir).contains(&name) {
            let lower = name.to_lowercase();
            let by_language = syntax::all_languages()
                .into_iter()
                .find(|l| l.name.to_lowercase() == lower)
                .and_then(|l| syntax::user_language_file(l.name));
            if let Some(stem) = by_language {
                name = stem;
            }
        }
        let plan = match ext_install::plan_remove(kind, &name, &dir) {
            Ok(plan) => plan,
            Err(e) => {
                self.push(LogKind::Warn, tf!("沒有移除{}：{}", kind.label(), e));
                tell(Err(tf!("沒有移除{}：{}", kind.label(), e)));
                return;
            }
        };
        let message = tf!("會刪除這個檔案：\n{}", plan.path.display());
        let mut spec = modal::Spec::new(tf!("要移除這個{}嗎？", kind.label()), message);
        if reply.is_some() {
            spec = spec.note(t("這是外部程式（例如 AI 程式助理）要求移除的，請確認再按「移除」。"));
        }
        let file_name = plan.path.file_name().unwrap_or_default().to_string_lossy();
        let spec = with_file_content(spec, kind, &file_name, &plan.content, self.settings.view.syntax)
            .button(t("取消(&C)"), modal::Answer::Cancel)
            .button(t("移除(&R)"), modal::Answer::Yes);
        self.modal = Some(Pending::new(
            spec,
            Then::InstallExtension(Box::new(InstallJob {
                action: JobAction::Remove(plan),
                reply,
                expired,
            })),
        ));
    }

    /// 使用者回答了安裝或移除的對話框：同意就動檔案並更新畫面，結果回覆給等著的指令。
    fn finish_install(&mut self, job: InstallJob, answer: modal::Answer, ctx: &egui::Context) {
        let kind = job.kind();
        let removing = job.removing();
        if job.is_expired() {
            self.push(LogKind::Info, t("要求已逾時，沒有變更").to_owned());
            return;
        }
        if answer != modal::Answer::Yes {
            if removing {
                self.push(LogKind::Info, tf!("已取消移除{}", kind.label()));
                job.tell(Err(t("使用者沒有同意移除").to_owned()));
            } else {
                self.push(LogKind::Info, tf!("已取消安裝{}", kind.label()));
                job.tell(Err(t("使用者沒有同意安裝").to_owned()));
            }
            return;
        }
        let result = match &job.action {
            JobAction::Install(plan) => ext_install::write(plan),
            JobAction::Remove(plan) => ext_install::remove(plan),
        };
        match result {
            Ok(path) => {
                self.after_extension_change(kind, ctx);
                let done = if removing {
                    tf!("已移除{}：{}（{}）", kind.label(), path.display(), kind.after_remove())
                } else {
                    tf!("已安裝{}：{}（{}）", kind.label(), path.display(), kind.after_install())
                };
                self.push(LogKind::Info, done.clone());
                job.tell(Ok(done));
            }
            Err(e) => {
                let failed = if removing {
                    tf!("無法移除{}：{}", kind.label(), e)
                } else {
                    tf!("無法安裝{}：{}", kind.label(), e)
                };
                self.push(LogKind::Error, failed.clone());
                job.tell(Err(failed));
            }
        }
    }

    /// 安裝或移除了一個檔案之後，立刻重新載入那一類，不用重開 FEditor。
    fn after_extension_change(&mut self, kind: ext_install::Kind, ctx: &egui::Context) {
        match kind {
            ext_install::Kind::Macro => self.refresh_macros(),
            ext_install::Kind::Preview => self.refresh_preview_plugins(),
            // 語法檔：重新載入全部自訂語言，已經開著的文件下一幀就會用新的上色
            ext_install::Kind::Syntax => {
                for message in syntax::load_user_languages(syntax::syntax_dir().as_deref()) {
                    self.push(LogKind::Error, message);
                }
            }
            // 配色：重新讀資料夾；正在用的配色被移除時，主題退回預設配色
            ext_install::Kind::Theme => {
                self.refresh_schemes();
                self.apply_schemes(ctx);
            }
            // 專案命令規則：重讀全部規則並丟掉之前的搜尋結果，執行環境清單下一幀就會重找
            ext_install::Kind::Project => self.load_project_rules(),
        }
        self.refresh_installed();
    }

    /// 重新列出各類已安裝的檔案（設定面板的移除清單用）。
    fn refresh_installed(&mut self) {
        for kind in ext_install::Kind::ALL {
            self.installed_ext[kind.index()] = kind
                .dir()
                .map(|d| ext_install::list(kind, &d))
                .unwrap_or_default();
        }
        self.examples = example_pack::check(&|kind| kind.dir());
    }

    /// 套用範例：把「範例」頁列為會套用的檔案放進設定資料夾，並立刻重新載入那幾類。
    fn apply_examples(&mut self, dir_of: example_pack::DirOf<'_>, ctx: &egui::Context) {
        let (done, failed) = example_pack::apply(dir_of);
        for kind in ext_install::Kind::ALL {
            if done.iter().any(|(k, _)| *k == kind) {
                self.after_extension_change(kind, ctx);
            }
        }
        for e in failed {
            self.push(LogKind::Error, tf!("無法套用範例：{}", e));
        }
        if done.is_empty() {
            // 打開面板之後檔案才出現：重新列出，畫面才會和實際一致
            self.refresh_installed();
        } else {
            let names: Vec<String> = done
                .iter()
                .filter_map(|(_, p)| Some(p.file_name()?.to_string_lossy().into_owned()))
                .collect();
            self.push(LogKind::Info, tf!("已套用範例：{}", names.join(", ")));
        }
    }

    /// 「範例」頁：列出會套用哪些範例、哪些因為已經有了而略過，按一個鈕全部套用。
    fn examples_page(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        group_title(ui, t("範例"));
        let (apply, skip): (Vec<_>, Vec<_>) = self.examples.iter().partition(|e| e.skip.is_none());
        let label = if apply.is_empty() {
            t("沒有要套用的範例").to_owned()
        } else {
            tf!("套用 {} 個範例", apply.len())
        };
        if ui
            .add_enabled(!apply.is_empty(), egui::Button::new(label))
            .on_hover_text(t("放進設定資料夾，立刻生效；不會覆蓋已經有的檔案"))
            .clicked()
        {
            action = Some(Action::ApplyExamples);
        }
        for (title, entries) in [(t("會套用"), apply), (t("略過（已經有了）"), skip)] {
            if entries.is_empty() {
                continue;
            }
            ui.add_space(8.0);
            group_title(ui, title);
            egui::Grid::new(("settings_examples", title))
                .num_columns(3)
                .min_col_width(78.0)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    for entry in entries {
                        let weak = ui.visuals().weak_text_color();
                        ui.label(entry.example.kind.label());
                        if ui
                            .link(entry.example.file)
                            .on_hover_text(t("看完整的檔案內容"))
                            .clicked()
                        {
                            action = Some(Action::ShowExample(entry.example));
                        }
                        let note = entry.skip.as_deref().unwrap_or(entry.example.about());
                        ui.label(egui::RichText::new(note).color(weak))
                            .on_hover_text(entry.example.about());
                        ui.end_row();
                    }
                });
        }
        action
    }

    /// 設定面板裡某一類已安裝的檔案：每個一列，右邊一個移除鈕（按了先跳確認對話框）。要放在 `settings_grid` 裡面。
    fn installed_rows(&self, ui: &mut egui::Ui, kind: ext_install::Kind) -> Option<Action> {
        let mut action = None;
        for name in &self.installed_ext[kind.index()] {
            form_row(ui, "", |ui| {
                ui.label(name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::small_button(ui, Icon::Clear, &tf!("移除這個{}", kind.label()), true).clicked() {
                        action = Some(Action::RemoveExtension(kind, name.clone()));
                    }
                });
            });
        }
        action
    }
    /// 重新掃描巨集資料夾。
    fn refresh_macros(&mut self) {
        self.macros = macro_lib::macros_dir()
            .map(|d| macro_lib::scan(&d))
            .unwrap_or_default();
    }

    fn toggle_record(&mut self) {
        if !self.editor.is_recording() {
            self.editor.start_recording();
            self.push(
                LogKind::Info,
                t("開始錄製巨集：之後的按鍵與輸入都會記下來（滑鼠操作不會）。再按一次錄製鈕結束"),
            );
            return;
        }
        let Some(source) = self.editor.stop_recording() else {
            self.push(LogKind::Info, t("沒有錄到任何操作"));
            return;
        };
        if macro_lib::macros_dir().is_none() {
            // 沒有設定資料夾可存：把原始碼開在新分頁，讓使用者自己決定存哪裡
            let mut doc = Document::new();
            doc.buffer = feditor_core::Buffer::from_text(&source);
            self.tabs.push(&mut self.doc, &mut self.editor, doc);
            self.tab_changed();
            self.push(
                LogKind::Warn,
                t("找不到設定資料夾，錄好的巨集開在新分頁，請自行另存"),
            );
            return;
        }
        // 先問名稱再存檔（按「放棄」就不存）
        self.ask_recording_name(source, None, None);
    }

    fn run_macro_entry(&mut self, i: usize) {
        if let Some(path) = self.macros.get(i).map(|m| m.path.clone()) {
            self.run_macro_if_applicable(path);
        }
    }

    /// 執行巨集庫裡的巨集：它限定了檔案類型（`@lang`）而目前的檔案不是那種類型時，不執行並說明原因。
    /// 不在巨集庫裡的檔案（「從檔案執行」選的）沒有適用範圍，照常執行。
    fn run_macro_if_applicable(&mut self, path: PathBuf) {
        let lang = self.doc_lang();
        if let Some(entry) = self
            .macros
            .iter()
            .find(|m| m.path == path)
            .filter(|m| !m.applies_to(lang))
        {
            let message = tf!(
                "巨集「{}」只適用於 {}，目前的檔案不是",
                entry.name,
                entry.langs.join(", ")
            );
            self.push(LogKind::Warn, message);
            return;
        }
        self.run_macro_file(path);
    }

    fn delete_macro(&mut self, i: usize) {
        let Some(entry) = self.macros.get(i) else {
            return;
        };
        let spec = modal::Spec::new(
            t("刪除巨集"),
            tf!("確定要刪除巨集「{}」嗎？檔案會被刪除。", entry.name),
        )
        .button(t("刪除(&D)"), modal::Answer::Yes)
        .button(t("取消(&C)"), modal::Answer::Cancel);
        self.modal = Some(Pending::new(spec, Then::DeleteMacro(i)));
    }

    fn do_delete_macro(&mut self, i: usize) {
        let Some(entry) = self.macros.get(i).cloned() else {
            return;
        };
        match std::fs::remove_file(&entry.path) {
            Ok(()) => self.push(LogKind::Info, tf!("已刪除巨集 {}", entry.name)),
            Err(e) => self.push(
                LogKind::Error,
                tf!("無法刪除 {}：{}", entry.path.display(), e),
            ),
        }
        self.refresh_macros();
    }

    fn open_macro_dir(&mut self) {
        self.open_folder(macro_lib::macros_dir());
    }

    /// 用系統的檔案管理員開啟資料夾（不存在就先建立）。
    fn open_folder(&mut self, dir: Option<PathBuf>) {
        let Some(dir) = dir else {
            self.push(LogKind::Warn, t("找不到設定資料夾"));
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.push(LogKind::Error, tf!("無法建立 {}：{}", dir.display(), e));
            return;
        }
        let opener = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(e) = std::process::Command::new(opener).arg(&dir).spawn() {
            self.push(LogKind::Error, tf!("無法開啟 {}：{}", dir.display(), e));
        }
    }

    /// 內建的全域快捷鍵：巨集不能用，不然永遠觸發不到。
    fn builtin_shortcuts() -> [egui::KeyboardShortcut; 16] {
        [
            NEW,
            OPEN,
            SAVE,
            SAVE_AS,
            FIND,
            REPLACE,
            UNDO,
            REDO,
            REDO_Y,
            CLOSE_TAB,
            RERUN,
            FIND_NEXT,
            FIND_PREV,
            NEXT_TAB,
            PREV_TAB,
            FIND_IN_FILES,
        ]
    }

    /// 替第 `i` 支巨集設定（或拿掉）快捷鍵：改寫檔案開頭的 `@shortcut`。
    fn set_macro_shortcut(&mut self, i: usize, shortcut: Option<egui::KeyboardShortcut>) {
        let Some(entry) = self.macros.get(i).cloned() else {
            return;
        };
        if let Some(sc) = shortcut {
            let same = |a: &egui::KeyboardShortcut| {
                a.logical_key == sc.logical_key && a.modifiers == sc.modifiers
            };
            if Self::builtin_shortcuts().iter().any(same) {
                self.push(
                    LogKind::Warn,
                    tf!("{} 是內建快捷鍵，請換一個", macro_lib::format_shortcut(&sc)),
                );
                return;
            }
            if let Some(other) = self
                .macros
                .iter()
                .enumerate()
                // 適用範圍沒有重疊的巨集（Rust 專用的和 Python 專用的）可以共用同一個快捷鍵
                .find(|(j, m)| {
                    *j != i
                        && m.shortcut.as_ref().is_some_and(same)
                        && macro_lib::scopes_overlap(&entry.langs, &m.langs)
                })
            {
                self.push(
                    LogKind::Warn,
                    tf!(
                        "{} 已經是巨集「{}」的快捷鍵，請換一個",
                        macro_lib::format_shortcut(&sc),
                        other.1.name
                    ),
                );
                return;
            }
        }
        let text = shortcut.as_ref().map(macro_lib::format_shortcut);
        let result = std::fs::read_to_string(&entry.path).and_then(|src| {
            std::fs::write(
                &entry.path,
                macro_lib::set_header_shortcut(&src, text.as_deref()),
            )
        });
        match result {
            Ok(()) => {
                let msg = match &text {
                    Some(t) => tf!("巨集「{}」的快捷鍵設為 {}", entry.name, t),
                    None => tf!("已清除巨集「{}」的快捷鍵", entry.name),
                };
                self.push(LogKind::Info, msg);
            }
            Err(e) => self.push(
                LogKind::Error,
                tf!("無法更新 {}：{}", entry.path.display(), e),
            ),
        }
        self.refresh_macros();
    }

    /// 正在等使用者按下新的快捷鍵：吃掉這個畫面的按鍵事件，Esc 取消、Delete 清除。
    fn capture_shortcut(&mut self, ctx: &egui::Context) {
        let Some(i) = self.capturing_shortcut else {
            return;
        };
        let pressed = ctx.input(|inp| {
            inp.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !macro_lib::is_modifier_key(*key) => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = pressed else {
            return;
        };
        ctx.input_mut(|inp| {
            inp.events
                .retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
        });
        self.capturing_shortcut = None;
        match key {
            egui::Key::Escape => {}
            egui::Key::Delete | egui::Key::Backspace if mods == egui::Modifiers::NONE => {
                self.set_macro_shortcut(i, None);
            }
            _ => {
                let sc = egui::KeyboardShortcut::new(mods, key);
                if macro_lib::parse_shortcut(&macro_lib::format_shortcut(&sc)).is_some() {
                    self.set_macro_shortcut(i, Some(sc));
                } else {
                    self.push(
                        LogKind::Warn,
                        t("快捷鍵要有 Ctrl 或 Alt（功能鍵 F1–F12 除外），單獨的字母鍵是打字用的"),
                    );
                }
            }
        }
    }

    /// 巨集面板裡的一列：執行、名稱、適用的檔案類型、快捷鍵、編輯、刪除。`applicable` 為假（適用別種檔案）時不能執行。
    fn macro_row(
        &self,
        ui: &mut egui::Ui,
        i: usize,
        applicable: bool,
        shortcut_width: f32,
    ) -> Option<Action> {
        let entry = &self.macros[i];
        let mut action = None;
        ui.horizontal(|ui| {
            tight_buttons(ui);
            let run_tip = if applicable {
                t("執行這支巨集").to_owned()
            } else {
                tf!(
                    "這支巨集只適用於 {}，目前的檔案不是",
                    entry.langs.join(", ")
                )
            };
            if icons::small_button(ui, Icon::Run, &run_tip, applicable).clicked() {
                action = Some(Action::RunMacroEntry(i));
            }
            ui.add_space(4.0);
            // 名稱雙按也可以重新命名
            let name = ui
                .add(egui::Label::new(&entry.name).sense(egui::Sense::click()))
                .on_hover_text(t("雙按重新命名"));
            if name.double_clicked() {
                action = Some(Action::RenameMacro(i));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::small_button(ui, Icon::Clear, t("刪除這支巨集"), true).clicked() {
                    action = Some(Action::DeleteMacro(i));
                }
                if icons::small_button(ui, Icon::Rename, t("重新命名這支巨集"), true).clicked()
                {
                    action = Some(Action::RenameMacro(i));
                }
                if icons::small_button(ui, Icon::Edit, t("編輯原始碼（開在新分頁）"), true)
                    .clicked()
                {
                    action = Some(Action::EditMacro(i));
                }
                let capturing = self.capturing_shortcut == Some(i);
                let tip = t("設定快捷鍵：點一下再按下組合鍵（Esc 取消、Delete 清除）");
                if icons::small_toggle(ui, Icon::Keyboard, tip, capturing, true).clicked() {
                    action = Some(Action::CaptureShortcut(i));
                }
                let label = if capturing {
                    t("請按下快捷鍵…").to_owned()
                } else {
                    entry
                        .shortcut
                        .as_ref()
                        .map(macro_lib::format_shortcut)
                        .unwrap_or_default()
                };
                // 快捷鍵文字放在固定寬度的欄位裡（靠右）：每一列的欄位一樣寬，右邊的圖示與左邊的下拉清單才會上下對齊
                ui.allocate_ui_with_layout(
                    egui::vec2(shortcut_width, ui.spacing().interact_size.y),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        // 文字再短，這一欄也要佔滿寬度（只靠 allocate 給的大小，欄位會縮成文字的寬度）
                        ui.set_min_width(shortcut_width);
                        ui.label(egui::RichText::new(label).color(ui.visuals().weak_text_color()));
                    },
                );
                // 適用的檔案類型：直接顯示成下拉清單，目前的選擇就寫在上面（沒限定就是「所有檔案」）；
                // 清單裡勾選目前支援的檔案類型，可以多選，勾選後立刻存進檔頭的 `@lang`，清單不關
                let current = if entry.langs.is_empty() {
                    t("所有檔案").to_owned()
                } else {
                    entry.langs.join(", ")
                };
                egui::ComboBox::from_id_salt(("macro_types", i))
                    .icon(icons::combo_chevron)
                    .width(MACRO_TYPES_WIDTH)
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .selected_text(current)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show_ui(ui, |ui| {
                        flat_list(ui, |ui| {
                            if let Some(a) = Self::macro_types_menu(ui, i, &entry.langs) {
                                action = Some(a);
                            }
                        })
                    })
                    .response
                    .on_hover_text(t(
                        "這支巨集適用的檔案類型：勾選目前支援的類型，可以多選；都不勾就是所有檔案",
                    ));
            });
        });
        action
    }

    /// 巨集面板：執行、設快捷鍵、編輯、刪除。
    fn macro_panel(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        no_hover_outline(ui);
        if self.macros.is_empty() {
            ui.set_min_width(380.0);
            ui.label(
                egui::RichText::new(t(
                    "還沒有巨集。按工具列的錄製鈕錄一個，或把 .js 檔放進巨集資料夾。",
                ))
                .color(ui.visuals().weak_text_color()),
            );
        }
        // 適用於目前檔案的（通用的、和限定了這種檔案類型的）在最上面；限定了別種檔案類型的收在下面，
        // 不會因為換了檔案就找不到，照樣能改名、改適用範圍、刪除
        // 快捷鍵欄的寬度：所有巨集裡最寬的快捷鍵（或「請按下快捷鍵…」）決定，每一列都用同一個寬度，欄位才對得齊
        let font = egui::TextStyle::Body.resolve(ui.style());
        let text_width = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        };
        let shortcut_width = self
            .macros
            .iter()
            .filter_map(|m| m.shortcut.as_ref().map(macro_lib::format_shortcut))
            .chain([t("請按下快捷鍵…").to_owned()])
            .map(|s| text_width(&s))
            .fold(0.0, f32::max)
            + 2.0;
        // 面板寬度：由內容決定，不讓每一列的靠右排列撐滿到畫面邊緣（名稱和下拉清單之間會空出一大段）。
        // 一列 = 執行鈕 + 名稱 + 檔案類型下拉 + 快捷鍵欄 + 四個小圖示（含間距與「其他檔案類型」的縮排）；
        // 下面那排按鈕也要放得下
        let names_width = self
            .macros
            .iter()
            .map(|m| text_width(&m.name))
            .fold(0.0, f32::max);
        let rows_width = names_width + shortcut_width + MACRO_TYPES_WIDTH + 174.0;
        let padding = ui.spacing().button_padding.x * 2.0;
        let footer_labels = [
            t("從檔案執行…"),
            t("開啟巨集資料夾"),
            t("查看快捷鍵"),
            t("巨集說明文件"),
        ];
        let footer_width = footer_labels
            .iter()
            .map(|s| text_width(s) + padding)
            .sum::<f32>()
            + ui.spacing().item_spacing.x * 3.0;
        ui.set_width(rows_width.max(footer_width).max(260.0));
        let lang = self.doc_lang();
        let (here, elsewhere): (Vec<usize>, Vec<usize>) =
            (0..self.macros.len()).partition(|&i| self.macros[i].applies_to(lang));
        for i in here {
            if let Some(a) = self.macro_row(ui, i, true, shortcut_width) {
                action = Some(a);
            }
        }
        if !elsewhere.is_empty() {
            egui::CollapsingHeader::new(
                egui::RichText::new(tf!("其他檔案類型的巨集（{}）", elsewhere.len()))
                    .color(ui.visuals().weak_text_color()),
            )
            .id_salt("macros_elsewhere")
            .default_open(false)
            .show(ui, |ui| {
                for i in elsewhere {
                    if let Some(a) = self.macro_row(ui, i, false, shortcut_width) {
                        action = Some(a);
                    }
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(t("從檔案執行…")).clicked() {
                action = Some(Action::RunMacro);
            }
            if ui.button(t("開啟巨集資料夾")).clicked() {
                action = Some(Action::OpenMacroDir);
            }
            if ui
                .button(t("查看快捷鍵"))
                .on_hover_text(t("列出內建的快捷鍵，以及已經設給巨集的快捷鍵"))
                .clicked()
            {
                action = Some(Action::ShowShortcuts);
            }
            if ui
                .button(t("巨集說明文件"))
                .on_hover_text(t(
                    "在瀏覽器開啟巨集的說明文件：巨集庫、錄製、快捷鍵與 JavaScript API",
                ))
                .clicked()
            {
                action = Some(Action::OpenMacroDocs);
            }
        });
        action
    }

    /// 在巨集按鈕下方展開巨集面板；點到面板與按鈕以外的地方、或按 Esc 關閉。
    fn show_macro_area(&mut self, ctx: &egui::Context, action: &mut Option<Action>) {
        let Some(anchor) = self.macro_anchor else {
            return;
        };
        // 「適用的檔案類型」下拉清單開著時，點清單的項目在面板外面：不能因此把面板關掉（要在畫面開始時就記下來）
        let dropdown_open = egui::Popup::is_any_open(ctx);
        let shown = egui::Area::new(egui::Id::unique("macro_area"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_TOP)
            .fixed_pos(egui::pos2(anchor.left(), anchor.bottom() + 4.0))
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .show(ui, |ui| self.macro_panel(ui))
                    .inner
            });
        if let Some(a) = shown.inner {
            *action = Some(a);
        }
        let panel_rect = shown.response.rect;
        let (clicked, pointer, escape) = ctx.input(|i| {
            (
                i.pointer.any_click(),
                i.pointer.interact_pos(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        let clicked_outside =
            clicked && pointer.is_some_and(|p| !panel_rect.contains(p) && !anchor.contains(p));
        // 等著按快捷鍵時，Esc 是「取消設定」，不要連面板一起關掉
        if (clicked_outside || escape) && self.capturing_shortcut.is_none() && !dropdown_open {
            self.macro_open = false;
        }
    }

    // ── 尋找面板：資料夾範圍與結果 ──────────────────────────

    /// Ctrl+Shift+F：用資料夾範圍開啟尋找面板；面板已經是資料夾範圍就關掉。
    fn toggle_folder_search(&mut self, ctx: &egui::Context) {
        if self.folder.open && self.folder.folder {
            self.close_find(ctx);
        } else {
            self.open_search(ctx, Some(true), false);
        }
    }

    /// 開好的檔案跳到指定的行、欄（從 1 起算；超出範圍就停在最後）。
    fn goto_position(&mut self, target: &cli::Target) {
        let Some(line) = target.line else { return };
        let Some((pane, i)) = self.find_open_path(&target.path) else {
            return;
        };
        self.focus_pane(pane);
        self.switch_tab(i);
        let buf = &mut self.doc.buffer;
        let line = (line - 1).min(buf.line_count().saturating_sub(1));
        let col = target
            .col
            .map_or(0, |c| c - 1)
            .min(buf.line_len_chars(line));
        let pos = buf.line_start(line) + col;
        self.editor.set_caret(buf, pos, false);
        self.editor.scroll_to_caret = true;
    }

    /// 打開搜尋結果第 `i` 筆：開啟（或切到）那個檔案，選取符合的文字並捲到可見處。
    fn goto_hit(&mut self, i: usize) {
        let Some(hit) = self.folder.hits.get(i).cloned() else {
            return;
        };
        self.folder.selected = Some(i);
        self.folder.scroll_to = Some((i, false));
        // 目前文件範圍的結果就在目前這份文件裡，不用再開檔
        if !self.folder.text_scope {
            self.open_path(&hit.path);
            // 檔案開失敗（open_path 已經記錄原因）：目前文件不是那個檔案就不要亂選
            let same = self
                .doc
                .path
                .as_deref()
                .is_some_and(|p| p.canonicalize().ok() == hit.path.canonicalize().ok());
            if !same {
                return;
            }
        }
        let buf = &self.doc.buffer;
        let line = hit.line.min(buf.line_count().saturating_sub(1));
        let start = buf.line_start(line);
        let len = buf.line_len_chars(line);
        let (a, b) = (hit.range.start.min(len), hit.range.end.min(len));
        self.select_chars(start + a..start + b);
        // 讓編輯區把那一筆標出來並捲到可見處（開檔會清掉搜尋狀態，所以要在開檔之後設）
        self.find.current_chars = Some(start + a..start + b);
        self.find.reveal = true;
    }

    /// 安裝或移除第 `skill` 個內建的 Agent skill（[`agent_skill::SKILLS`] 的索引）。`agent` 是
    /// [`agent_skill::AGENTS`] 的索引；`None` 讓使用者挑一個資料夾（skill 會放在那個資料夾底下以它的名稱命名的資料夾）。
    fn skill_install(
        &mut self,
        skill: usize,
        agent: Option<usize>,
        install: bool,
        ctx: &egui::Context,
    ) {
        match agent {
            Some(i) => {
                let Some(a) = agent_skill::AGENTS.get(i) else {
                    return;
                };
                let Some(dir) = a.skills_dir() else {
                    self.push(LogKind::Error, t("找不到使用者的家目錄").to_owned());
                    return;
                };
                self.skill_install_to(skill, a.name.to_owned(), dir, install);
            }
            None => {
                let title = if install {
                    t("選擇要安裝 skill 的資料夾")
                } else {
                    t("選擇要移除 skill 的資料夾")
                };
                let request = file_dialog::Request {
                    title: title.to_owned(),
                    dir: None,
                    kind: file_dialog::Kind::Folder,
                };
                self.pick_paths(request, AfterPick::Skill { skill, install }, ctx);
            }
        }
    }

    /// 把第 `skill` 個 skill 裝進 `skills_dir`（或從那裡移除）；`target` 是通知裡顯示的對象名稱。
    fn skill_install_to(
        &mut self,
        skill: usize,
        target: String,
        skills_dir: PathBuf,
        install: bool,
    ) {
        let Some(skill) = agent_skill::SKILLS.get(skill) else {
            return;
        };
        let file = agent_skill::skill_file(skill, &skills_dir);
        if install {
            match agent_skill::install(skill, &skills_dir) {
                Ok(file) => self.show_notice(
                    t("已安裝 skill"),
                    tf!(
                        "已把 {} skill 安裝到：\n{}\n\n{} 要重新啟動（或開新的對話）才會載入新的 skill。",
                        skill.name,
                        file.display(),
                        target
                    ),
                ),
                Err(e) => self.push(LogKind::Error, tf!("無法安裝 skill：{}", e)),
            }
        } else {
            match agent_skill::remove(skill, &skills_dir) {
                Ok(true) => self.show_notice(
                    t("已移除 skill"),
                    tf!("已移除：{}", file.display()),
                ),
                Ok(false) => self.show_notice(
                    t("已移除 skill"),
                    tf!("{} 沒有安裝 FEditor 的 {} skill", target, skill.name),
                ),
                Err(e) => self.push(LogKind::Error, tf!("無法移除 skill：{}", e)),
            }
        }
    }

    /// 一次更新所有「已安裝但過期」的 skill，最後用一個通知列出結果。
    fn skill_update_all(&mut self) {
        let mut done = Vec::new();
        for (si, ai) in agent_skill::outdated() {
            let (skill, agent) = (&agent_skill::SKILLS[si], &agent_skill::AGENTS[ai]);
            let Some(dir) = agent.skills_dir() else {
                continue;
            };
            match agent_skill::install(skill, &dir) {
                Ok(_) => done.push(format!("{} → {}", skill.name, agent.name)),
                Err(e) => self.push(LogKind::Error, tf!("無法安裝 skill：{}", e)),
            }
        }
        if !done.is_empty() {
            self.show_notice(
                t("已更新 skill"),
                tf!(
                    "已更新：\n{}\n\n各助理要重新啟動（或開新的對話）才會載入新的 skill。",
                    done.join("\n")
                ),
            );
        }
    }

    /// 「Skill」頁：把隨 FEditor 發布的 Agent skill 裝到各個 AI 程式助理，或指定的資料夾；每個 skill 一組。
    fn skill_page(&self, ui: &mut egui::Ui) -> Option<Action> {
        use agent_skill::State;
        let mut action = None;
        let outdated = agent_skill::outdated().len();
        if ui
            .add_enabled(outdated > 0, egui::Button::new(t("全部更新")))
            .on_hover_text(if outdated > 0 {
                tf!("把 {} 個過期的 skill 一次更新", outdated)
            } else {
                t("所有已安裝的 skill 都是最新的").to_owned()
            })
            .clicked()
        {
            action = Some(Action::SkillUpdateAll);
        }
        ui.add_space(8.0);
        for (si, skill) in agent_skill::SKILLS.iter().enumerate() {
            if si > 0 {
                ui.add_space(8.0);
            }
            group_title(ui, skill.name);
            ui.label(egui::RichText::new(skill.summary()).color(ui.visuals().weak_text_color()));
            ui.add_space(4.0);
            settings_grid(ui, &format!("settings_skill_{si}"), |ui| {
                for (i, agent) in agent_skill::AGENTS.iter().enumerate() {
                    form_row(ui, agent.name, |ui| {
                        let dir = agent.skills_dir();
                        let state = dir
                            .as_deref()
                            .map(|d| agent_skill::state(skill, d))
                            .unwrap_or(State::Missing);
                        let detected = agent.detected();
                        let status = match state {
                            State::Current => t("已安裝"),
                            State::Outdated => t("已安裝（內容不同，可以更新）"),
                            State::Foreign => t("有同名的其他檔案"),
                            State::Missing if detected => t("尚未安裝"),
                            State::Missing => t("沒有偵測到"),
                        };
                        let path = dir
                            .map(|d| agent_skill::skill_file(skill, &d).display().to_string())
                            .unwrap_or_default();
                        ui.spacing_mut().item_spacing.x = BUTTON_GAP;
                        let can_install = detected && state != State::Foreign;
                        let label = if state == State::Outdated {
                            t("更新")
                        } else {
                            t("安裝")
                        };
                        if ui
                            .add_enabled(can_install && state != State::Current, egui::Button::new(label))
                            .on_hover_text(&path)
                            .clicked()
                        {
                            action = Some(Action::SkillInstall(si, Some(i), true));
                        }
                        let can_remove = matches!(state, State::Current | State::Outdated);
                        if ui
                            .add_enabled(can_remove, egui::Button::new(t("移除")))
                            .on_hover_text(&path)
                            .clicked()
                        {
                            action = Some(Action::SkillInstall(si, Some(i), false));
                        }
                        ui.label(egui::RichText::new(status).color(ui.visuals().weak_text_color()));
                    });
                }
                form_row(ui, t("指定資料夾"), |ui| {
                    ui.spacing_mut().item_spacing.x = BUTTON_GAP;
                    if ui
                        .button(t("安裝到資料夾…"))
                        .on_hover_text(t("例如專案裡的 .claude/skills；skill 會放在那個資料夾底下以它的名稱命名的資料夾"))
                        .clicked()
                    {
                        action = Some(Action::SkillInstall(si, None, true));
                    }
                    if ui
                        .button(t("從資料夾移除…"))
                        .on_hover_text(t("選當初安裝時指定的那個資料夾"))
                        .clicked()
                    {
                        action = Some(Action::SkillInstall(si, None, false));
                    }
                });
            });
        }
        action
    }
    fn pick_search_folder(&mut self, ctx: &egui::Context) {
        let request = file_dialog::Request {
            title: t("選擇要搜尋的資料夾").to_owned(),
            dir: Some(PathBuf::from(self.folder.dir.trim())).filter(|d| d.is_dir()),
            kind: file_dialog::Kind::Folder,
        };
        self.pick_paths(request, AfterPick::SearchFolder, ctx);
    }

    /// 在設定按鈕下方展開設定面板，並處理關閉：點到面板與設定按鈕以外的地方、或按 Esc 才關。
    /// 面板裡的下拉選單開著時不關閉（選下拉的項目也是「點在面板外」，不能因此把面板關掉）。
    fn show_settings_area(&mut self, ctx: &egui::Context, action: &mut Option<Action>) {
        let Some(anchor) = self.settings_anchor else {
            return;
        };
        // 在畫面開始時就記下下拉選單是否開著：這個畫面裡點選項會讓它關閉，之後再問就晚了
        let dropdown_open = egui::Popup::is_any_open(ctx);

        let shown = egui::Area::new(egui::Id::unique("settings_area"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(egui::pos2(anchor.right(), anchor.bottom() + 4.0))
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .show(ui, |ui| self.settings_panel(ui))
                    .inner
            });
        if let Some(a) = shown.inner {
            *action = Some(a);
        }

        let panel_rect = shown.response.rect;
        let (clicked, pointer, escape) = ctx.input(|i| {
            (
                i.pointer.any_click(),
                i.pointer.interact_pos(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        let clicked_outside =
            clicked && pointer.is_some_and(|p| !panel_rect.contains(p) && !anchor.contains(p));
        if !dropdown_open && (clicked_outside || escape) {
            self.settings_open = false;
        }
    }

    /// 某個主題（深色或淺色）可以選的配色清單。
    fn scheme_combo(&self, ui: &mut egui::Ui, dark: bool) -> Option<Action> {
        let mut action = None;
        let current = scheme::pick(&self.schemes, dark, self.settings.scheme_name(dark))
            .name
            .clone();
        egui::ComboBox::from_id_salt(if dark { "scheme_dark" } else { "scheme_light" })
            .icon(icons::combo_chevron)
            .width(190.0)
            .selected_text(scheme::display_name(&current))
            .show_ui(ui, |ui| {
                flat_list(ui, |ui| {
                    for s in scheme::names_for(&self.schemes, dark) {
                        let shown = scheme::display_name(&s.name);
                        let label = if s.builtin {
                            shown
                        } else {
                            tf!("{}（自訂）", shown)
                        };
                        if ui.selectable_label(s.name == current, label).clicked() {
                            action = Some(Action::SetScheme(dark, s.name.clone()));
                        }
                    }
                })
            });
        action
    }

    /// 設定面板：左邊一排標籤（介面、編輯區、預覽、終端機、狀態列），右邊是選到的那一頁。
    fn settings_panel(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        no_hover_outline(ui);
        let tab_id = ui.make_persistent_id("settings_tab");
        let mut tab: usize = ui.data(|d| d.get_temp(tab_id)).unwrap_or(0);
        if let Some(requested) = self.settings_tab_request.take() {
            tab = requested.min(SETTINGS_TABS.len() - 1);
        }
        ui.horizontal_top(|ui| {
            let list = ui.vertical(|ui| {
                ui.set_min_width(76.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                for (i, name) in SETTINGS_TABS.iter().enumerate() {
                    let label = t(name);
                    if ui
                        .add_sized(
                            [76.0, icons::BUTTON_HEIGHT],
                            egui::Button::selectable(tab == i, label),
                        )
                        .clicked()
                    {
                        tab = i;
                    }
                }
            });
            // 標籤與內容之間的分隔線：不用 `ui.separator()`，它會撐滿「可用的高度」，而面板上次有多高
            // 可用高度就有多高，於是看過高的頁次之後，面板再也縮不回來。這裡先留位置，內容排完再依實際高度畫線。
            let (gap, _) = ui.allocate_exact_size(
                egui::vec2(ui.spacing().item_spacing.x * 2.0, 0.0),
                egui::Sense::hover(),
            );
            let top = list.response.rect.top();
            // 各頁的內容寬度不一樣：記下看過最寬的那一頁，之後每一頁都至少那麼寬，切換標籤時面板寬度才一致
            let width_id = ui.make_persistent_id("settings_page_width");
            let min_width = ui
                .data(|d| d.get_temp::<f32>(width_id))
                .unwrap_or(0.0)
                .max(SETTINGS_PAGE_MIN_WIDTH);
            let page = ui.vertical(|ui| {
                ui.set_min_width(min_width);
                ui.set_min_height(300.0);
                action = self.settings_page(ui, tab);
            });
            let bottom = page.response.rect.bottom().max(list.response.rect.bottom());
            let x = gap.center().x;
            ui.painter().vline(
                x,
                top..=bottom,
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
            let width = page.response.rect.width();
            if width > min_width + 0.5 {
                ui.data_mut(|d| d.insert_temp(width_id, width));
                ui.ctx().request_repaint();
            }
        });
        ui.data_mut(|d| d.insert_temp(tab_id, tab));
        action
    }

    /// 設定面板的一頁：`tab` 是 [`SETTINGS_TABS`] 的索引。
    fn settings_page(&self, ui: &mut egui::Ui, tab: usize) -> Option<Action> {
        let mut action = None;
        // 掃描結果複製一份出來，避免整個繪製過程一直握著鎖
        let scan = self.font_scan.lock().ok().and_then(|guard| {
            guard
                .as_ref()
                .map(|s| (s.families.clone(), s.default_name.clone()))
        });

        // ── 介面 ──
        if tab == 0 {
            group_title(ui, t("介面"));
            settings_grid(ui, "settings_ui", |ui| {
                // 介面語言：三態狀態鈕（跟隨系統＝地球、中文＝「中」、英文＝「En」），旁邊寫出目前的選擇。
                // 選項名稱用各自的語言寫（中文、English），在看不懂的介面裡也找得到
                form_row(ui, t("介面語言"), |ui| {
                    let current = self.settings.language;
                    let next = current.next();
                    let tip = tf!(
                        "介面語言：{}（點擊切換為「{}」）",
                        current.label(),
                        next.label()
                    );
                    if icons::button(ui, language_icon(current), &tip, true).clicked() {
                        action = Some(Action::SetLanguage(next));
                    }
                    ui.label(current.label());
                });

                // 外觀：三態狀態鈕（從工具列搬進來），旁邊寫出目前的狀態
                form_row(ui, t("外觀"), |ui| {
                    let current = self.settings.theme;
                    let next = current.next();
                    let tip = tf!(
                        "外觀：{}（點擊切換為「{}」）",
                        theme_label(current),
                        theme_label(next)
                    );
                    if icons::button(ui, theme_icon(current), &tip, true).clicked() {
                        action = Some(Action::SetTheme(next));
                    }
                    ui.label(theme_label(current));
                });

                form_row(ui, t("輸出窗格"), |ui| {
                    let mut on = self.settings.output_pane;
                    let response = ui
                    .checkbox(&mut on, t("顯示"))
                    .on_hover_text(t("視窗下方記錄巨集輸出與錯誤的窗格；關掉後連收合的標題列也不顯示，輸出照樣記錄"));
                    if response.changed() {
                        action = Some(Action::SetOutputPane(on));
                    }
                });
                // 右鍵選單整合（只有支援的系統才有這一列）
                if shell_integration::supported() {
                    form_row(ui, file_manager_name(), |ui| {
                        let mut on = self.settings.shell_menu;
                        let labels = shell_menu_labels();
                        let tip = if cfg!(target_os = "macos") {
                            tf!(
                                "在 Finder 的右鍵選單加入「{}」（檔案）、「{}」與「{}」（資料夾）；取消勾選就移除",
                                labels.open,
                                labels.pick,
                                labels.terminal
                            )
                        } else {
                            tf!(
                                "在{}的右鍵選單加入「{}」（檔案）與「{}」（資料夾）；取消勾選就移除",
                                file_manager_name(),
                                labels.open,
                                labels.pick
                            )
                        };
                        let response = ui.checkbox(&mut on, t("加入右鍵選單")).on_hover_text(tip);
                        if response.changed() {
                            action = Some(Action::SetShellMenu(on));
                        }
                    });
                }
                // 預設開啟：雙按選到的類別的檔案時直接用 FEditor 開啟；類別在下面一個一個勾
                if file_assoc::supported() {
                    form_row_tall(ui, t("預設開啟"), |ui| {
                        let mut on = self.settings.file_assoc;
                        let response = ui
                        .checkbox(&mut on, t("雙按檔案時用 FEditor 開啟"))
                        .on_hover_text(t("雙按選到的類別的檔案時，直接用 FEditor 開啟（Windows 登記在「預設應用程式」、macOS 設定預設處理程式、Linux 寫 mimeapps.list）；取消勾選就還原"));
                        if response.changed() {
                            action = Some(Action::SetFileAssoc(on));
                        }
                        for group in file_assoc::GROUPS {
                            let mut checked = self.settings.file_assoc_groups.contains(group.key);
                            let extensions: Vec<String> =
                                group.extensions.iter().map(|e| format!(".{e}")).collect();
                            let response = ui
                                .add_enabled(
                                    self.settings.file_assoc,
                                    egui::Checkbox::new(&mut checked, group.label()),
                                )
                                .on_hover_text(extensions.join(" "));
                            if response.changed() {
                                action =
                                    Some(Action::SetFileAssocGroup(group.key.to_owned(), checked));
                            }
                        }
                    });
                }
                // 桌面整合（Linux）：應用程式選單的項目與圖示，位置跟著執行檔
                if desktop_entry::supported() {
                    form_row(ui, t("桌面整合"), |ui| {
                        let mut on = self.settings.desktop_entry;
                        let response = ui
                            .checkbox(&mut on, t("加入應用程式選單"))
                            .on_hover_text(t(
                                "在應用程式選單加入 FEditor（含圖示），並設定檔案管理員裡執行檔的圖示；位置跟著目前的執行檔，搬動後下次啟動自動更新；取消勾選就移除",
                            ));
                        if response.changed() {
                            action = Some(Action::SetDesktopEntry(on));
                        }
                    });
                }
                // 終端機指令：macOS、Linux 在 ~/.local/bin 放一個 feditor 指令；Windows 把程式資料夾加進使用者的 PATH
                if cli_command::supported() {
                    form_row(ui, t("終端機指令"), |ui| {
                        let mut on = self.settings.cli_command;
                        let tip = if cfg!(windows) {
                            t(
                                "把 FEditor 所在的資料夾加進使用者的 PATH（已經在 PATH 裡就不重複加入），之後可以在終端機輸入 feditor 檔案 開啟；取消勾選就從使用者的 PATH 移除",
                            )
                        } else {
                            t(
                                "在 ~/.local/bin 建立 feditor 指令，之後可以在終端機輸入 feditor 檔案 開啟；取消勾選就移除（需要把 ~/.local/bin 加入 PATH）",
                            )
                        };
                        let response = ui
                            .checkbox(&mut on, t("加入 feditor 指令"))
                            .on_hover_text(tip);
                        if response.changed() {
                            action = Some(Action::SetCliCommand(on));
                        }
                    });
                }
            });
            group_gap(ui);

            // ── 配色：淺色、深色各選一套，互不影響 ──
            group_title(ui, t("配色"));
            settings_grid(ui, "settings_schemes", |ui| {
                for dark in [false, true] {
                    form_row(
                        ui,
                        if dark {
                            t("深色配色")
                        } else {
                            t("淺色配色")
                        },
                        |ui| {
                            if let Some(a) = self.scheme_combo(ui, dark) {
                                action = Some(a);
                            }
                        },
                    );
                }
                form_row(ui, "", |ui| {
                    ui.spacing_mut().item_spacing.x = BUTTON_GAP;
                    if ui
                        .button(t("編輯目前配色…"))
                        .on_hover_text(t(
                            "改目前主題（深色或淺色）正在用的配色，可以另存成自訂配色",
                        ))
                        .clicked()
                    {
                        action = Some(Action::EditScheme);
                    }
                    if ui
                        .button(t("配色資料夾"))
                        .on_hover_text(t("自訂配色檔（*.conf）放在這裡；開啟設定面板時會重新讀取"))
                        .clicked()
                    {
                        action = Some(Action::OpenThemesDir);
                    }
                });
                // 裝進來的（或自己放進資料夾的）配色：可以在這裡移除
                if let Some(a) = self.installed_rows(ui, ext_install::Kind::Theme) {
                    action = Some(a);
                }
            });
        }
        if tab == 1 {
            // ── 編輯區 ──
            group_title(ui, t("編輯區"));
            settings_grid(ui, "settings_editor", |ui| {
                // 字型：只列等寬字型
                form_row(ui, t("字型"), |ui| match &scan {
                    None => {
                        ui.label(
                            egui::RichText::new(t("正在找出系統上的等寬字型…"))
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.ctx().request_repaint_after(Duration::from_millis(150));
                    }
                    Some((families, default_name)) => {
                        let default_label = match default_name {
                            Some(name) => tf!("系統預設（{name}）", name = name),
                            None => t("系統預設").to_owned(),
                        };
                        // 面板要顯示「實際生效」的字型：設定檔裡的字型若不在清單裡（沒安裝了，
                        // 或是畫不出拉丁字母的老字型），編輯區實際用的是系統預設，這裡也要顯示預設。
                        let current = self
                            .settings
                            .font_family
                            .as_deref()
                            .filter(|name| families.iter().any(|f| f == name));
                        let shown = current.map_or_else(|| default_label.clone(), str::to_owned);
                        egui::ComboBox::from_id_salt("font_family")
                            .icon(icons::combo_chevron)
                            .width(250.0)
                            .height(320.0)
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                flat_list(ui, |ui| {
                                    if ui
                                        .selectable_label(current.is_none(), &default_label)
                                        .clicked()
                                    {
                                        action = Some(Action::SetFontFamily(None));
                                    }
                                    for name in families {
                                        let selected = current == Some(name.as_str());
                                        if ui.selectable_label(selected, name).clicked() {
                                            action =
                                                Some(Action::SetFontFamily(Some(name.clone())));
                                        }
                                    }
                                })
                            });
                    }
                });

                // 字級：與快捷鍵共用同一個設定值，所以兩邊永遠同步
                form_row(ui, t("字級"), |ui| {
                    let mut size = self.settings.font_size;
                    let response = ui.add(
                        egui::DragValue::new(&mut size)
                            .range(MIN_FONT_SIZE..=MAX_FONT_SIZE)
                            .speed(0.1)
                            .max_decimals(1),
                    );
                    unit_label(ui, "pt");
                    if response.changed() {
                        action = Some(Action::SetFontSize(size));
                    }
                });

                // 安全界線：勾選啟用，再設定從第幾欄起換色；單位寫在輸入欄位的外面，欄位裡只有數字
                form_row(ui, t("安全界線"), |ui| {
                    let v = self.settings.view;
                    let mut on = v.ruler;
                    let mut column = v.ruler_column;
                    let toggled = ui
                        .add(egui::Checkbox::without_text(&mut on))
                        .on_hover_text(t("啟用安全界線"))
                        .changed();
                    let dragged = ui
                    .add_enabled(
                        on,
                        egui::DragValue::new(&mut column).range(settings::MIN_RULER_COLUMN..=settings::MAX_RULER_COLUMN).speed(0.5),
                    )
                    .on_hover_text(t("從這一欄的右緣起，右邊的區域換成淡淡的顏色，提醒一行不要寫得比它寬（全形字算兩欄）"))
                    .changed();
                    unit_label(ui, t("欄"));
                    if toggled || dragged {
                        action = Some(Action::SetView(settings::ViewOptions {
                            ruler: on,
                            ruler_column: column,
                            ..v
                        }));
                    }
                });
                // Tab：預設的欄數、輸入 Tab 時是否改用空白（全部檔案類型共用），以及依檔案類型個別設定的欄數
                form_row(ui, t("Tab 欄數"), |ui| {
                    let mut width = self.settings.tab_width;
                    let response = ui
                        .add(
                            egui::DragValue::new(&mut width)
                                .range(settings::MIN_TAB_COLUMNS..=settings::MAX_TAB_COLUMNS)
                                .speed(0.1),
                        )
                        .on_hover_text(t("一個 Tab 佔幾欄（沒有個別設定的檔案類型都用這個）"));
                    unit_label(ui, t("欄"));
                    if response.changed() {
                        action = Some(Action::SetTabWidth(width));
                    }
                });
                form_row(ui, t("輸入 Tab"), |ui| {
                    let mut on = self.settings.tab_spaces;
                    let response = ui.checkbox(&mut on, t("改用空白")).on_hover_text(t(
                        "按 Tab 鍵與縮排時輸入空白，不輸入 Tab 字元（檔案裡原有的 Tab 不會被改）",
                    ));
                    if response.changed() {
                        action = Some(Action::SetTabSpaces(on));
                    }
                });
                form_row(ui, t("自動縮排"), |ui| {
                    let mut on = self.settings.auto_indent;
                    let response = ui
                    .checkbox(&mut on, t("按 Enter 時依語言縮排"))
                    .on_hover_text(t("行尾是左括號（Python 還有冒號）就多縮排一層，在一對括號之間按 Enter 會展開成三行，輸入右括號時自動少一層；關閉時只沿用上一行的縮排"));
                    if response.changed() {
                        action = Some(Action::SetAutoIndent(on));
                    }
                });
                // 自動換行的全域預設值：沒有個別設定的檔案類型都跟著它
                form_row(ui, t("自動換行"), |ui| {
                    let v = self.settings.view;
                    let mut on = v.word_wrap;
                    let response = ui
                    .checkbox(&mut on, t("預設開啟"))
                    .on_hover_text(t("沒有個別設定的檔案類型是否自動換行；個別類型可在「檔案類型」頁覆寫，工具列的自動換行鈕也只改目前的類型"));
                    if response.changed() {
                        action = Some(Action::SetView(settings::ViewOptions {
                            word_wrap: on,
                            ..v
                        }));
                    }
                });
                // 顯示：開關按鈕，圖示加 tooltip
                form_row(ui, t("顯示"), |ui| {
                    tight_buttons(ui);
                    let v = self.settings.view;
                    let mut next = v;
                    if icons::toggle(ui, Icon::LineNumbers, t("顯示行號"), v.show_line_numbers)
                        .clicked()
                    {
                        next.show_line_numbers = !v.show_line_numbers;
                    }
                    if icons::toggle(ui, Icon::CurrentLine, t("標示目前這一行"), v.highlight_line)
                        .clicked()
                    {
                        next.highlight_line = !v.highlight_line;
                    }
                    if icons::toggle(
                        ui,
                        Icon::Whitespace,
                        t("顯示空白、Tab 與換行符號"),
                        v.show_whitespace,
                    )
                    .clicked()
                    {
                        next.show_whitespace = !v.show_whitespace;
                    }
                    if icons::toggle(ui, Icon::Syntax, t("語法上色（依副檔名）"), v.syntax)
                        .clicked()
                    {
                        next.syntax = !v.syntax;
                    }
                    // 自動換行跟著目前這份文件的檔案類型：按下去只改這個類型（其他類型不受影響）
                    let wrap_lang = if self.doc.terminal.is_some() {
                        None
                    } else {
                        syntax::resolve(self.doc.lang, self.doc.path.as_deref(), &self.doc.buffer)
                            .map(|l| l.name)
                    };
                    let kind = wrap_lang.unwrap_or(t("純文字"));
                    let too_big = self.doc.buffer.line_count() > editor::wrap::MAX_LINES;
                    let tip = if too_big {
                        tf!(
                            "自動換行（超過 {} 行的檔案不支援）",
                            editor::wrap::MAX_LINES
                        )
                    } else {
                        tf!("自動換行（只套用在「{}」檔案）", kind)
                    };
                    let wrap_now = self.settings.word_wrap_for(wrap_lang);
                    let on = wrap_now && !too_big;
                    if icons::toggle(ui, Icon::WordWrap, &tip, on).clicked() && !too_big {
                        action = Some(Action::SetLanguageWordWrap(
                            wrap_lang.map(str::to_owned),
                            Some(!wrap_now),
                        ));
                    }
                    if next != v {
                        action = Some(Action::SetView(next));
                    }
                });
            });
            ui.add_space(2.0);
            ui.label(
            // 說明文字和其他設定項目一樣大：縮小的字加上淡灰色，在設定面板裡幾乎看不清楚
            egui::RichText::new(t("調整字級：Ctrl + / - 或 Ctrl + 滾輪；Ctrl + 0 還原預設（點在預覽窗格或終端機上時，調的是它們各自的字級）"))
                .color(ui.visuals().weak_text_color()),
        );
        }
        if tab == 2 {
            // ── 檔案類型：用下拉清單選一個檔案類型，只設定這一個類型的 Tab 欄數與換行風格 ──
            group_title(ui, t("檔案類型"));
            let langs = syntax::all_languages();
            let pick_id = ui.make_persistent_id("settings_file_type");
            let active_name = if self.doc.terminal.is_some() {
                None
            } else {
                syntax::resolve(self.doc.lang, self.doc.path.as_deref(), &self.doc.buffer)
                    .map(|l| l.name)
            };
            // 預設選目前這份文件的檔案類型
            let chosen: String = ui
                .data(|d| d.get_temp::<String>(pick_id))
                .filter(|n| langs.iter().any(|l| l.name == n))
                .or_else(|| active_name.map(str::to_owned))
                .unwrap_or_else(|| langs[0].name.to_owned());
            let lang = langs
                .iter()
                .copied()
                .find(|l| l.name == chosen)
                .unwrap_or(langs[0]);
            let customized = |name: &str| {
                self.settings.tab_widths.contains_key(name)
                    || self.settings.wrap_styles.contains_key(name)
                    || self.settings.wrap_langs.contains_key(name)
            };
            let wrap_label = |style: syntax::WrapStyle| match style {
                syntax::WrapStyle::Align => t("對齊第一個參數"),
                syntax::WrapStyle::Hang => t("換行後縮排"),
            };
            settings_grid(ui, "settings_file_type", |ui| {
                form_row(ui, t("檔案類型"), |ui| {
                    let shown = if customized(lang.name) {
                        format!("● {}", lang.name)
                    } else {
                        lang.name.to_owned()
                    };
                    egui::ComboBox::from_id_salt("settings_file_type_pick")
                    .icon(icons::combo_chevron)
                    .width(220.0)
                    .height(320.0)
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        flat_list(ui, |ui| {
                            for l in &langs {
                                let label = if customized(l.name) { format!("● {}", l.name) } else { l.name.to_owned() };
                                if ui.selectable_label(l.name == lang.name, label).clicked() {
                                    ui.data_mut(|d| d.insert_temp(pick_id, l.name.to_owned()));
                                }
                            }
                        })
                    })
                    .response
                    .on_hover_text(t("選一個檔案類型，下面設定只對這個類型有效；● 表示這個類型已經有個別設定"));
                    // 自訂語言（來自 syntax 資料夾的語法檔）：右側多一個刪除鈕，按了先跳確認對話框
                    if let Some(stem) = syntax::user_language_file(lang.name) {
                        if icons::small_button(ui, Icon::Clear, &tf!("刪除這個自訂語言（檔案：{}.conf）", stem), true).clicked() {
                            action = Some(Action::RemoveExtension(ext_install::Kind::Syntax, stem));
                        }
                    }
                });
                // Tab 欄數：沒有個別設定時顯示預設的欄數；改了就成為這個類型的個別設定
                form_row(ui, t("Tab 欄數"), |ui| {
                    let custom = self.settings.tab_widths.get(lang.name).copied();
                    let mut width = custom.unwrap_or(self.settings.tab_width);
                    let response = ui
                        .add(
                            egui::DragValue::new(&mut width)
                                .range(settings::MIN_TAB_COLUMNS..=settings::MAX_TAB_COLUMNS)
                                .speed(0.1),
                        )
                        .on_hover_text(t("這個檔案類型一個 Tab 佔幾欄"));
                    unit_label(ui, t("欄"));
                    if response.changed() {
                        action = Some(Action::SetLanguageTabWidth(
                            lang.name.to_owned(),
                            Some(width),
                        ));
                    }
                    if custom.is_some() {
                        if icons::small_button(
                            ui,
                            Icon::Close,
                            t("移除個別設定，改用「編輯區」的預設 Tab 欄數"),
                            true,
                        )
                        .clicked()
                        {
                            action = Some(Action::SetLanguageTabWidth(lang.name.to_owned(), None));
                        }
                    } else {
                        ui.label(
                            egui::RichText::new(t("（預設）"))
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                });
                // 自動換行：預設（跟著「顯示」的預設值，沒有個別設定時）、開、關；工具列上的自動換行鈕改的也是這個類型的設定
                form_row(ui, t("自動換行"), |ui| {
                    let custom = self.settings.wrap_langs.get(lang.name).copied();
                    let on_off = |on: bool| if on { t("開") } else { t("關") };
                    let default_text = tf!("預設（{}）", on_off(self.settings.view.word_wrap));
                    let shown =
                        custom.map_or_else(|| default_text.clone(), |on| on_off(on).to_owned());
                    egui::ComboBox::from_id_salt("settings_word_wrap")
                        .icon(icons::combo_chevron)
                        .width(220.0)
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            flat_list(ui, |ui| {
                                if ui
                                    .selectable_label(custom.is_none(), &default_text)
                                    .clicked()
                                {
                                    action = Some(Action::SetLanguageWordWrap(
                                        Some(lang.name.to_owned()),
                                        None,
                                    ));
                                }
                                for on in [true, false] {
                                    if ui
                                        .selectable_label(custom == Some(on), on_off(on))
                                        .clicked()
                                    {
                                        action = Some(Action::SetLanguageWordWrap(
                                            Some(lang.name.to_owned()),
                                            Some(on),
                                        ));
                                    }
                                }
                            })
                        })
                        .response
                        .on_hover_text(t("這個檔案類型要不要自動換行"));
                });
                // 縮排規則：語言本身的（自訂語言檔用 indent 指定），唯讀
                form_row(ui, t("縮排規則"), |ui| {
                    let text = match lang.indent {
                        syntax::IndentStyle::Brace => t("依括號決定"),
                        syntax::IndentStyle::Python => t("依行尾冒號與括號決定"),
                        syntax::IndentStyle::None => t("只沿用上一行的縮排"),
                    };
                    ui.label(egui::RichText::new(text).color(ui.visuals().weak_text_color()));
                });
                // 換行風格：排列格式在括號內斷行時，下一行怎麼排。沒有縮排規則的類型用不到
                form_row(ui, t("換行風格"), |ui| {
                    if lang.indent == syntax::IndentStyle::None {
                        ui.label(
                            egui::RichText::new(t("沒有縮排規則，不適用"))
                                .color(ui.visuals().weak_text_color()),
                        );
                        return;
                    }
                    let custom = self.settings.wrap_styles.get(lang.name).copied();
                    let default_text = tf!("預設（{}）", wrap_label(lang.wrap));
                    let shown =
                        custom.map_or_else(|| default_text.clone(), |s| wrap_label(s).to_owned());
                    egui::ComboBox::from_id_salt("settings_wrap_style")
                    .icon(icons::combo_chevron)
                    .width(220.0)
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        flat_list(ui, |ui| {
                            if ui.selectable_label(custom.is_none(), &default_text).clicked() {
                                action = Some(Action::SetLanguageWrapStyle(lang.name.to_owned(), None));
                            }
                            for choice in [syntax::WrapStyle::Align, syntax::WrapStyle::Hang] {
                                if ui.selectable_label(custom == Some(choice), wrap_label(choice)).clicked() {
                                    action = Some(Action::SetLanguageWrapStyle(lang.name.to_owned(), Some(choice)));
                                }
                            }
                        })
                    })
                    .response
                    .on_hover_text(t("排列格式在括號內斷行時，下一行怎麼排：對齊第一個參數，或換行後縮排一層"));
                });
            });
            // ── 自訂語言：語法檔放在 syntax 資料夾；用 feditor install syntax 裝的立刻生效 ──
            ui.add_space(8.0);
            settings_grid(ui, "settings_custom_syntax", |ui| {
                form_row(ui, t("自訂語言"), |ui| {
                    if ui
                        .button(t("語法資料夾"))
                        .on_hover_text(t("自訂語言檔（*.conf）放在這裡。用 feditor install syntax 安裝的立刻生效；自己手動放進來的要重新啟動 FEditor 才會載入"))
                        .clicked()
                    {
                        action = Some(Action::OpenSyntaxDir);
                    }
                });
                form_row(ui, t("專案命令"), |ui| {
                    if ui
                        .button(t("規則資料夾"))
                        .on_hover_text(t("自訂的專案命令規則（*.toml）放在這裡：宣告哪種語言、找哪個專案設定檔、列出哪些命令。用 feditor install project 安裝的立刻生效；自己手動放進來的要在狀態列的執行環境清單按「重新搜尋」"))
                        .clicked()
                    {
                        action = Some(Action::OpenProjectRulesDir);
                    }
                });
                if let Some(a) = self.installed_rows(ui, ext_install::Kind::Project) {
                    action = Some(a);
                }
            });
        }
        if tab == 3 {
            // ── 預覽 ──
            group_title(ui, t("預覽"));
            settings_grid(ui, "settings_preview", |ui| {
                form_row(ui, t("預覽外掛"), |ui| {
                    if ui
                        .button(t("預覽資料夾"))
                        .on_hover_text(t("預覽外掛（*.js）放在這裡；開啟設定面板時會重新讀取"))
                        .clicked()
                    {
                        action = Some(Action::OpenPreviewsDir);
                    }
                    ui.label(
                        egui::RichText::new(tf!("已載入 {} 個外掛", self.preview_plugins.len()))
                            .weak(),
                    );
                });
                if let Some(a) = self.installed_rows(ui, ext_install::Kind::Preview) {
                    action = Some(a);
                }
                // 預覽字級：點在預覽窗格上時，縮放快捷鍵調的也是它，所以兩邊永遠同步
                form_row(ui, t("預覽字級"), |ui| {
                    let mut size = self.settings.preview_font_size;
                    let response = ui.add(
                        egui::DragValue::new(&mut size)
                            .range(MIN_FONT_SIZE..=MAX_FONT_SIZE)
                            .speed(0.1)
                            .max_decimals(1),
                    );
                    unit_label(ui, "pt");
                    if response.changed() {
                        action = Some(Action::SetPreviewFontSize(size));
                    }
                });
                form_row(ui, t("同步捲動"), |ui| {
                    let mut on = self.settings.preview_sync_scroll;
                    let response = ui
                        .checkbox(&mut on, t("預覽與編輯區一起捲"))
                        .on_hover_text(t(
                            "捲動其中一邊，另一邊跟著捲到對應的段落；目前支援 Markdown 檔案的預覽",
                        ));
                    if response.changed() {
                        action = Some(Action::SetPreviewSync(on));
                    }
                });
            });
        }
        if tab == 4 {
            // ── 終端機 ──
            group_title(ui, t("終端機"));
            settings_grid(ui, "settings_terminal", |ui| {
                // 終端機字型：預設跟著編輯區，也可以另外指定
                form_row(ui, t("終端機字型"), |ui| match &scan {
                    None => {
                        ui.label(
                            egui::RichText::new(t("正在找出系統上的等寬字型…"))
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.ctx().request_repaint_after(Duration::from_millis(150));
                    }
                    Some((families, _)) => {
                        let follow = t("跟隨編輯區").to_owned();
                        let current = self
                            .settings
                            .terminal_font_family
                            .as_deref()
                            .filter(|name| families.iter().any(|f| f == name));
                        egui::ComboBox::from_id_salt("terminal_font_family")
                            .icon(icons::combo_chevron)
                            .width(250.0)
                            .height(320.0)
                            .selected_text(current.map_or_else(|| follow.clone(), str::to_owned))
                            .show_ui(ui, |ui| {
                                flat_list(ui, |ui| {
                                    if ui.selectable_label(current.is_none(), &follow).clicked() {
                                        action = Some(Action::SetTerminalFontFamily(None));
                                    }
                                    for name in families {
                                        if ui
                                            .selectable_label(current == Some(name.as_str()), name)
                                            .clicked()
                                        {
                                            action = Some(Action::SetTerminalFontFamily(Some(
                                                name.clone(),
                                            )));
                                        }
                                    }
                                })
                            });
                    }
                });
                // 終端機字級：點在終端機上時，縮放快捷鍵調的也是它
                form_row(ui, t("終端機字級"), |ui| {
                    let mut size = self.settings.terminal_font_size;
                    let response = ui.add(
                        egui::DragValue::new(&mut size)
                            .range(MIN_FONT_SIZE..=MAX_FONT_SIZE)
                            .speed(0.1)
                            .max_decimals(1),
                    );
                    unit_label(ui, "pt");
                    if response.changed() {
                        action = Some(Action::SetTerminalFontSize(size));
                    }
                });
                form_row(ui, t("最低對比度"), |ui| {
                    let mut ratio = self.settings.terminal_min_contrast;
                    let response = ui
                    .add(egui::DragValue::new(&mut ratio).range(MIN_TERMINAL_CONTRAST..=MAX_TERMINAL_CONTRAST).speed(0.05).max_decimals(1))
                    .on_hover_text(t("終端機文字和底色的對比低於這個值時，自動把文字調整到看得清楚；拉到最小就是不調整"));
                    unit_label(
                        ui,
                        if ratio <= MIN_TERMINAL_CONTRAST {
                            t("（不調整）")
                        } else {
                            ": 1"
                        },
                    );
                    if response.changed() {
                        action = Some(Action::SetTerminalMinContrast(ratio));
                    }
                });
                form_row(ui, t("分頁標題"), |ui| {
                    let mut on = self.settings.terminal_title_spinner;
                    let response = ui
                    .checkbox(&mut on, t("顯示轉圈圈"))
                    .on_hover_text(t("Claude Code、Codex 忙碌時，標題開頭的轉圈動畫（⠂ ⠐）要不要顯示在終端機分頁上；關掉的話標籤不會跟著跳動"));
                    if response.changed() {
                        action = Some(Action::SetTerminalTitleSpinner(on));
                    }
                });
                form_row(ui, t("AI Agent"), |ui| {
                    let mut on = self.settings.agent_resume;
                    let response = ui
                    .checkbox(&mut on, t("重開時接續對話"))
                    .on_hover_text(t("關閉 FEditor 時，終端機裡還在跑的 AI Agent（Claude Code、Codex…）會被記住；下次開啟時在還原的終端機裡自動執行它的「接續上次對話」命令。接續的是該資料夾最近一次的對話"));
                    if response.changed() {
                        action = Some(Action::SetAgentResume(on));
                    }
                    if ui
                        .button(t("對應表…"))
                        .on_hover_text(t("開啟 agents.conf：每行一個 Agent（代號、程式名稱、復原命令，用 Tab 隔開），可以新增或取代內建的。修改後要重新啟動 FEditor 才會生效"))
                        .clicked()
                    {
                        action = Some(Action::OpenAgentTable);
                    }
                });
                form_row(ui, t("Ctrl+W"), |ui| {
                    let mut on = self.settings.terminal_ctrl_w_closes;
                    let response = ui
                    .checkbox(&mut on, t("關閉終端機分頁"))
                    .on_hover_text(t("終端機有焦點時按 Ctrl+W 關閉這個分頁；取消勾選的話，Ctrl+W 照舊送給 shell（刪除前一個字）"));
                    if response.changed() {
                        action = Some(Action::SetTerminalCtrlW(on));
                    }
                });
                // 系統的預設終端機
                if default_terminal::supported() {
                    form_row(ui, t("系統終端機"), |ui| {
                        let mut on = self.default_terminal;
                        let tip = if cfg!(windows) {
                            t(
                                "從檔案總管、「執行」等地方啟動的主控台程式（.bat、cmd、python…）改在 FEditor 的終端機分頁裡執行，不再開黑色視窗。需要裝著 Windows Terminal；以系統管理員身分執行的程式仍用原本的視窗。取消勾選就還原",
                            )
                        } else if cfg!(target_os = "linux") {
                            t(
                                "桌面要開終端機、或執行要在終端機裡跑的程式時，開在 FEditor 的終端機分頁。KDE 直接支援，其他桌面需要裝著 xdg-terminal-exec。取消勾選就還原",
                            )
                        } else {
                            t(
                                "在 Finder 雙按 .command、.tool 與 Unix 執行檔時，在 FEditor 的終端機執行（會先問要執行還是編輯）；ssh:// 連結也在 FEditor 開啟（會先問要不要連線）。需要用打包好的 FEditor.app。取消勾選就還原",
                            )
                        };
                        let response = ui
                            .checkbox(&mut on, t("設為系統的預設終端機"))
                            .on_hover_text(tip);
                        if response.changed() {
                            action = Some(Action::SetDefaultTerminal(on));
                        }
                        // 只有 macOS 會先問（Windows 是系統把已經在跑的程式交過來，不經過 FEditor 決定）
                        if cfg!(target_os = "macos") {
                            let mut ask = self.settings.default_terminal_ask;
                            let response = ui
                                .add_enabled(on, egui::Checkbox::new(&mut ask, t("執行前先詢問")))
                                .on_hover_text(t(
                                    "在 Finder 雙按時先問要執行還是編輯。取消勾選就直接執行；要編輯這類檔案請用「開啟檔案」或 feditor 指令",
                                ));
                            if response.changed() {
                                action = Some(Action::SetDefaultTerminalAsk(ask));
                            }
                        }
                    });
                }
                // 預設終端機：按工具列的終端機鈕時執行的 shell，從偵測到的清單選，也可以在下面自己寫指令
                form_row(ui, t("預設終端機"), |ui| {
                    let configured = self.settings.terminal_shell.clone();
                    let system = terminal::system_default_shell();
                    let in_use = !configured.trim().is_empty();
                    let selected = if !in_use {
                        t("系統預設").to_owned()
                    } else {
                        self.shells
                            .iter()
                            .find(|o| terminal::is_default_shell(o, &configured, &system))
                            .map(|o| o.label.clone())
                            .unwrap_or_else(|| tf!("自訂：{cmd}", cmd = configured.trim()))
                    };
                    egui::ComboBox::from_id_salt("terminal_shell")
                        .icon(icons::combo_chevron)
                        .width(250.0)
                        .selected_text(selected)
                        .show_ui(ui, |ui| {
                            flat_list(ui, |ui| {
                                if shell_icons::shell_row(ui, None, t("系統預設"), !in_use)
                                    .clicked()
                                {
                                    action = Some(Action::SetTerminalShell(String::new()));
                                }
                                let ctx = ui.ctx().clone();
                                for option in &self.shells {
                                    let selected = in_use
                                        && terminal::is_default_shell(option, &configured, &system);
                                    let texture = self.shell_icons.get(&ctx, option);
                                    if shell_icons::shell_row(
                                        ui,
                                        texture.as_ref(),
                                        &option.label,
                                        selected,
                                    )
                                    .clicked()
                                    {
                                        action =
                                            Some(Action::SetTerminalShell(option.command.clone()));
                                    }
                                }
                            })
                        })
                        .response
                        .on_hover_text(t(
                            "按工具列的終端機鈕時執行的 shell；工具列旁的下拉清單可以臨時改選別的",
                        ));
                });
                form_row(ui, t("自訂指令"), |ui| {
                    let mut shell = self.settings.terminal_shell.clone();
                    let response = boxed_text_edit(ui, &mut shell, 280.0, t("留空使用系統預設"), false)
                    .on_hover_text(t("新開的終端機要執行的程式，可以加參數（例如 pwsh -NoLogo）；路徑有空白要用雙引號包起來。已經開著的終端機不受影響"));
                    if response.changed() {
                        action = Some(Action::SetTerminalShell(shell));
                    }
                });
            });
        }
        if tab == 5 {
            // ── 狀態列 ──
            group_title(ui, t("狀態列"));
            settings_grid(ui, "settings_status", |ui| {
                // 欄號：狀態列的欄位置，全形字算 1 欄還是 2 欄
                form_row(ui, t("欄號"), |ui| {
                    let wide = self.settings.wide_cols;
                    let wide_label = |n: u8| {
                        if n == 2 {
                            t("全形字算 2 欄")
                        } else {
                            t("全形字算 1 欄")
                        }
                    };
                    egui::ComboBox::from_id_salt("wide_cols")
                    .icon(icons::combo_chevron)
                    .width(250.0)
                    .selected_text(wide_label(wide))
                    .show_ui(ui, |ui| flat_list(ui, |ui| {
                        for n in [1u8, 2] {
                            if ui.selectable_label(wide == n, wide_label(n)).clicked() {
                                action = Some(Action::SetWideCols(n));
                            }
                        }
                    }))
                    .response
                    .on_hover_text(t("狀態列「行、欄」的欄號算法：1 是一個字一欄（多數編輯器），2 是和畫面寬度一致"));
                });
            });
        }
        if tab == LAN_TAB {
            // ── 區網：讓配對過的機器把文字送進這台的終端機（實驗，見 docs/lan-messaging.md）──
            // 四個區塊，各有標題與一行說明，中間用分隔線隔開：基本設定、等另一台來配對、連到另一台配對、已配對的機器
            ui.set_min_width(LAN_PAGE_MIN_WIDTH);
            group_title(ui, t("區網"));
            settings_grid(ui, "settings_lan", |ui| {
                form_row_tall(ui, t("區網訊息"), |ui| {
                    let mut on = self.settings.lan_enabled;
                    let response = ui
                        .checkbox(&mut on, t("允許區網訊息（實驗）"))
                        .on_hover_text(t(
                            "讓區網上配對過的機器用 feditor terminal send --host 把文字送進這台機器的終端機。預設關閉；開啟後，配對過的機器可以送進這台所有的終端機",
                        ));
                    if response.changed() {
                        action = Some(Action::SetLanEnabled(on));
                    }
                    if self.settings.lan_enabled {
                        if let Some(error) = &self.lan_error {
                            // 沒辦法監聽的原因（例如埠被另一個視窗佔用）：設定沒有動，只是這個視窗沒有在接收。
                            // 訊息自己一塊（會折行），「重試」另起一行，不要貼在訊息的最後一個字後面
                            ui.colored_label(ui.visuals().error_fg_color, error);
                            if ui.button(t("重試")).clicked() {
                                action = Some(Action::LanRetry);
                            }
                            ui.add_space(6.0);
                        }
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            t("沒有加密：只在信任的網路使用（Tailscale 本身是加密的）。配對過的機器可以把文字送進這台所有的終端機，等於能在這裡執行指令。"),
                        );
                    }
                });
                if self.settings.lan_enabled {
                    form_row(ui, t("埠"), |ui| {
                        let mut port = self.settings.lan_port;
                        if ui
                            .add(egui::DragValue::new(&mut port).range(1024..=65535))
                            .changed()
                        {
                            action = Some(Action::SetLanPort(port));
                        }
                    });
                    form_row(ui, t("這台的名稱"), |ui| {
                        let mut name = if self.settings.lan_name.is_empty() {
                            lan::default_machine_name()
                        } else {
                            self.settings.lan_name.clone()
                        };
                        if boxed_text_edit(ui, &mut name, 220.0, "", false)
                            .on_hover_text(t("配對時告訴對方的名稱，也是對方收到的來源前綴上的名稱；預設是主機名稱"))
                            .changed()
                        {
                            action = Some(Action::SetLanName(name));
                        }
                    });
                }
            });
            if self.settings.lan_enabled {
                // ── 區塊二：這台是被配對的一方，產生配對碼給另一台輸入 ──
                group_gap(ui);
                group_title(ui, t("等另一台來配對"));
                group_note(ui, t("在這台按「新增配對」產生配對碼，再到另一台輸入這台的位址和配對碼"));
                let offer = self.lan_state.as_ref().and_then(|s| {
                    s.offer
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .map(|o| (o.code().to_owned(), o.remaining()))
                });
                match offer {
                    _ if self.lan_state.is_none() => {
                        group_note(ui, t("這個視窗沒有在接收區網訊息（原因在上面），所以不能產生配對碼"));
                    }
                    Some((code, remaining)) if remaining > std::time::Duration::ZERO => {
                        let shown = lan::format_secret(&code);
                        ui.horizontal(|ui| {
                            ui.label(t("配對碼"));
                            ui.label(egui::RichText::new(&shown).monospace().strong());
                            ui.label(
                                egui::RichText::new(tf!("還剩 {} 秒", remaining.as_secs()))
                                    .small()
                                    .color(ui.visuals().weak_text_color()),
                            );
                            if ui.button(t("複製")).clicked() {
                                ui.ctx().copy_text(shown.clone());
                            }
                            if ui.button(t("取消")).clicked() {
                                action = Some(Action::LanCancelPairing);
                            }
                        });
                        // 另一台可以用來連到這台的位址；旁邊的「指令」按一下就複製整行配對指令，說明放在提示裡
                        for addr in &self.lan_addresses {
                            let command = format!("feditor pair {addr} --code {shown}");
                            ui.horizontal(|ui| {
                                ui.label(t("位址"));
                                ui.monospace(addr);
                                if ui
                                    .small_button(t("複製"))
                                    .on_hover_text(t("複製這個位址"))
                                    .clicked()
                                {
                                    ui.ctx().copy_text(addr.clone());
                                }
                                if ui
                                    .small_button(t("指令"))
                                    .on_hover_text(tf!(
                                        "在另一台機器上執行下面這行指令來配對（按一下複製）：\n{}\n配對碼只能用一次，過期了要重新按「新增配對」",
                                        command
                                    ))
                                    .clicked()
                                {
                                    ui.ctx().copy_text(command);
                                }
                            });
                        }
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                    }
                    _ => {
                        if ui
                            .button(t("新增配對"))
                            .on_hover_text(t("產生一組一次性的配對碼（5 分鐘內有效），讓另一台機器用 feditor pair 連過來配對"))
                            .clicked()
                        {
                            action = Some(Action::LanNewPairing);
                        }
                    }
                }

                // ── 區塊三：這台是主動配對的一方，輸入對方的位址與配對碼 ──
                group_gap(ui);
                group_title(ui, t("連到另一台配對"));
                group_note(ui, t("另一台已經按了「新增配對」，在這裡輸入它的位址和它顯示的配對碼"));
                {
                    let mut form = self.lan_form.borrow_mut();
                    settings_grid(ui, "settings_lan_pair", |ui| {
                        form_row(ui, t("位址"), |ui| {
                            boxed_text_edit(ui, &mut form.0, 320.0, t("對方的 IP 位址或主機名稱"), false)
                                .on_hover_text(t(
                                    "要配對的那一台的 IP 位址（例如 192.168.0.150 或 Tailscale 的 100.x.x.x），也可以填主機名稱（這台要查得到它，例如 Tailscale 的機器名稱或 機器名.local）。對方的埠不是預設的 49800 時寫成 位址:埠。對方要先按「新增配對」，配對碼才有效",
                                ));
                        });
                        form_row(ui, t("配對碼"), |ui| {
                            boxed_text_edit(ui, &mut form.1, 320.0, "ABCDE-FGHJK-LMNPQ-RSTUV", true);
                        });
                        form_row(ui, t("替它取的名稱"), |ui| {
                            boxed_text_edit(ui, &mut form.2, 200.0, t("留空就用對方的名稱"), false);
                            let ready = !form.0.trim().is_empty() && !form.1.trim().is_empty();
                            if ui.add_enabled(ready, egui::Button::new(t("配對"))).clicked() {
                                action = Some(Action::LanPair(
                                    form.0.trim().to_owned(),
                                    form.1.clone(),
                                    form.2.clone(),
                                ));
                            }
                        });
                    });
                }

                // ── 區塊四：配對過的機器 ──
                group_gap(ui);
                group_title(ui, t("已配對的機器"));
                if self.lan_book.machines.is_empty() {
                    group_note(ui, t("還沒有配對的機器"));
                } else {
                    group_note(ui, t("配對過的機器可以把文字送進這台；移除後雙方都要重新配對才能再傳"));
                    egui::Grid::new("settings_lan_machines")
                        .num_columns(3)
                        .spacing([14.0, 4.0])
                        .show(ui, |ui| {
                            for m in &self.lan_book.machines {
                                let renaming = self
                                    .lan_rename
                                    .borrow()
                                    .as_ref()
                                    .filter(|(id, _)| *id == m.id)
                                    .map(|(_, text)| text.clone());
                                match renaming {
                                    Some(mut text) => {
                                        if boxed_text_edit(ui, &mut text, 200.0, "", false).changed() {
                                            *self.lan_rename.borrow_mut() = Some((m.id.clone(), text.clone()));
                                        }
                                        ui.label("");
                                        ui.horizontal(|ui| {
                                            if ui.button(t("確定")).clicked() {
                                                action = Some(Action::LanRenameMachine(m.id.clone(), text.clone()));
                                            }
                                            if ui.button(t("取消")).clicked() {
                                                *self.lan_rename.borrow_mut() = None;
                                            }
                                        });
                                    }
                                    None => {
                                        ui.label(egui::RichText::new(&m.name).strong());
                                        ui.label(
                                            egui::RichText::new(&m.id[..m.id.len().min(8)])
                                                .small()
                                                .monospace()
                                                .color(ui.visuals().weak_text_color()),
                                        )
                                        .on_hover_text(tf!("識別碼 {}", m.id));
                                        ui.horizontal(|ui| {
                                            if ui.button(t("改名")).clicked() {
                                                *self.lan_rename.borrow_mut() = Some((m.id.clone(), m.name.clone()));
                                            }
                                            if ui
                                                .button(t("移除"))
                                                .on_hover_text(t("移除後，這台和它都不能再送訊息給對方，要重新配對"))
                                                .clicked()
                                            {
                                                action = Some(Action::LanRemoveMachine(m.id.clone()));
                                            }
                                        });
                                    }
                                }
                                ui.end_row();
                            }
                        });
                }
            }
        }
        if tab == ABOUT_TAB {
            // ── 關於：視窗標題列不顯示版本，看版本到這裡 ──
            group_title(ui, t("關於"));
            settings_grid(ui, "settings_about", |ui| {
                form_row(ui, t("應用程式"), |ui| {
                    ui.label("FEditor");
                });
                form_row(ui, t("版本"), |ui| {
                    ui.label(env!("CARGO_PKG_VERSION"));
                });
            });
        }
        if tab == SKILL_TAB {
            action = action.or(self.skill_page(ui));
        }
        if tab == EXAMPLES_TAB {
            action = action.or(self.examples_page(ui));
        }
        if tab == SHORTCUTS_TAB {
            // ── 快捷鍵：內建的與巨集的，只是看，要改巨集的在巨集面板 ──
            group_title(ui, t("快捷鍵"));
            let weak = |ui: &egui::Ui, text: &str| {
                egui::RichText::new(text.to_owned()).color(ui.visuals().weak_text_color())
            };
            // 項目很多：超過一定高度就出現捲軸，面板不會比畫面還高；群組之間畫分隔線
            // 唯一可以改的內建快捷鍵：移到上下左右窗格用的修飾鍵
            settings_grid(ui, "settings_pane_nav", |ui| {
                form_row(ui, t("切換到上、下、左、右的窗格"), |ui| {
                    let current = self.settings.pane_nav;
                    let label = |p: settings::PaneNav| {
                        if p == settings::PaneNav::Off {
                            t("不使用").to_owned()
                        } else {
                            format!("{}＋{}", p.name(), t("方向鍵"))
                        }
                    };
                    egui::ComboBox::from_id_salt("pane_nav")
                    .icon(icons::combo_chevron)
                    .width(250.0)
                    .selected_text(label(current))
                    .show_ui(ui, |ui| flat_list(ui, |ui| {
                        for p in settings::PaneNav::ALL {
                            if ui.selectable_label(current == p, label(p)).clicked() {
                                action = Some(Action::SetPaneNav(p));
                            }
                        }
                    }))
                    .response
                    .on_hover_text(t("把輸入焦點移到那個方向最近的窗格；那個方向沒有窗格時，按鍵照常交給編輯區或終端機"));
                });
            });
            group_gap(ui);
            egui::ScrollArea::vertical()
                .id_salt("shortcuts_scroll")
                .max_height(SHORTCUTS_MAX_HEIGHT)
                .min_scrolled_height(SHORTCUTS_MAX_HEIGHT)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (i, group) in shortcuts::builtin_groups(self.settings.pane_nav)
                        .iter()
                        .enumerate()
                    {
                        if i > 0 {
                            group_gap(ui);
                        }
                        ui.label(egui::RichText::new(group.title.as_str()).strong());
                        settings_grid(ui, &format!("shortcuts_{i}"), |ui| {
                            for row in &group.rows {
                                ui.label(row.action.as_str());
                                ui.label(egui::RichText::new(row.keys.as_str()).monospace());
                                ui.end_row();
                            }
                        });
                    }
                    group_gap(ui);
                    ui.label(egui::RichText::new(t("巨集的快捷鍵")).strong());
                    let rows = shortcuts::macro_rows(&self.macros, self.doc_lang());
                    if rows.is_empty() {
                        ui.label(weak(
                            ui,
                            t("還沒有替巨集設快捷鍵。到巨集面板點鍵盤圖示設定。"),
                        ));
                    } else {
                        settings_grid(ui, "shortcuts_macros", |ui| {
                            for (name, langs, keys, applicable) in &rows {
                                // 不適用於目前檔案的巨集用淡色，名稱後面註明適用的檔案類型
                                let label = if langs.is_empty() {
                                    name.clone()
                                } else {
                                    format!("{name} [{}]", langs.join(", "))
                                };
                                let (label, keys) = (
                                    egui::RichText::new(label),
                                    egui::RichText::new(keys.as_str()).monospace(),
                                );
                                if *applicable {
                                    ui.label(label);
                                    ui.label(keys);
                                } else {
                                    ui.label(label.color(ui.visuals().weak_text_color()));
                                    ui.label(keys.color(ui.visuals().weak_text_color()));
                                }
                                ui.end_row();
                            }
                        });
                        ui.label(weak(
                            ui,
                            t("淡色的是只適用於別種檔案類型的巨集，在目前的檔案上不會觸發。"),
                        ));
                    }
                    if cfg!(target_os = "macos") {
                        ui.add_space(6.0);
                        ui.label(weak(ui, t("在 macOS 上，這裡的 Ctrl 指的是 Command 鍵。")));
                    }
                });
        }
        action
    }

    /// 尋找面板的窗格：沒有標題列，輸入列直接放在最上面（搬移面板的把手在輸入列最左邊）。
    pub(crate) fn show_search_pane(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
    ) -> Option<Action> {
        let mut action = None;
        let inset = pane_ops::CARD_INSET;
        let bar_h = 6.0;
        let content = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + inset + 8.0, rect.min.y + bar_h),
            egui::pos2(rect.max.x - inset - 8.0, rect.max.y - inset),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            ui.set_clip_rect(content.intersect(ui.clip_rect()));
            if let Some(a) = self.find_panel(ui) {
                action = Some(a);
            }
        });
        action
    }

    /// 尋找面板：搜尋框、三個選項（區分大小寫、完整單字、規則表達式）、搜尋範圍（目前文件或資料夾）、
    /// 可展開的取代欄，以及結果表格。
    ///
    /// 鍵盤只管兩個輸入框：Tab 只在搜尋框與取代框之間切換（見 [`App::tab_between_find_and_replace`]），
    /// 其他按鈕（選項、上一筆／下一筆、取代、關閉…）一律用滑鼠點，不會被 Tab 聚焦。
    fn find_panel(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        self.tab_between_find_and_replace(ui);
        let action = icons::mouse_only(|| self.find_panel_contents(ui));
        // 要在兩個輸入框畫完之後才設：TextEdit 每個畫面畫完自己都會重設鍵盤過濾條件，先設會被蓋掉
        keep_tab_in_find_inputs(ui);
        action
    }

    /// 搜尋框或取代框有鍵盤焦點時，Tab（或 Shift+Tab）在兩者之間切換：
    /// 搜尋框 → 取代框（取代列收著就先展開）、取代框 → 搜尋框。Tab 不會跳到按鈕或別的元件。
    fn tab_between_find_and_replace(&mut self, ui: &egui::Ui) {
        let find_focused = ui.memory(|m| m.has_focus(find_input_id()));
        let replace_focused = ui.memory(|m| m.has_focus(replace_input_id()));
        if !(find_focused || replace_focused) {
            return;
        }
        let pressed = ui.input_mut(|i| {
            let tab = i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
            let back = i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab);
            tab || back
        });
        if pressed {
            if find_focused {
                self.find.show_replace = true;
                ui.memory_mut(|m| m.request_focus(replace_input_id()));
            } else {
                ui.memory_mut(|m| m.request_focus(find_input_id()));
            }
        }
    }

    fn find_panel_contents(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let area = ui.available_rect_before_wrap();
        if area.width() < FIND_WIDE_MIN_W {
            // 窄：由上而下——輸入與選項、狀態、結果
            if let Some(a) = self.find_controls(ui, true) {
                action = Some(a);
            }
            ui.separator();
            if let Some(a) = self.results_ui(ui, ResultsPart::All) {
                action = Some(a);
            }
            return action;
        }
        // 寬：左邊是輸入與選項（資料夾範圍時，檔案清單接在它們下面），中間的命中項目頂端對齊輸入列，
        // 關閉鈕蓋在右上角（和「命中項目」標題同一列的最右邊），命中項目用到最右邊
        let left_w = (area.width() * 0.42).clamp(440.0, 560.0);
        const GAP: f32 = 10.0;
        // 兩欄都用固定的範圍排：寬度不會因為裡面的內容多寡而變來變去
        let left = egui::Rect::from_min_size(area.min, egui::vec2(left_w, area.height()));
        let hits = egui::Rect::from_min_max(egui::pos2(area.left() + left_w + GAP, area.top()), area.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            ui.set_clip_rect(left.intersect(ui.clip_rect()));
            if let Some(a) = self.find_controls(ui, false) {
                action = Some(a);
            }
            if let Some(a) = self.results_ui(ui, ResultsPart::Files) {
                action = Some(a);
            }
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(hits), |ui| {
            ui.set_clip_rect(hits.intersect(ui.clip_rect()));
            if let Some(a) = self.results_ui(ui, ResultsPart::Hits) {
                action = Some(a);
            }
        });
        let close = egui::Rect::from_min_size(
            egui::pos2(area.right() - SMALL_BUTTON_W, area.top()),
            egui::vec2(SMALL_BUTTON_W, SMALL_BUTTON_W),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(close), |ui| {
            if icons::small_button(ui, Icon::Close, t("關閉 (Esc)"), true).clicked() {
                action = Some(Action::CloseFind);
            }
        });
        action
    }

    /// 標題後面的說明：搜尋進度或筆數、「已繞回」。
    fn status_note(&self) -> String {
        let mut note = self.folder.status.clone();
        if !self.folder.folder && self.find.wrapped {
            if !note.is_empty() {
                note.push_str("　");
            }
            note.push_str(t("已繞回"));
        }
        note
    }

    /// 輸入與選項：搜尋框與選項、搜尋範圍、（展開時的）取代欄。`close_here` 是關閉鈕要不要放在第一列的最右邊。
    fn find_controls(&mut self, ui: &mut egui::Ui, close_here: bool) -> Option<Action> {
        let mut action = None;
        let folder_scope = self.folder.folder;
        let running = self.folder.is_running();
        let query_empty = self.find.query.is_empty();
        let can_step = if folder_scope {
            !self.folder.hits.is_empty()
        } else {
            !query_empty
        };
        // 資料夾範圍：目前的搜尋條件就是上一次搜尋用的（而且有結果）：Enter 走下一筆，不再重搜
        let search_is_current = folder_scope
            && !self.folder.hits.is_empty()
            && self.folder.is_current(&self.find.query, self.find.opts);
        let can_replace_one = if folder_scope {
            self.folder.selected.is_some()
        } else {
            !query_empty
        };
        let can_replace_all = if folder_scope {
            !self.folder.hits.is_empty()
        } else {
            !query_empty
        };

        // 第一列：搜尋框、三個選項、搜尋／停止、上一筆／下一筆。按鈕都是同一種尺寸、緊接在選項後面
        ui.horizontal(|ui| {
            tight_buttons(ui);
            // 搬移面板的把手（在展開取代欄的 > 左邊）
            if find_grip(ui) {
                action = Some(Action::BeginSearchDrag);
            }
            let chevron = if self.find.show_replace {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            if icons::small_button(ui, chevron, t("顯示或隱藏取代 (Ctrl+H)"), true).clicked()
            {
                self.find.show_replace = !self.find.show_replace;
            }

            if self.focus_find {
                // 把搜尋框內的文字全選，直接輸入就能取代舊的搜尋字串
                let len = self.find.query.chars().count();
                let mut state =
                    egui::TextEdit::load_state(ui.ctx(), find_input_id()).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
                state.store(ui.ctx(), find_input_id());
                ui.memory_mut(|m| m.request_focus(find_input_id()));
                self.focus_find = false;
            }

            // 搜尋框吃剩下的寬度（窄的時候先縮搜尋框，右邊的按鈕才不會被擠出窗格）
            // 右邊的按鈕：三個選項、（資料夾範圍的）搜尋鈕、上一筆、下一筆、關閉，每個 22 像素加間距。
            // 精確扣掉它們需要的寬度：寬度夠就讓搜尋框維持原本的大小（選項緊接在後面、多餘的空間留在右邊），
            // 窄到沒有空間了才縮減搜尋框
            let buttons = if folder_scope { 7.0 } else { 6.0 };
            let query_w = (visible_width(ui) - buttons * (SMALL_BUTTON_W + BUTTON_GAP) - FIND_GRIP_W - BUTTON_GAP - 2.0)
                .clamp(40.0, 260.0);
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.find.query)
                    .id(find_input_id())
                    .hint_text(t("尋找"))
                    .desired_width(query_w),
            );
            // 目前文件範圍：邊打字邊搜尋（結果表格自己會跟著更新）；資料夾範圍要按 Enter 才開始
            if input.changed() && !folder_scope {
                action = Some(Action::FindChanged);
            }
            if input.lost_focus() {
                let (enter, shift, escape) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Enter),
                        i.modifiers.shift,
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                if enter {
                    // 資料夾範圍：條件改過（或還沒搜過）按 Enter 是搜尋，搜完之後再按 Enter 就是走下一筆
                    action = Some(if folder_scope && !search_is_current {
                        Action::RunFolderSearch
                    } else if shift {
                        Action::FindPrev
                    } else {
                        Action::FindNext
                    });
                    input.request_focus(); // 連按 Enter 可以一路找下去
                } else if escape {
                    action = Some(Action::CloseFind);
                }
            }

            let mut changed = false;
            changed |= option_toggle(
                ui,
                Icon::CaseSensitive,
                t("區分大小寫"),
                &mut self.find.opts.case_sensitive,
            );
            changed |= option_toggle(
                ui,
                Icon::WholeWord,
                t("完整單字（前後不可緊鄰字母、數字或底線）"),
                &mut self.find.opts.whole_word,
            );
            // 規則表達式：tooltip 是基本語法速查加完整說明的連結（滑鼠移到 tooltip 上也不會消失）
            let regex_on = self.find.opts.regex;
            if icons::small_toggle_rich(ui, Icon::Regex, t("規則表達式"), regex_on, regex_help)
                .clicked()
            {
                self.find.opts.regex = !regex_on;
                changed = true;
            }
            if changed && !folder_scope {
                action = Some(Action::FindChanged);
            }

            if folder_scope {
                if running {
                    if icons::small_button(ui, Icon::Stop, t("停止搜尋"), true).clicked() {
                        action = Some(Action::StopFolderSearch);
                    }
                } else if icons::small_button(ui, Icon::Search, t("開始搜尋 (Enter)"), !query_empty)
                    .clicked()
                {
                    action = Some(Action::RunFolderSearch);
                }
            }
            let (prev_tip, next_tip) = if folder_scope {
                (t("上一筆結果 (Shift+F3)"), t("下一筆結果 (F3)"))
            } else {
                (
                    t("上一筆 (Shift+Enter 或 Shift+F3)"),
                    t("下一筆 (Enter 或 F3)"),
                )
            };
            if icons::small_button(ui, Icon::ChevronUp, prev_tip, can_step).clicked() {
                action = Some(Action::FindPrev);
            }
            if icons::small_button(ui, Icon::ChevronDown, next_tip, can_step).clicked() {
                action = Some(Action::FindNext);
            }

            if close_here {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::small_button(ui, Icon::Close, t("關閉 (Esc)"), true).clicked() {
                        action = Some(Action::CloseFind);
                    }
                });
            }
        });

        // 第二列：搜尋範圍。資料夾開啟時才有「包含子資料夾」、資料夾路徑與檔名過濾
        ui.horizontal(|ui| {
            tight_buttons(ui);
            // 與上一列的展開鈕對齊
            ui.add_space(FIND_GRIP_W + 22.0 + 2.0 * ui.spacing().item_spacing.x);
            let mut on = folder_scope;
            if option_toggle(
                ui,
                Icon::Folder,
                t("在資料夾的檔案中尋找（預設是目前分頁的檔案所在的資料夾）；關閉時只搜尋目前文件 (Ctrl+Shift+F)"),
                &mut on,
            ) {
                action = Some(Action::SetFolderScope(on));
            }
            // 只在選取的文字範圍內搜尋（資料夾範圍沒有這個概念）
            if !folder_scope {
                let mut in_selection = self.find.scope.is_some();
                if option_toggle(
                    ui,
                    Icon::InSelection,
                    t("只在選取的文字範圍內尋找與取代（先選取文字再按；編輯區會用淡色標出範圍）"),
                    &mut in_selection,
                ) {
                    action = Some(Action::SetFindScope(in_selection));
                }
            }
            if folder_scope {
                let mut recursive = self.folder.recursive;
                if option_toggle(ui, Icon::Subfolders, t("包含子資料夾"), &mut recursive) {
                    action = Some(Action::SetRecursive(recursive));
                }
                // 窄的時候資料夾與檔名過濾的輸入框一起縮（選擇資料夾鈕與「檔名」標籤固定要有位置）
                let room = (visible_width(ui) - 80.0).max(60.0);
                let filter_w = (room * 0.4).clamp(40.0, 150.0);
                let dir = ui.add(
                    egui::TextEdit::singleline(&mut self.folder.dir)
                        .id(folder_dir_id())
                        .hint_text(t("資料夾"))
                        .desired_width((room - filter_w - 8.0).max(30.0)),
                );
                if dir.changed() {
                    self.folder.dir_custom = true;
                }
                if icons::small_button(ui, Icon::Open, t("選擇資料夾…"), true).clicked() {
                    action = Some(Action::PickSearchFolder);
                }
                ui.label(t("檔名"));
                let filter = ui.add(
                    egui::TextEdit::singleline(&mut self.folder.filter)
                        .id(folder_filter_id())
                        .hint_text("*.rs;*.toml")
                        .desired_width(filter_w),
                );
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if enter && (dir.lost_focus() || filter.lost_focus()) {
                    action = Some(if search_is_current { Action::FindNext } else { Action::RunFolderSearch });
                }
            } else {
                ui.label(egui::RichText::new(t("目前文件")).color(ui.visuals().weak_text_color()));
            }
        });

        if self.find.show_replace {
            ui.horizontal(|ui| {
                tight_buttons(ui); // 要先縮間距，下面的對齊寬度才會跟上一列一致
                // 與上一列的展開鈕對齊
                ui.add_space(FIND_GRIP_W + 22.0 + 2.0 * ui.spacing().item_spacing.x);
                let input = ui.add(
                    egui::TextEdit::singleline(&mut self.find.replacement)
                        .id(replace_input_id())
                        .hint_text(t("取代為"))
                        .desired_width(240.0),
                );
                let input = if self.find.opts.regex {
                    input.on_hover_text(t(
                        "規則表達式模式：可用 $1、${名稱} 代入群組，\\n、\\t 代表換行與跳位，字面的 $ 請寫成 $$",
                    ))
                } else {
                    input
                };
                if input.lost_focus() {
                    let (enter, escape) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::Enter),
                            i.key_pressed(egui::Key::Escape),
                        )
                    });
                    if enter {
                        action = Some(Action::ReplaceOne);
                        input.request_focus();
                    } else if escape {
                        action = Some(Action::CloseFind);
                    }
                }
                let one_tip = if folder_scope {
                    t("取代表格裡選取的這一筆 (Enter)")
                } else {
                    t("取代這一筆 (Enter)")
                };
                if icons::small_button(ui, Icon::ReplaceOne, one_tip, can_replace_one).clicked() {
                    action = Some(Action::ReplaceOne);
                }
                let all_tip = if folder_scope {
                    t("在結果裡所有的檔案中全部取代")
                } else {
                    t("全部取代")
                };
                if icons::small_button(ui, Icon::ReplaceAll, all_tip, can_replace_all).clicked() {
                    action = Some(Action::ReplaceAll);
                }
            });
        }

        action
    }

    /// 結果區：資料夾範圍上面是檔案表格（檔名、命中筆數），下面是選取的那個檔案的命中表格（行數、命中處附近的文字）；
    /// 目前文件範圍只有一個檔案，只顯示命中表格。搜尋進行中結果就會一筆筆加進來；點檔案或命中就開啟並跳到命中處，
    /// 表格有焦點時可以用鍵盤移動。
    fn results_ui(&mut self, ui: &mut egui::Ui, part: ResultsPart) -> Option<Action> {
        let mut action = None;
        if part != ResultsPart::Files {
            // 滑鼠按在表格外面：表格不再有鍵盤焦點
            let pressed_outside = ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !self.folder.table_rect.contains(p) && !self.folder.files_rect.contains(p)
                    })
            });
            if pressed_outside {
                self.folder.table_focus = false;
            }
            self.folder.table_rect = ui.available_rect_before_wrap();
            if part == ResultsPart::All {
                self.folder.files_rect = egui::Rect::NOTHING;
            }
        } else {
            self.folder.files_rect = ui.available_rect_before_wrap();
        }
        // 表格有焦點時用鍵盤移動選取的那一筆（跨檔案連續移動）
        let total = self.folder.hits.len();
        if part != ResultsPart::Files && self.folder.table_focus && total > 0 {
            use egui::Key::{ArrowDown, ArrowUp, End, Home, PageDown, PageUp};
            let cur = self.folder.selected;
            let (up, down, pgup, pgdn, home, end) = ui.input_mut(|i| {
                let k = |i: &mut egui::InputState, key| i.consume_key(egui::Modifiers::NONE, key);
                (
                    k(i, ArrowUp),
                    k(i, ArrowDown),
                    k(i, PageUp),
                    k(i, PageDown),
                    k(i, Home),
                    k(i, End),
                )
            });
            let to = if down {
                Some(cur.map_or(0, |c| (c + 1).min(total - 1)))
            } else if up {
                Some(cur.map_or(total - 1, |c| c.saturating_sub(1)))
            } else if pgdn {
                Some(cur.map_or(0, |c| (c + 10).min(total - 1)))
            } else if pgup {
                Some(cur.map_or(total - 1, |c| c.saturating_sub(10)))
            } else if home {
                Some(0)
            } else if end {
                Some(total - 1)
            } else {
                None
            };
            if let Some(i) = to {
                action = Some(Action::GotoHit(i));
            }
        }
        let groups = self.folder.file_groups();
        let in_group =
            |g: &folder_search::FileGroup, i: usize| i >= g.start && i < g.start + g.count;
        // 筆數、進度之類的說明接在標題後面：有檔案清單就接在「檔案」後面，否則接在「命中項目」後面
        let has_files = !(self.folder.text_scope || groups.is_empty());
        let note = self.status_note();
        let (files_note, hits_note) = if has_files {
            (note, String::new())
        } else {
            (String::new(), note)
        };
        let shown = self
            .folder
            .selected
            .and_then(|s| groups.iter().position(|g| in_group(g, s)))
            .unwrap_or(0);
        // 寬版面檔案與命中分兩次畫：先畫的檔案只看一眼，後畫的命中才把它取走
        let scroll = if part == ResultsPart::Files {
            self.folder.scroll_to.map(|(i, _)| i)
        } else {
            self.folder.scroll_to.take().map(|(i, _)| i)
        };
        // 寬而矮的窗格：兩個表格左右排；窄而高的窗格：上下排（窗格大小變了就跟著換）。
        // 兩個表格中間有一條可以拖的分隔條，自由調整空間比；雙按分隔條回到預設（上下排時依檔案數決定高度）
        let area = ui.available_rect_before_wrap();
        let size = area.size();
        let side_by_side = size.x >= 560.0 && size.x > size.y * 1.3;
        let (start, count) = groups.get(shown).map_or((0, 0), |g| (g.start, g.count));
        let rel = scroll
            .filter(|i| *i >= start && *i < start + count)
            .map(|i| i - start);
        let target = scroll.and_then(|i| groups.iter().position(|g| in_group(g, i)));
        if part == ResultsPart::Files {
            // 只有一個檔案（目前文件）時沒有檔案清單
            if self.folder.text_scope || groups.is_empty() {
                return None;
            }
            captioned_group(ui, t("檔案"), &files_note, true, |ui| {
                if let Some(a) = self.files_table(ui, &groups, shown, target, None) {
                    action = Some(a);
                }
            });
            return action;
        }
        if part == ResultsPart::Hits || self.folder.text_scope || groups.is_empty() {
            captioned_group(ui, t("命中項目"), &hits_note, true, |ui| {
                if let Some(a) = self.hits_table(ui, start, count, rel) {
                    action = Some(a);
                }
            });
            return action;
        }
        const HANDLE: f32 = 8.0;
        let mut new_split = None;
        let mut reset = false;
        if side_by_side {
            let files_w =
                (size.x * self.folder.split.unwrap_or(0.4)).clamp(120.0, size.x - 120.0 - HANDLE);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // 水平排列的父容器裡，子區塊要明確指定由上往下排，標題才會在框的上面
                let down = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(egui::vec2(files_w, size.y), down, |ui| {
                    captioned_group(ui, t("檔案"), &files_note, true, |ui| {
                        if let Some(a) = self.files_table(ui, &groups, shown, target, None) {
                            action = Some(a);
                        }
                    });
                });
                let (rect, resp) = ui
                    .allocate_exact_size(egui::vec2(HANDLE, size.y), egui::Sense::click_and_drag());
                split_handle(ui, rect, &resp, false);
                if resp.dragged() {
                    new_split = ui
                        .input(|i| i.pointer.interact_pos())
                        .map(|p| (p.x - area.min.x) / size.x);
                }
                reset = resp.double_clicked();
                ui.allocate_ui_with_layout(
                    egui::vec2((size.x - files_w - HANDLE).max(60.0), size.y),
                    down,
                    |ui| {
                        captioned_group(ui, t("命中項目"), &hits_note, true, |ui| {
                            if let Some(a) = self.hits_table(ui, start, count, rel) {
                                action = Some(a);
                            }
                        });
                    },
                );
            });
        } else {
            ui.spacing_mut().item_spacing.y = 0.0;
            match self.folder.split {
                Some(r) => {
                    let files_h = (size.y * r).clamp(70.0, size.y - 70.0 - HANDLE);
                    ui.allocate_ui(egui::vec2(size.x, files_h), |ui| {
                        captioned_group(ui, t("檔案"), &files_note, true, |ui| {
                            if let Some(a) = self.files_table(ui, &groups, shown, target, None) {
                                action = Some(a);
                            }
                        });
                    });
                }
                None => {
                    // 預設：檔案表格只要剛好放得下所有檔案的高度（有上限），命中表格緊接在後面
                    let pitch = ui.text_style_height(&egui::TextStyle::Monospace) + 6.0 + 4.0;
                    let body_h = (groups.len() as f32 * pitch)
                        .min((size.y * 0.4 - TABLE_HEADER_H).max(pitch * 2.0));
                    captioned_group(ui, t("檔案"), &files_note, false, |ui| {
                        if let Some(a) = self.files_table(ui, &groups, shown, target, Some(body_h))
                        {
                            action = Some(a);
                        }
                    });
                }
            }
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(size.x, HANDLE), egui::Sense::click_and_drag());
            split_handle(ui, rect, &resp, true);
            if resp.dragged() {
                new_split = ui
                    .input(|i| i.pointer.interact_pos())
                    .map(|p| (p.y - area.min.y) / size.y);
            }
            reset = resp.double_clicked();
            let hits_h = ui.available_height().max(60.0);
            ui.allocate_ui(egui::vec2(size.x, hits_h), |ui| {
                captioned_group(ui, t("命中項目"), &hits_note, true, |ui| {
                    if let Some(a) = self.hits_table(ui, start, count, rel) {
                        action = Some(a);
                    }
                });
            });
        }
        if reset {
            self.folder.split = None;
        } else if let Some(r) = new_split {
            self.folder.split = Some(r.clamp(0.1, 0.9));
        }
        action
    }

    /// 檔案表格：檔名與命中筆數，點一列就開啟那個檔案的第一筆命中。
    fn files_table(
        &mut self,
        ui: &mut egui::Ui,
        groups: &[folder_search::FileGroup],
        shown: usize,
        scroll: Option<usize>,
        max_height: Option<f32>,
    ) -> Option<Action> {
        use egui_extras::{Column, TableBuilder};
        let mut action = None;
        let folder = &self.folder;
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 6.0;
        let (avail_h, gap_y) = (ui.available_height(), ui.spacing().item_spacing.y);
        let avail_h = max_height.map_or(avail_h, |h| h + TABLE_HEADER_H + gap_y);
        // 筆數欄固定寬度（窄的時候先縮檔名，筆數不會被擠出去）
        const COUNT_W: f32 = 44.0;
        // 筆數離右邊框線的距離（框右邊沒有內邊距，捲軸貼著框線）
        const COUNT_PAD: f32 = 8.0;
        set_stripe(ui);
        let mut table = TableBuilder::new(ui)
            .id_salt("search_files_table")
            .min_scrolled_height(0.0) // 預設至少 200 像素：剩餘空間比它小時表格會超出框、沒有捲軸
            .striped(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            // 檔名欄吃剩下的寬度；捲軸和命中表格一樣是浮在上面的，不預留位置
            .column(Column::remainder().at_least(30.0).clip(true))
            .column(Column::exact(COUNT_W));
        if let Some(i) = scroll {
            table = table.vertical_scroll_offset(centered_offset(
                i,
                groups.len(),
                row_h,
                gap_y,
                avail_h,
            ));
        }
        if let Some(max_h) = max_height {
            // 上下排列：只要剛好放得下所有檔案的高度（有上限），不要撐滿
            table = table.auto_shrink([false, true]).max_scroll_height(max_h);
        }
        table
            .header(TABLE_HEADER_H, |mut header| {
                header.col(|ui| {
                    ui.strong(t("檔名"));
                });
                header.col(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(COUNT_PAD);
                        ui.strong(t("筆數"));
                    });
                });
            })
            .body(|body| {
                body.rows(row_h, groups.len(), |mut row| {
                    let i = row.index();
                    let group = &groups[i];
                    let hit = &folder.hits[group.start];
                    row.set_selected(shown == i);
                    row.col(|ui| {
                        ui.add(
                            egui::Label::new(folder.display_path(hit))
                                .truncate()
                                .selectable(false),
                        )
                        .on_hover_text(hit.path.display().to_string());
                    });
                    row.col(|ui| {
                        // 數字靠右對齊
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(COUNT_PAD);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(group.count.to_string()).monospace(),
                                )
                                .selectable(false),
                            );
                        });
                    });
                    let response = row.response();
                    if response.clicked() {
                        action = Some(Action::GotoHit(group.start));
                    }
                    // 目前文件的結果沒有檔案可以操作，檔案表格就沒有選單
                    if !folder.text_scope {
                        response.context_menu(|ui| {
                            result_menu(ui, folder, group.start, false, &mut action)
                        });
                    }
                });
            });
        action
    }

    /// 命中表格：目前選取的那個檔案的命中（`start` 起算 `count` 筆），行數與命中處附近的文字，命中的字標色。
    /// `scroll` 是要捲到的那一列（相對於這個檔案）。
    fn hits_table(
        &mut self,
        ui: &mut egui::Ui,
        start: usize,
        count: usize,
        scroll: Option<usize>,
    ) -> Option<Action> {
        use egui_extras::{Column, TableBuilder};
        let mut action = None;
        let folder = &self.folder;
        let selected = folder.selected;
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 6.0;
        let (avail_h, gap_y) = (ui.available_height(), ui.spacing().item_spacing.y);
        set_stripe(ui);
        let mut table = TableBuilder::new(ui)
            .id_salt("search_hits")
            .min_scrolled_height(0.0)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(56.0).at_least(40.0).clip(true))
            .column(Column::remainder().at_least(40.0).clip(true));
        if let Some(r) = scroll {
            table = table.vertical_scroll_offset(centered_offset(r, count, row_h, gap_y, avail_h));
        }
        table
            .header(TABLE_HEADER_H, |mut header| {
                header.col(|ui| {
                    ui.strong(t("行數"));
                });
                header.col(|ui| {
                    ui.add_space(HITS_TEXT_PAD);
                    ui.strong(t("內容"));
                });
            })
            .body(|body| {
                body.rows(row_h, count, |mut row| {
                    let r = row.index();
                    let i = start + r;
                    let hit = &folder.hits[i];
                    row.set_selected(selected == Some(i));
                    row.col(|ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new((hit.line + 1).to_string()).monospace(),
                            )
                            .selectable(false),
                        );
                    });
                    row.col(|ui| {
                        ui.add_space(HITS_TEXT_PAD);
                        ui.add(
                            egui::Label::new(hit_job(ui, hit))
                                .truncate()
                                .selectable(false),
                        );
                    });
                    let response = row.response();
                    if response.clicked() {
                        action = Some(Action::GotoHit(i));
                    }
                    response.context_menu(|ui| result_menu(ui, folder, i, true, &mut action));
                });
            });
        action
    }

    /// 狀態列的游標位置文字，例如「行 12，欄 5」；欄的算法依設定的 `wide_cols`。
    fn caret_position_text(&self) -> String {
        let buffer = &self.doc.buffer;
        let caret = self.editor.sel.head.min(buffer.len_chars());
        let line = buffer.line_of_char(caret);
        let col = feditor_core::motion::caret_column(
            buffer.rope(),
            buffer.line_start(line),
            caret,
            usize::from(self.settings.wide_cols),
        );
        tf!("行 {}，欄 {}", line + 1, col)
    }

    /// 狀態列：左邊是檔案狀態，右邊是這個檔案的格式設定（語言、編碼與 BOM、換行、重新載入）。
    /// 這些控制項不放標題，說明都在 tooltip。
    fn status_bar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        if self.doc.terminal.is_some() {
            // 終端機分頁沒有編碼、換行這些文字文件的設定，只顯示名稱
            ui.horizontal(|ui| ui.label(self.doc.name()));
            return None;
        }
        let mut action = None;
        ui.horizontal(|ui| {
            tight_buttons(ui);
            let path = self
                .doc
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| self.doc.name());
            // 整列由右往左排：先放右側的格式控制項，最後讓路徑吃掉剩下的空間，放不下時截斷。
            // 這樣路徑很長時，也不會和右邊的控制項重疊。（未儲存的標示在標題列，這裡不重複。）
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 由右往左加入，所以畫面上由左到右的順序是：語言、編碼（含 BOM）、換行、重新載入

                // 重新載入：點擊後彈出編碼清單
                let can_reload = self.doc.path.is_some();
                let reload = icons::small_button(
                    ui,
                    Icon::Reload,
                    t("以指定編碼重新讀取目前的檔案（自動偵測錯誤時使用）"),
                    can_reload,
                );
                egui::Popup::menu(&reload).show(|ui| {
                    no_hover_outline(ui);
                    ui.label(t("重新載入為："));
                    for enc in common_encodings() {
                        if ui.button(enc.name()).clicked() {
                            action = Some(Action::Reload(enc));
                            ui.close();
                        }
                    }
                });

                no_hover_outline(ui);
                let le_width = combo_width(ui, LineEnding::ALL.iter().map(|le| le.label()));
                egui::ComboBox::from_id_salt("line_ending")
                    .icon(icons::combo_chevron)
                    .width(le_width)
                    .selected_text(self.doc.format.line_ending.label())
                    .show_ui(ui, |ui| flat_list(ui, |ui| {
                        for le in LineEnding::ALL {
                            let selected = self.doc.format.line_ending == le;
                            if ui.selectable_label(selected, le.label()).clicked() {
                                self.doc.set_line_ending(le);
                            }
                        }
                    }))
                    .response
                    .on_hover_text(t("換行格式（存檔時使用）"));

                // 編碼與 BOM 合在同一個清單：UTF-8、UTF-16 的「帶 BOM」各自是獨立的一項
                let mut chosen = None;
                let labels: Vec<String> = format_choices()
                    .iter()
                    .map(|(e, b)| format_label(e, *b))
                    .collect();
                let enc_width = combo_width(ui, labels.iter().map(String::as_str));
                let (cur_enc, cur_bom) = (self.doc.format.encoding, self.doc.format.bom);
                let cur_label = format_label(cur_enc, cur_bom);
                egui::ComboBox::from_id_salt("encoding")
                    .icon(icons::combo_chevron)
                    .width(enc_width)
                    .selected_text(cur_label.as_str())
                    .show_ui(ui, |ui| flat_list(ui, |ui| {
                        for ((enc, bom), label) in format_choices().into_iter().zip(&labels) {
                            let selected = *label == cur_label;
                            if ui.selectable_label(selected, label).clicked() {
                                chosen = Some((enc, bom));
                            }
                        }
                    }))
                    .response
                    .on_hover_text(t("編碼與 BOM（存檔時使用）。無法表示的字元會讓存檔失敗，不會被替換"));
                if let Some((enc, bom)) = chosen {
                    self.doc.set_encoding(enc);
                    self.doc.set_bom(bom);
                    self.pending_editor_focus = true; // 選完編碼，鍵盤焦點回到編輯區
                }

                // 語言（語法上色）：「自動」依副檔名，沒有檔名時看內容猜
                let current = self.doc.lang;
                let resolved = syntax::resolve(current, self.doc.path.as_deref(), &self.doc.buffer);
                let shown = resolved.map_or(t("純文字"), |l| l.name);
                let langs = syntax::all_languages();
                let lang_width = combo_width(ui, langs.iter().map(|l| l.name).chain([t("純文字"), t("自動")]));
                let mut picked = None;
                egui::ComboBox::from_id_salt("language")
                    .icon(icons::combo_chevron)
                    .width(lang_width)
                    .selected_text(shown)
                    .show_ui(ui, |ui| flat_list(ui, |ui| {
                        if ui.selectable_label(current == syntax::LangChoice::Auto, t("自動")).clicked() {
                            picked = Some(syntax::LangChoice::Auto);
                        }
                        if ui.selectable_label(current == syntax::LangChoice::Plain, t("純文字")).clicked() {
                            picked = Some(syntax::LangChoice::Plain);
                        }
                        for l in &langs {
                            let choice = syntax::LangChoice::Named(l.name);
                            if ui.selectable_label(current == choice, l.name).clicked() {
                                picked = Some(choice);
                            }
                        }
                    }))
                    .response
                    .on_hover_text(t("語言（語法上色）。自動：依副檔名，沒有檔名時看內容判斷；也可以手動指定"));
                if let Some(choice) = picked {
                    self.doc.lang = choice;
                    self.pending_editor_focus = true; // 選完語言，鍵盤焦點回到編輯區
                }

                // 執行環境（語言的左邊，前後各有分隔線自成一組）：Python、能判斷出直譯器的 shell 腳本才顯示。
                // 做成和語言、編碼一樣的下拉清單，看得出來可以點；清單裡有所有候選、手動改選、重新搜尋
                // 有專案設定檔的檔案另外有專案命令（Cargo.toml、package.json… 裡的命令），放在同一個清單的下一段
                let rule = self.run_rule();
                let lang = self.run_lang().filter(|l| self.project_runtime.supports(l));
                let project_found = self.project_commands(ui.ctx());
                if (rule.is_some() || project_found.as_ref().is_some_and(|p| !p.is_empty()))
                    && let Some(file) = self.doc.path.as_deref()
                    && let Some(dir) = file.parent()
                {
                    // 手動選擇依專案、依直譯器種類記住（Python 與各種 shell 各選各的）；專案命令另外用「專案#cmd:語言」記
                    let root = runtime_env::project_root(dir).display().to_string();
                    let project = rule.map(|r| runtime_env::choice_key(r, &root)).unwrap_or_else(|| root.clone());
                    let manual = rule.and_then(|_| self.settings.runtime_choices.get(&project).cloned());
                    let command_key = lang.map(|l| project_cmd::command_choice_key(l, &root)).unwrap_or_default();
                    let manual_command = self.settings.runtime_choices.get(&command_key).cloned();
                    let found = rule.and_then(|r| self.runtime.get(ui.ctx(), r, dir));
                    let label = rule.map_or_else(|| lang.unwrap_or_default().to_owned(), |r| r.label.to_owned());
                    let active = project_cmd::active(manual_command.as_deref(), manual.as_deref(), found.as_deref(), project_found.as_deref());
                    let pending = rule.is_some() && found.is_none();
                    let text = match &active {
                        project_cmd::Active::Command(c) => c.label.clone(),
                        project_cmd::Active::Interpreter(item) => match rule {
                            Some(rule) => format!("{} · {}", runtime_env::describe(rule, item), item.candidate.origin),
                            None => String::new(),
                        },
                        project_cmd::Active::None if pending => format!("{label}…"),
                        project_cmd::Active::None if project_found.as_ref().is_some_and(|p| !p.commands.is_empty()) => t("選擇專案命令…").to_owned(),
                        project_cmd::Active::None => tf!("{}：找不到", label),
                    };
                    status_separator(ui);
                    // 找不到的時候，旁邊直接放一個重新搜尋鈕（剛建好環境、剛裝好工具不用先打開清單）
                    let not_found = matches!(active, project_cmd::Active::None) && !pending && project_found.as_ref().is_none_or(|p| p.commands.is_empty());
                    if not_found && icons::small_button(ui, Icon::Reload, t("重新搜尋執行環境"), true).clicked() {
                        action = Some(Action::RefreshRuntime(dir.to_path_buf()));
                    }
                    let command_active = matches!(active, project_cmd::Active::Command(_));
                    egui::ComboBox::from_id_salt("runtime_env")
                        .icon(icons::combo_chevron)
                        .width(combo_width(ui, [text.as_str()]))
                        .height(420.0) // 直接列出的專案命令（MAX_LISTED 個）不用捲動就看得完
                        .selected_text(text.as_str())
                        .show_ui(ui, |ui| {
                            flat_list(ui, |ui| {
                                let weak = |ui: &egui::Ui, text: String| egui::RichText::new(text).color(ui.visuals().weak_text_color());
                                if let Some(rule) = rule {
                                    ui.label(weak(ui, tf!("{} 執行環境", rule.label)));
                                    if ui.selectable_label(manual.is_none() && manual_command.is_none(), t("自動")).clicked() {
                                        action = Some(Action::SetRuntime(project.clone(), None));
                                    }
                                    for item in found.iter().flat_map(|r| r.items.iter()) {
                                        let c = &item.candidate;
                                        let label = match &item.version {
                                            Some(_) => format!("{} · {}  ({})", runtime_env::describe(rule, item), c.origin, c.program.display()),
                                            None => format!("{}（{}）", c.program.display(), t("無法執行")),
                                        };
                                        let selected = !command_active && manual.as_deref() == Some(c.key().as_str());
                                        if ui.add_enabled(item.version.is_some(), egui::Button::selectable(selected, label)).clicked() {
                                            action = Some(Action::SetRuntime(project.clone(), Some(c.key())));
                                        }
                                    }
                                }
                                // 專案命令：只放確認能執行的；工具用不了的只留一行不能按的說明（不放按了也執行不了的項目）
                                if let Some(found_project) = project_found.as_ref().filter(|p| !p.is_empty()) {
                                    if rule.is_some() {
                                        ui.separator();
                                    }
                                    let heading = if found_project.sources.is_empty() {
                                        t("專案命令").to_owned()
                                    } else {
                                        tf!("專案命令（{}）", found_project.sources.join(", "))
                                    };
                                    ui.label(weak(ui, heading));
                                    if rule.is_none() && found_project.commands.iter().any(|c| c.auto) && ui.selectable_label(manual_command.is_none(), t("自動")).clicked() {
                                        action = Some(Action::SetProjectCommand(command_key.clone(), None));
                                    }
                                    let mut command_item = |ui: &mut egui::Ui, c: &project_cmd::ProjectCommand| {
                                        let selected = matches!(&active, project_cmd::Active::Command(a) if a.id == c.id);
                                        if ui.add(egui::Button::selectable(selected, c.label.as_str())).on_hover_text(c.tooltip()).clicked() {
                                            action = Some(Action::SetProjectCommand(command_key.clone(), Some(c.id.clone())));
                                        }
                                    };
                                    let (listed, more) = found_project.commands.split_at(found_project.commands.len().min(project_cmd::MAX_LISTED));
                                    for c in listed {
                                        command_item(ui, c);
                                    }
                                    // 命令太多（package.json 常有幾十個腳本）：其餘收進子選單，太長可以捲動
                                    if !more.is_empty() {
                                        ui.menu_button(tf!("更多…（{}）", more.len()), |ui| {
                                            egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                                                flat_list(ui, |ui| {
                                                    for c in more {
                                                        command_item(ui, c);
                                                    }
                                                });
                                            });
                                        });
                                    }
                                    for notice in &found_project.notices {
                                        let line = ui.label(weak(ui, notice_text(notice)));
                                        if !notice.hint.is_empty() {
                                            line.on_hover_text(tf!("安裝提示：{}", notice.hint));
                                        }
                                    }
                                }
                                ui.separator();
                                if ui.button(t("重新搜尋")).clicked() {
                                    action = Some(Action::RefreshRuntime(dir.to_path_buf()));
                                }
                            })
                        })
                        .response
                        .on_hover_text(t("執行環境（自動搜尋）。點一下可以改選別的直譯器"));
                    status_separator(ui);
                }

                // 游標位置（畫面上在語言的左邊）：行、欄都從 1 起算
                ui.label(self.caret_position_text())
                    .on_hover_text(t("游標位置（行、欄）。全形字（中日韓文字等）算 1 欄或 2 欄，可在設定面板的「欄號」調整"));

                // 左側：路徑（剩下的空間全給它，放不下就截斷，完整路徑看 tooltip）
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(&path).truncate())
                        .on_hover_text(&path);
                });
            });
        });
        action
    }

    /// 輸出面板的標題列：展開／收合鈕、標題、（收合時）最後一則訊息，右邊是清除鈕。
    fn output_header(&self, ui: &mut egui::Ui, expanded: bool) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            tight_buttons(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let has_log = !self.log.is_empty();
                if icons::small_button(ui, Icon::Clear, t("清除輸出"), has_log).clicked() {
                    action = Some(Action::ClearLog);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (icon, tip) = if expanded {
                        (Icon::ChevronDown, t("收合輸出"))
                    } else {
                        (Icon::ChevronUp, t("展開輸出"))
                    };
                    if icons::small_button(ui, icon, tip, true).clicked() {
                        action = Some(Action::ToggleOutput);
                    }
                    ui.label(t("輸出"));
                    // 收合時還是看得到最後一則訊息（例如「已儲存」），一行放不下就截斷
                    if !expanded {
                        if let Some((kind, text)) = self.log.last() {
                            let color = match kind {
                                LogKind::Error => ui.visuals().error_fg_color,
                                LogKind::Warn => ui.visuals().warn_fg_color,
                                _ => ui.visuals().weak_text_color(),
                            };
                            ui.add(
                                egui::Label::new(egui::RichText::new(text).color(color)).truncate(),
                            )
                            .on_hover_text(text);
                        }
                    }
                });
            });
        });
        action
    }

    fn output_panel(&self, ui: &mut egui::Ui) -> Option<Action> {
        let action = self.output_header(ui, true);
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (kind, text) in &self.log {
                    let rich = egui::RichText::new(text).monospace();
                    let rich = match kind {
                        LogKind::Error => rich.color(ui.visuals().error_fg_color),
                        LogKind::Warn => rich.color(ui.visuals().warn_fg_color),
                        LogKind::Info => rich.color(ui.visuals().weak_text_color()),
                        LogKind::Output => rich,
                    };
                    ui.label(rich);
                }
            });
        action
    }
}

impl eframe::App for App {
    /// 圓角外面要完全透明。
    #[cfg(target_os = "linux")]
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    #[cfg(target_os = "linux")]
    fn on_exit(&mut self) {
        window_shadow::stop();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // 系統的選檔交談窗開著時，這個視窗不接受鍵盤輸入（快捷鍵、打字、終端機都不行），滑鼠由遮罩擋住
        if self.picking.is_some() && self.modal.is_none() {
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key { .. }
                            | egui::Event::Text(_)
                            | egui::Event::Ime(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Copy
                            | egui::Event::Cut
                    )
                });
            });
        }
        // 這個畫面要開的網頁連結改用系統的方式開（Windows；原因見 open_url.rs）。離開函式時才處理，所以中途 return 也不會漏
        let _open_urls = open_url::OpenUrlGuard(ctx.clone());
        window_chrome::window_background(ui); // Linux：圓角底色與陰影

        // macOS：紅黃綠按鈕對齊工具列；全螢幕時工具列左邊不用留位置
        #[cfg(target_os = "macos")]
        {
            let fs = mac_titlebar::sync(_frame);
            if window_chrome::set_fullscreen(&ctx, fs) {
                ctx.request_repaint();
            }
        }

        // Windows：視窗出現後把 exe 的圖示設成工作列用的大圖示（只做一次）
        #[cfg(windows)]
        win_icon::apply_once();

        // macOS：Finder 的「打開方式」送來的路徑
        #[cfg(target_os = "macos")]
        {
            let mut paths = macos_open::take();
            if !paths.is_empty() {
                self.pending_runs.extend(default_terminal::take_runnable(
                    &mut paths,
                    &mut self.cli_paths,
                    self.default_terminal,
                ));
                // 命令列的 `檔案:行:欄` 也會被 macOS 當成「要開啟的檔案」再送一次：一樣拆開
                for t in paths.iter().map(|p| cli::parse_target(p)) {
                    self.startup_paths.push(t.path.clone());
                    if t.line.is_some() {
                        self.startup_goto.push(t);
                    }
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        // macOS：點了 ssh:// 連結
        #[cfg(target_os = "macos")]
        {
            let urls = macos_open::take_urls();
            if !urls.is_empty() {
                self.queue_ssh(urls);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        #[cfg(target_os = "macos")]
        self.ask_next_run();
        self.ask_next_ssh();
        // Windows：系統交給預設終端機的主控台程式，各開一個分頁，並把視窗叫到前面（使用者剛啟動了它）
        #[cfg(windows)]
        if self.adopt_waiting_programs(&ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        // 別的 FEditor 轉交來的路徑：加進待開清單，並把視窗叫到前面
        let mut sends = Vec::new();
        if let Some(rx) = &self.incoming {
            let mut any = false;
            while let Ok(mut req) = rx.try_recv() {
                if let Some(send) = req.send.take() {
                    sends.push(send);
                    continue;
                }
                if let Some(run) = req.run.take() {
                    self.pending_terminals.push(run);
                    any = true; // 使用者剛啟動了它：把視窗叫到前面
                    continue;
                }
                if let Some(install) = req.install.take() {
                    self.pending_installs.push_back(install);
                    // 要使用者確認，所以把視窗叫到前面（`terminal` 系列才是不動視窗的）
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    continue;
                }
                let paths: Vec<PathBuf> = req.targets.iter().map(|t| t.path.clone()).collect();
                self.startup_goto
                    .extend(req.targets.into_iter().filter(|t| t.line.is_some()));
                if let Some(done) = req.done {
                    self.pending_waits
                        .push(wait_files::Waiter::new(paths.clone(), done));
                }
                self.startup_paths.extend(paths);
                any = true;
            }
            if any {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        for run in std::mem::take(&mut self.pending_terminals) {
            self.run_from_command_line(run);
        }
        // 配對：背景配對的結果；接收端有人配對成功、或命令列改了通訊錄，就重讀
        while let Ok(result) = self.lan_pair_rx.try_recv() {
            match result {
                Ok(machine) => {
                    self.lan_reload_book();
                    self.show_notice(
                        t("配對成功"),
                        tf!("已和「{}」配對。之後可以用 feditor terminal send --host 位址 -t 終端機 \"文字\" -e 傳訊息給它。", machine.name),
                    );
                    *self.lan_form.borrow_mut() = Default::default();
                }
                Err(e) => self.show_notice(t("配對失敗"), e),
            }
        }
        if self
            .lan_state
            .as_ref()
            .is_some_and(|s| s.changed.swap(false, std::sync::atomic::Ordering::SeqCst))
        {
            self.lan_reload_book();
            self.push(LogKind::Info, t("有一台機器和這台配對成功了").to_owned());
        }
        // 區網上另一台機器送來的（`lan.rs` 已經驗證過配對、只放行 send／list／name）
        if let Some(rx) = &self.lan_rx {
            while let Ok(mut req) = rx.try_recv() {
                if let Some(send) = req.send.take() {
                    sends.push(send);
                }
            }
        }
        // `feditor terminal …`：送文字按鍵、開新終端機、查名稱、列清單（不動視窗與焦點），結果回給對方
        for send in sends {
            let result = self.handle_send(&send);
            let _ = send.reply.send(result);
        }
        // `feditor install`：等的指令已經逾時放棄了，就把還開著的安裝對話框關掉
        if self
            .modal
            .as_ref()
            .is_some_and(|m| matches!(&m.then, Then::InstallExtension(job) if job.is_expired()))
        {
            self.modal = None;
            self.push(LogKind::Info, t("安裝要求已逾時，沒有安裝").to_owned());
        }
        // 沒有別的對話框時才問使用者（一次一個）；逾時的要求直接略過
        while !self.is_asking()
            && let Some(request) = self.pending_installs.pop_front()
        {
            if request.expired.load(std::sync::atomic::Ordering::SeqCst) {
                continue;
            }
            self.begin_install(request);
        }
        self.poll_picking(&ctx);
        self.ask_macro_dialog();
        // 有對話框在等回答時先不開（資料夾的選檔交談窗不能疊上去），等對話框關了再處理
        if !self.startup_paths.is_empty() && !self.is_asking() {
            let paths = std::mem::take(&mut self.startup_paths);
            let last = paths.last().cloned();
            self.open_dropped(paths, &ctx);
            for t in std::mem::take(&mut self.startup_goto) {
                self.goto_position(&t);
            }
            // 跳位置會切換分頁：最後回到最後開的那個檔案
            if let Some((pane, i)) = last.and_then(|p| self.find_open_path(&p)) {
                self.focus_pane(pane);
                self.switch_tab(i);
            }
            self.waiters.append(&mut self.pending_waits);
        }
        // 在等檔案關閉的 `feditor --wait`：那些檔案都不在分頁裡了（關掉、或根本沒開成）就回覆對方
        if !self.waiters.is_empty() {
            let dirty = self.dirty_paths();
            let mut waiters = std::mem::take(&mut self.waiters);
            waiters.retain_mut(|w| {
                !w.poll(
                    |p| self.find_open_path(p).is_some(),
                    |p| dirty.iter().any(|d| d == p),
                    wait_files::disk_stamp,
                )
            });
            self.waiters = waiters;
            if !self.waiters.is_empty() {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        // 組字內容已經被直接寫進編輯區：輸入法稍後送來的同內容 Commit 要丟掉（見 swallow_ime）
        if let Some((text, left)) = self.editor.swallow_ime.take() {
            let mut seen = false;
            ctx.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Ime(egui::ImeEvent::Commit(t)) if *t == text => {
                        seen = true;
                        false
                    }
                    egui::Event::Ime(egui::ImeEvent::Preedit { text: t, .. }) => !t.is_empty(),
                    _ => true,
                });
            });
            if !seen && left > 1 {
                self.editor.swallow_ime = Some((text, left - 1));
            }
        }

        // 從檔案總管拖進來的檔案：開起來；拖曳途中在視窗上蓋一層提示
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            // 放在終端機上：把路徑貼進去（像一般終端機）；其他地方才開成分頁
            let into_terminal = !self.is_asking()
                && drop_position(&ctx)
                    .is_some_and(|pos| self.drop_into_terminal(pos, DropPayload::Paths(&dropped)));
            if !into_terminal {
                // 開在放開位置的窗格（提示也標在那裡）
                if !self.is_asking()
                    && let Some((id, _, _)) =
                        drop_position(&ctx).and_then(|pos| self.drop_target_at(pos))
                {
                    self.focus_pane(id);
                }
                self.open_dropped(dropped, &ctx);
            }
        }
        // 別的程式拖過來的文字：放在終端機上就貼進去，放在編輯區就插在放開的位置
        #[cfg(windows)]
        {
            // 拖著文字經過時，編輯區在游標下標出放開後的插入處（見 editor/view.rs）
            let hover_id = egui::Id::unique("external_text_drop_hover");
            match text_drop::hover(&ctx) {
                Some(pos) => ctx.data_mut(|d| {
                    d.insert_temp(hover_id, pos);
                }),
                None => ctx.data_mut(|d| d.remove::<egui::Pos2>(hover_id)),
            }
        }
        #[cfg(windows)]
        for (text, pos) in text_drop::take(&ctx) {
            if !self.is_asking() {
                self.drop_text_at(&ctx, pos, &text);
            }
        }
        let hovering = ctx.input(|i| i.raw.hovered_files.len());
        if hovering > 0 && !self.is_asking() {
            // 只在游標所在的窗格蓋提示：終端機是貼上路徑，其他窗格是開啟檔案
            if let Some((_, rect, into_terminal)) =
                drop_position(&ctx).and_then(|pos| self.drop_target_at(pos))
            {
                drop_overlay(&ctx, rect, hovering, into_terminal);
            }
        }

        // 要關閉視窗了：先把還沒寫入的設定存起來，並記住開著的分頁
        if ctx.input(|i| i.viewport().close_requested()) {
            self.flush_settings();
            self.save_session();
        }

        // 檔案被別的程式改了、刪了？資料夾監看一有事件、視窗拿回焦點時就檢查；
        // 另外每 5 秒檢查一次當後備（網路磁碟、監看失效的情況）
        let focused = ctx.input(|i| i.focused);
        let changed = self.watch_files(&ctx);
        if focused && !self.was_focused {
            // 在別的視窗（終端機等）建好了虛擬環境，回到編輯器就重新找一次
            self.runtime.refresh(None);
        }
        if changed
            || (focused && !self.was_focused)
            || self.last_disk_check.elapsed() >= Duration::from_secs(5)
        {
            self.last_disk_check = Instant::now();
            self.check_external_changes();
            self.check_background_docs();
        }
        self.was_focused = focused;
        ctx.request_repaint_after(Duration::from_secs(1));

        // 關閉視窗前，若有未儲存的修改先詢問
        if ctx.input(|i| i.viewport().close_requested())
            && !self.all_dirty().is_empty()
            && !self.allow_close
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !self.is_asking() {
                self.close_skipped.clear();
                self.next_close_prompt(&ctx);
            }
        }

        // Tab 的設定（欄寬、是否用空白取代）：先照作用中那份文件的檔案類型設好，後面的輸入、游標欄位換算都用它；
        // 畫每個編輯區的時候會再依各自的文件調整，畫完還原
        self.apply_tab_settings();
        // 輸入法快速打字時偶爾把小寫字母變成大寫（沒按 Shift、Caps Lock 也沒開）：在任何人處理之前改回來
        // （有人用 Caps Lock 切換輸入法的中英文，所以要連輸入法送來的字母一起看，見 ime_case）
        if ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Ime(_)))
        }) {
            let caps = ime_case::caps_lock_on();
            ctx.input_mut(|i| ime_case::fix(&mut i.events, caps));
        }
        // 終端機有鍵盤焦點時，按鍵先給它（要在其他快捷鍵之前）
        self.number_untitled_docs();
        self.pane_arrow_shortcut(&ctx);
        self.terminal_input(&ctx);
        self.sync_terminal_focus(&ctx);
        let paused = self.picking.is_some() || self.macro_run.is_some();
        if !paused {
            self.reap_terminals(&ctx); // 會換分頁：選檔、巨集停在對話框時先不關
        }
        if paused {
            // 開新終端機也會換分頁
        } else if ctx.input_mut(|i| i.consume_shortcut(&terminal_pane::NEW_TERMINAL)) {
            self.new_terminal();
        } else if ctx.input_mut(|i| i.consume_shortcut(&terminal_pane::TOGGLE_TERMINAL)) {
            self.focus_terminal_shortcut(&ctx);
        }
        self.capture_shortcut(&ctx);
        if self.folder.poll() {
            ctx.request_repaint();
        }
        // 使用者在編輯區點了別的地方（選取離開了命中的那一筆）：命中的底色就拿掉
        self.drop_stale_highlight();
        self.sync_search_dock_settings();
        if self.folder.open {
            if self.folder.folder {
                self.sync_search_dir();
            } else {
                self.refresh_doc_search(&ctx);
            }
            self.sync_table_selection();
            self.anchor_results();
            // 輸入焦點在搜尋面板裡（任何一個輸入框、或結果表格）時，按 Esc 關閉面板
            let in_panel = self.folder.table_focus
                || ctx.memory(|m| {
                    [
                        find_input_id(),
                        replace_input_id(),
                        folder_dir_id(),
                        folder_filter_id(),
                    ]
                    .into_iter()
                    .any(|id| m.has_focus(id))
                });
            if in_panel
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.close_find(&ctx);
            }
        }

        // 快捷鍵（Ctrl+Shift+S 要先於 Ctrl+S 檢查，因為 egui 比對修飾鍵時 Ctrl+S 也會吃到它）
        let font_size = self.settings.font_size;
        // 點了預覽窗格之後，縮放調的是預覽的字級；否則調編輯區的
        let preview_zoom = self.preview_focused && self.preview_id().is_some();
        // 點了終端機之後（它有鍵盤焦點），縮放調的是終端機的字級
        let terminal_zoom = self
            .doc
            .terminal
            .as_ref()
            .is_some_and(|t| t.has_focus(&ctx));
        let (zoom_base, zoom_default) = if terminal_zoom {
            (self.settings.terminal_font_size, DEFAULT_TERMINAL_FONT_SIZE)
        } else if preview_zoom {
            (self.settings.preview_font_size, DEFAULT_PREVIEW_FONT_SIZE)
        } else {
            (font_size, DEFAULT_FONT_SIZE)
        };
        let zoom_action = |size: f32| {
            if terminal_zoom {
                Action::SetTerminalFontSize(size)
            } else if preview_zoom {
                Action::SetPreviewFontSize(size)
            } else {
                Action::SetFontSize(size)
            }
        };
        let zoom_delta = ctx.input(|i| i.zoom_delta());
        // 沒有任何輸入框有焦點時，Ctrl+Z／Y 由我們負責（有焦點時由該輸入框自己處理）
        let nothing_focused = ctx.memory(|m| m.focused().is_none());
        // 預覽窗格有輸入焦點：瀏覽鍵要在畫面畫出來之前就拿走，不然編輯區也會跟著動
        if preview_zoom && nothing_focused && !self.is_asking() {
            if let Some(nav) = ctx.input_mut(preview_pane::take_nav_key) {
                self.preview_nav = Some(nav);
            }
        }
        let mut action = ctx.input_mut(|i| {
            if nothing_focused && i.consume_shortcut(&REDO) {
                Some(Action::Redo)
            } else if nothing_focused && i.consume_shortcut(&REDO_Y) {
                Some(Action::Redo)
            } else if nothing_focused && i.consume_shortcut(&UNDO) {
                Some(Action::Undo)
            } else if i.consume_shortcut(&FIND_IN_FILES) {
                Some(Action::ToggleFolderSearch)
            } else if i.consume_shortcut(&TOGGLE_PREVIEW) {
                Some(Action::TogglePreview)
            } else if i.consume_shortcut(&PREV_TAB) {
                Some(Action::PrevTab)
            } else if i.consume_shortcut(&NEXT_TAB) {
                Some(Action::NextTab)
            } else if i.consume_shortcut(&CLOSE_TAB) {
                Some(Action::CloseTab(usize::MAX))
            } else if i.consume_shortcut(&SAVE_AS) {
                Some(Action::SaveAs)
            } else if i.consume_shortcut(&SAVE) {
                Some(Action::Save)
            } else if i.consume_shortcut(&OPEN) {
                Some(Action::Open)
            } else if i.consume_shortcut(&NEW) {
                Some(Action::New)
            } else if i.consume_shortcut(&RERUN) {
                Some(Action::RerunMacro)
            } else if i.consume_shortcut(&FIND) {
                Some(Action::Find { replace: false })
            } else if i.consume_shortcut(&REPLACE) {
                Some(Action::Find { replace: true })
            } else if i.consume_shortcut(&FIND_PREV) {
                // Shift+F3 要先於 F3 檢查，原因同上
                Some(Action::FindPrev)
            } else if i.consume_shortcut(&FIND_NEXT) {
                Some(Action::FindNext)
            } else if i.consume_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_IN)
                || i.consume_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_IN_SECONDARY)
            {
                // Ctrl ＋（含不按 Shift 的 Ctrl ＝）：放大字級
                Some(zoom_action(adjust_font_size(zoom_base, 1.0)))
            } else if i.consume_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_OUT) {
                Some(zoom_action(adjust_font_size(zoom_base, -1.0)))
            } else if i.consume_shortcut(&egui::gui_zoom::kb_shortcuts::ZOOM_RESET) {
                Some(zoom_action(zoom_default))
            } else {
                None
            }
        });
        // 使用者替巨集設定的快捷鍵。觸發時，系統同時送來的字元（Alt+M 的 "m"）要丟掉，
        // 不然巨集跑完之後編輯區還會多出一個字；字元事件有時晚一個影格才到，所以下一個影格也處理。
        if let Some((key, left)) = self.swallow_text.take() {
            ctx.input_mut(|i| drop_key_text(&mut i.events, key));
            if left > 1 {
                self.swallow_text = Some((key, left - 1));
            }
        }
        if action.is_none() {
            // 限定了檔案類型的巨集，目前的檔案不是那種類型時不觸發（按鍵照常交給編輯區）
            let doc_lang = self.doc_lang();
            let hit = self.macros.iter().position(|m| {
                m.applies_to(doc_lang)
                    && m.shortcut
                        .as_ref()
                        .is_some_and(|sc| ctx.input_mut(|i| i.consume_shortcut(sc)))
            });
            if let Some(i) = hit {
                if let Some(sc) = self.macros[i].shortcut {
                    ctx.input_mut(|ev| drop_key_text(&mut ev.events, sc.logical_key));
                    self.swallow_text = Some((sc.logical_key, 1));
                }
                action = Some(Action::RunMacroEntry(i));
            }
        }
        // Ctrl＋滾輪（或觸控板捏合）：egui 以縮放比例表示，換算成字級的加減
        if action.is_none() {
            let steps = zoom_steps(&mut self.zoom_accum, zoom_delta);
            if steps != 0 {
                action = Some(zoom_action(adjust_font_size(zoom_base, steps as f32)));
            }
        }

        #[cfg(target_os = "linux")]
        system_theme::apply(&ctx);
        window_chrome::resize_edges(&ctx); // Linux：視窗邊緣縮放與邊框

        // 自繪標題列：視窗按鈕要貼齊視窗的上緣與右緣，滑過去的底色才會填滿整格，
        // 所以工具列上、下、右不留內縮（高度由 BAR_HEIGHT 決定）
        let mut toolbar_frame = window_chrome::panel_frame(egui::Frame::side_top_panel(ui.style()));
        if window_chrome::EXTENDED {
            // macOS 在上方留一點空，讓工具列上下的空白看起來一樣多，也和紅黃綠按鈕對齊
            toolbar_frame.inner_margin.top = if window_chrome::MAC {
                window_chrome::MAC_TOP_PAD
            } else {
                0
            };
        }
        if window_chrome::CUSTOM {
            toolbar_frame.inner_margin.bottom = 0;
            toolbar_frame.inner_margin.right = 0;
        }
        egui::Panel::top("toolbar")
            .frame(toolbar_frame)
            .show_separator_line(false)
            .show(ui, |ui| {
                if let Some(a) = self.toolbar(ui) {
                    action = Some(a);
                }
            });
        // 下方的面板（狀態列、輸出面板）左右兩端對齊窗格卡片的外緣，不要比圓角框更寬
        let bottom_frame = window_chrome::panel_frame(aligned_panel_frame(ui.style()));
        // 圓角視窗（macOS、Linux）會削到狀態列兩端，狀態列再往內縮一點
        let mut status_frame = bottom_frame.clone();
        let corner = window_chrome::bottom_corner_inset(&ctx);
        status_frame.inner_margin.left += corner;
        status_frame.inner_margin.right += corner;
        egui::Panel::bottom("status")
            .frame(status_frame)
            .show(ui, |ui| {
                if window_chrome::ROUNDED {
                    // 視窗很窄時狀態列會往左超出，不要畫到視窗的圓角外面
                    let inner = ui.max_rect().x_range();
                    ui.shrink_clip_rect(egui::Rect::from_x_y_ranges(inner, egui::Rangef::EVERYTHING));
                }
                if let Some(a) = self.status_bar(ui) {
                    action = Some(a);
                }
            });
        if !self.settings.output_pane {
            // 設定裡關掉了輸出面板：連收合的標題列也不顯示
        } else if self.output_expanded() {
            egui::Panel::bottom("output")
                .frame(bottom_frame.clone())
                .resizable(true)
                .default_size(110.0)
                .show(ui, |ui| {
                    if let Some(a) = self.output_panel(ui) {
                        action = Some(a);
                    }
                });
        } else {
            // 收合：只剩一條標題列。用另一個 id，這樣展開時會回到使用者調整過的高度
            egui::Panel::bottom("output_bar")
                .frame(bottom_frame.clone())
                .show(ui, |ui| {
                    if let Some(a) = self.output_header(ui, false) {
                        action = Some(a);
                    }
                });
        }
        // 窗格是有框線的卡片，不需要工具列下面的分隔線；上方也不多留邊，離工具列近一點（左右與下方維持原本的空隙）
        let central = window_chrome::panel_frame(egui::Frame::central_panel(ui.style())).inner_margin(egui::Margin {
            left: CENTRAL_SIDE_MARGIN,
            right: CENTRAL_SIDE_MARGIN,
            top: 0,
            bottom: CENTRAL_BOTTOM_MARGIN,
        });
        egui::CentralPanel::default().frame(central).show(ui, |ui| {
            if let Some(a) = self.panes_ui(ui) {
                action = Some(a);
            }
        });
        if self.settings_open {
            self.show_settings_area(&ctx, &mut action);
        }
        if self.macro_open {
            self.show_macro_area(&ctx, &mut action);
        }
        self.scheme_editor(&ctx);
        if let Some(mut p) = self.modal.take() {
            match modal::show(&ctx, &p.spec, p.input.as_mut()) {
                Some(answer) => {
                    self.modal_choice = p.input.as_ref().map_or(0, |i| i.choice);
                    self.resolve_modal(p.then, answer, p.input.map(|i| i.text), &ctx)
                }
                None => self.modal = Some(p),
            }
        } else if self.picking.is_some() {
            // 說明為什麼不能操作；交談窗不見了（或那個程式沒有回應）時也能從這裡放棄
            let spec = modal::Spec::new(
                t("正在選擇檔案"),
                t("請在系統的選檔視窗裡選擇。找不到那個視窗時，它可能在其他視窗後面。"),
            )
            .button(t("取消"), modal::Answer::Cancel)
            .no_dismiss();
            if modal::show(&ctx, &spec, None).is_some()
                && let Some((_, then)) = self.picking.take()
            {
                self.paths_picked(then, Vec::new(), &ctx);
            }
        }

        if let Some(a) = action.filter(|_| self.picking.is_none() && self.macro_run.is_none()) {
            self.handle(a, &ctx);
            if self.pending_editor_focus {
                ctx.request_repaint(); // 下一個畫面就把鍵盤焦點移進編輯區
            }
        }

        // 設定有變更：停下來 0.4 秒後才寫入磁碟（字級拖曳時會連續變動，不要每次都寫）
        if let Some(since) = self.settings_dirty_since {
            if since.elapsed() >= Duration::from_millis(400) {
                self.flush_settings();
            } else {
                ctx.request_repaint_after(Duration::from_millis(450));
            }
        }

        // 視窗標題只給工作列、Alt+Tab 用（自繪標題列不畫出來），版本放在設定面板
        let title = format!(
            "{}{} - FEditor",
            self.doc.name(),
            if self.doc.dirty { " ●" } else { "" }
        );
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use feditor_core::Buffer;

    fn app_with(text: &str) -> App {
        let mut app = App::new(None, Settings::default());
        app.doc.buffer = Buffer::from_text(text);
        app.doc.mark_synced();
        app
    }

    #[test]
    fn find_selects_the_match_and_continues_from_the_selection() {
        let mut app = app_with("cat dog cat");
        app.find.query = "cat".to_owned();
        app.find_step(false);
        assert_eq!(app.editor.sel.range(), 0..3);
        app.find_step(false);
        assert_eq!(app.editor.sel.range(), 8..11);
        app.find_step(false); // 繞回
        assert_eq!(app.editor.sel.range(), 0..3);
        assert!(app.find.wrapped);
        app.find_step(true); // 往回找：前面沒有了，繞到結尾
        assert_eq!(app.editor.sel.range(), 8..11);
    }

    #[test]
    fn find_continues_from_where_the_user_moved_the_caret() {
        let mut app = app_with("cat dog cat dog cat");
        app.find.query = "cat".to_owned();
        app.find_step(false);
        // 使用者自己把游標點到第二個 cat 之後
        app.editor.set_caret(&mut app.doc.buffer, 13, false);
        app.find_step(false);
        assert_eq!(app.editor.sel.range(), 16..19);
    }

    #[test]
    fn replace_one_edits_the_buffer_selects_next_and_is_undoable() {
        let mut app = app_with("cat dog cat");
        app.find.query = "cat".to_owned();
        app.find.replacement = "bird".to_owned();
        app.find_step(false);
        app.replace_one();
        assert_eq!(app.doc.text(), "bird dog cat");
        assert!(app.doc.dirty);
        assert_eq!(app.editor.sel.range(), 9..12, "下一個 cat 已被選取");
        app.replace_one();
        assert_eq!(app.doc.text(), "bird dog bird");
        app.editor.undo(&mut app.doc.buffer);
        assert_eq!(app.doc.text(), "bird dog cat");
        app.editor.undo(&mut app.doc.buffer);
        assert_eq!(app.doc.text(), "cat dog cat");
    }

    fn wait_search(app: &mut App) {
        let start = Instant::now();
        while app.folder.is_running() {
            app.folder.poll();
            assert!(start.elapsed() < Duration::from_secs(10), "搜尋沒有結束");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_panel_searches_the_current_document_and_a_click_selects_the_hit() {
        let ctx = egui::Context::default();
        let mut app = app_with("cat\ndog cat\nbird");
        app.folder.open = true;
        app.find.query = "cat".to_owned();
        app.refresh_doc_search(&ctx);
        wait_search(&mut app);
        assert!(app.folder.text_scope);
        assert_eq!(app.folder.hits.len(), 2);
        app.goto_hit(1);
        assert_eq!(app.editor.sel.range(), 8..11, "第二行的 cat");
        assert_eq!(app.folder.selected, Some(1));
        assert!(app.find.reveal, "要捲到命中處");
        // 內容沒變、條件沒變：不會重搜；改了文字就重搜
        app.refresh_doc_search(&ctx);
        assert!(!app.folder.is_running());
        app.doc.buffer.insert(0, "cat\n");
        app.doc.sync();
        app.refresh_doc_search(&ctx);
        wait_search(&mut app);
        assert_eq!(app.folder.hits.len(), 3);
    }

    #[test]
    fn the_table_first_scrolls_to_the_hit_near_the_caret() {
        let ctx = egui::Context::default();
        let mut app = app_with("cat\nx\nx\ncat\nx\ncat");
        app.folder.open = true;
        app.find.query = "cat".to_owned();
        app.editor.set_caret(&mut app.doc.buffer, 8, false); // 第 4 行
        app.refresh_doc_search(&ctx);
        wait_search(&mut app);
        app.refresh_doc_search(&ctx);
        app.anchor_results();
        assert_eq!(
            app.folder.scroll_to,
            Some((1, true)),
            "游標所在行之後的第一個命中，不是第一列"
        );
        app.folder.scroll_to = None;
        app.anchor_results();
        assert_eq!(app.folder.scroll_to, None, "每次搜尋只捲一次");
    }

    #[test]
    fn folder_results_open_the_first_hit_when_the_current_file_has_none() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "nothing").unwrap();
        std::fs::write(&b, "x\ncat").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        app.find.query = "cat".to_owned();
        app.folder.open = true;
        app.folder.folder = true;
        app.folder.dir = dir.path().display().to_string();
        app.handle(Action::RunFolderSearch, &ctx);
        wait_search(&mut app);
        app.anchor_results();
        assert_eq!(
            app.doc.path.as_deref(),
            Some(b.as_path()),
            "開啟第一筆命中的檔案"
        );
        assert_eq!(app.folder.selected, Some(0));
        assert_eq!(app.folder.scroll_to, Some((0, true)));
        // 目前的檔案有命中：不換檔，表格選取跟著編輯區
        app.folder.anchored = false;
        app.sync_table_selection();
        app.anchor_results();
        assert_eq!(app.doc.path.as_deref(), Some(b.as_path()));
    }

    /// 搜尋面板夠寬：命中項目排在輸入與選項的右邊，檔案清單接在輸入與選項下面；不夠寬就上下排。
    #[test]
    fn a_wide_find_panel_puts_the_hits_beside_the_inputs_and_the_files_below_them() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(dir.path().join(name), "cat\ncat\n").unwrap();
        }
        let mut app = App::new(None, Settings::default());
        app.open_path(&dir.path().join("a.txt"));
        app.find.query = "cat".to_owned();
        app.folder.open = true;
        app.folder.folder = true;
        app.folder.dir = dir.path().display().to_string();
        app.handle(Action::RunFolderSearch, &ctx);
        wait_search(&mut app);
        let mut layout = |app: &mut App, w: f32| {
            let mut input_rect = egui::Rect::NOTHING;
            for _ in 0..3 {
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 420.0)));
                let mut output = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let rect = ui.max_rect();
                        app.show_search_pane(ui, rect);
                    });
                });
                output.textures_delta.clear();
                input_rect = ctx
                    .memory(|m| m.area_rect(find_input_id()))
                    .unwrap_or_else(|| ctx.read_response(find_input_id()).map_or(egui::Rect::NOTHING, |r| r.rect));
            }
            (input_rect, app.folder.files_rect, app.folder.table_rect)
        };
        let (input, files, hits) = layout(&mut app, 1200.0);
        assert!(input.is_finite() && files.is_finite() && hits.is_finite(), "都要真的畫出來：{input:?} {files:?} {hits:?}");
        assert!(hits.left() > input.right(), "命中項目在輸入框右邊：輸入 {input:?} 命中 {hits:?}");
        assert!((hits.top() - input.top()).abs() < 8.0, "命中項目頂端對齊輸入列：輸入 {input:?} 命中 {hits:?}");
        assert!(files.top() > input.bottom(), "檔案清單在輸入框下面：輸入 {input:?} 檔案 {files:?}");
        assert!(files.right() <= hits.left(), "檔案清單在命中項目左邊：{files:?} {hits:?}");
        let (input, files, hits) = layout(&mut app, 700.0);
        assert!(input.is_finite() && hits.is_finite(), "{input:?} {hits:?}");
        assert!(hits.top() > input.bottom(), "窄時上下排：輸入 {input:?} 命中 {hits:?}");
        assert_eq!(files, egui::Rect::NOTHING, "上下排時沒有分開畫的檔案清單");
    }

    #[test]
    fn the_find_panel_docks_to_a_window_edge_and_leaves_the_rest_to_the_panes() {
        let ctx = egui::Context::default();
        let mut app = app_with("x");
        assert_eq!(app.dock.edge, search_dock::DockEdge::Right, "預設在右邊");
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        assert_eq!(
            app.split_search_dock(area),
            (None, area),
            "沒開的時候不佔空間"
        );
        app.handle(Action::Find { replace: false }, &ctx);
        let (geom, rest) = app.split_search_dock(area);
        let geom = geom.expect("開了就佔一邊");
        assert_eq!(geom.rect.height(), 600.0, "佔滿整個高度");
        assert!(rest.right() <= geom.rect.left(), "剩下的空間在它旁邊");
        assert_eq!(app.layout.root.leaves().len(), 1, "不在窗格版面裡");
        app.dock.edge = search_dock::DockEdge::Bottom;
        let (geom, rest) = app.split_search_dock(area);
        assert_eq!(geom.unwrap().rect.width(), 1000.0, "停在下方就佔滿整個寬度");
        assert!(rest.bottom() <= 600.0 - app.dock.height + 0.5);
        app.handle(Action::CloseFind, &ctx);
        assert_eq!(app.split_search_dock(area).0.map(|g| g.rect), None);
    }
    #[test]
    fn the_hit_highlight_goes_away_when_the_selection_moves_elsewhere() {
        let mut app = app_with("cat dog cat");
        app.find.query = "cat".to_owned();
        app.find_step(false);
        assert_eq!(app.find.current_chars, Some(0..3));
        app.editor.set_caret(&mut app.doc.buffer, 5, false);
        app.drop_stale_highlight();
        assert_eq!(app.find.current_chars, None);
    }

    #[test]
    fn the_table_selection_follows_the_editor_selection() {
        let ctx = egui::Context::default();
        let mut app = app_with("cat\ndog cat");
        app.folder.open = true;
        app.find.query = "cat".to_owned();
        app.refresh_doc_search(&ctx);
        wait_search(&mut app);
        app.find_step(false);
        app.sync_table_selection();
        assert_eq!(app.folder.selected, Some(0));
        app.find_step(false);
        app.sync_table_selection();
        assert_eq!(app.folder.selected, Some(1));
    }

    #[test]
    fn the_folder_defaults_to_the_active_tabs_folder_until_the_user_picks_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&file);
        app.handle(Action::SetFolderScope(true), &egui::Context::default());
        assert_eq!(std::path::PathBuf::from(&app.folder.dir), dir.path());
        app.folder.dir = "Z:\\elsewhere".into();
        app.folder.dir_custom = true;
        app.sync_search_dir();
        assert_eq!(
            app.folder.dir, "Z:\\elsewhere",
            "使用者自己指定的不會被蓋掉"
        );
    }

    #[test]
    fn replacing_in_a_folder_edits_open_tabs_in_place_and_other_files_on_disk() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open.txt");
        let closed = dir.path().join("closed.txt");
        std::fs::write(&open, "cat 1\ncat 2").unwrap();
        std::fs::write(&closed, "a cat\r\nb").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&open);
        app.new_document(); // 讓 open.txt 退到背景分頁
        app.find.query = "cat".to_owned();
        app.find.replacement = "dog".to_owned();
        app.folder.open = true;
        app.folder.folder = true;
        app.folder.dir = dir.path().display().to_string();
        app.handle(Action::RunFolderSearch, &ctx);
        wait_search(&mut app);
        assert_eq!(app.folder.hits.len(), 3);
        app.replace_in_folder();
        // 開著的檔案：改分頁內容、未存檔，磁碟上不動
        assert_eq!(std::fs::read_to_string(&open).unwrap(), "cat 1\ncat 2");
        assert_eq!(app.doc.path.as_deref(), Some(open.as_path()));
        assert_eq!(app.doc.text(), "dog 1\ndog 2");
        assert!(app.doc.dirty);
        // 沒開的檔案：直接改磁碟，換行保留
        assert_eq!(std::fs::read(&closed).unwrap(), b"a dog\r\nb");
        assert_eq!(app.folder.hits.len(), 0, "表格裡兩個檔案的列都已經更新");
    }

    #[test]
    fn replacing_one_hit_in_a_folder_opens_the_file_and_moves_on() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "cat\ncat").unwrap();
        let mut app = App::new(None, Settings::default());
        app.find.query = "cat".to_owned();
        app.find.replacement = "dog".to_owned();
        app.folder.open = true;
        app.folder.folder = true;
        app.folder.dir = dir.path().display().to_string();
        app.handle(Action::RunFolderSearch, &ctx);
        wait_search(&mut app);
        app.replace_one_action();
        assert_eq!(app.folder.status, t("請先在結果表格裡選取要取代的那一筆"));
        app.goto_hit(0);
        app.replace_one_action();
        assert_eq!(app.doc.text(), "dog\ncat");
        assert_eq!(app.folder.hits.len(), 1, "換掉的那一列拿掉了");
        assert_eq!(app.editor.sel.range(), 4..7, "接著選到下一筆");
        assert_eq!(
            std::fs::read_to_string(&a).unwrap(),
            "cat\ncat",
            "只改分頁，沒有動磁碟"
        );
    }

    #[test]
    fn replace_all_is_one_undo_step_and_marks_dirty() {
        let mut app = app_with("a a a");
        app.find.query = "a".to_owned();
        app.find.replacement = "bb".to_owned();
        app.replace_all();
        assert_eq!(app.doc.text(), "bb bb bb");
        assert!(app.doc.dirty);
        app.editor.undo(&mut app.doc.buffer);
        assert_eq!(app.doc.text(), "a a a");
    }

    #[test]
    fn macro_marks_dirty_and_undoes_in_one_step_but_failure_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let ok = dir.path().join("ok.js");
        std::fs::write(&ok, "editor.insert(0, 'X'); editor.insert(0, 'Y');").unwrap();
        let bad = dir.path().join("bad.js");
        std::fs::write(&bad, "editor.insert(0, 'Z'); throw new Error('boom');").unwrap();

        let mut app = app_with("abc");
        app.run_macro_file(bad);
        assert_eq!(app.doc.text(), "abc");
        assert!(!app.doc.dirty, "失敗並完整還原，不算修改");

        app.run_macro_file(ok);
        assert_eq!(app.doc.text(), "YXabc");
        assert!(app.doc.dirty);
        app.editor.undo(&mut app.doc.buffer);
        assert_eq!(app.doc.text(), "abc");
    }

    #[test]
    fn status_bar_shows_line_and_column_with_configurable_cjk_width() {
        let mut app = app_with("first\n中文ab");
        assert_eq!(app.caret_position_text(), "行 1，欄 1");
        // 第 2 行，游標在「文」之後
        app.editor.set_caret(&mut app.doc.buffer, 8, false);
        assert_eq!(app.caret_position_text(), "行 2，欄 3", "預設全形字算 1 欄");
        app.settings.wide_cols = 2;
        assert_eq!(app.caret_position_text(), "行 2，欄 5", "全形字算 2 欄");
        app.editor.set_caret(&mut app.doc.buffer, 5, false);
        assert_eq!(app.caret_position_text(), "行 1，欄 6", "行尾");
    }

    // ── 窗格（分割視窗） ─────────────────────────────────────

    use pane_ops::Target;
    use panes::Side;

    /// 開 a、b 兩個檔案（分頁依序是 a、b，作用中是 b）。
    fn app_with_two_files() -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [("a.txt", "aaa"), ("b.txt", "bbb"), ("c.txt", "ccc")] {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let mut app = App::new(None, Settings::default());
        app.open_path(&dir.path().join("a.txt"));
        app.open_path(&dir.path().join("b.txt"));
        (app, dir)
    }

    fn pane_names(app: &App) -> Vec<(panes::PaneId, Vec<String>)> {
        app.layout
            .root
            .leaves()
            .into_iter()
            .map(|id| {
                let n = if id == app.layout.focus {
                    app.tabs.len()
                } else {
                    app.layout.others[&id].len()
                };
                let names = (0..n)
                    .map(|i| {
                        if id == app.layout.focus {
                            app.tabs.label(&app.doc, i).0
                        } else {
                            app.layout.others[&id].label_stashed(i).0
                        }
                    })
                    .collect();
                (id, names)
            })
            .collect()
    }

    #[test]
    fn dragging_a_tab_to_a_side_splits_the_pane_and_moves_the_tab() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        // 把 a（不是作用中的）拖到左側：新窗格在左邊，裡面是 a，焦點跟過去
        app.move_tab(first, 0, Target::Split(first, Side::Left));
        let panes = pane_names(&app);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0].1, ["a.txt"], "左邊是新窗格");
        assert_eq!(panes[1], (first, vec!["b.txt".to_owned()]));
        assert_eq!(app.layout.focus, panes[0].0);
        assert_eq!(app.doc.text(), "aaa");
        assert_eq!(app.tabs.len(), 1);
        // 沒有焦點的窗格，內容也完整：b 還在
        assert_eq!(app.layout.others[&first].label_stashed(0).0, "b.txt");
    }

    #[test]
    fn splitting_to_the_right_or_bottom_puts_the_new_pane_after() {
        for (side, expect_new_last) in [(Side::Right, true), (Side::Bottom, true)] {
            let (mut app, _dir) = app_with_two_files();
            let first = app.layout.focus;
            app.move_tab(first, 1, Target::Split(first, side)); // 作用中的 b
            let panes = pane_names(&app);
            assert_eq!(panes.len(), 2, "{side:?}");
            assert_eq!(
                expect_new_last,
                panes[1].0 == app.layout.focus,
                "{side:?}：新窗格在後面"
            );
            assert_eq!(panes[1].1, ["b.txt"]);
            assert_eq!(panes[0].1, ["a.txt"]);
            assert_eq!(app.doc.text(), "bbb");
        }
    }

    #[test]
    fn a_lone_tab_cannot_be_split_off_its_own_pane_and_a_pane_is_not_a_drop_target_for_itself() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 0, Target::Into(first));
        assert_eq!(app.layout.pane_count(), 1);
        app.close_tab(0); // 只剩 b
        assert_eq!(app.tabs.len(), 1);
        app.move_tab(first, 0, Target::Split(first, Side::Left));
        assert_eq!(
            app.layout.pane_count(),
            1,
            "只剩一個分頁的窗格，切不出新窗格"
        );
        assert_eq!(app.doc.text(), "bbb");
    }

    #[test]
    fn moving_the_last_tab_out_of_a_pane_closes_that_pane() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 1, Target::Split(first, Side::Right)); // [a] | [b]
        let second = app.layout.focus;
        assert_ne!(first, second);
        // 把 b 拖回左邊那個窗格：右邊空了，窗格自動關掉
        app.move_tab(second, 0, Target::Into(first));
        assert_eq!(app.layout.pane_count(), 1);
        assert_eq!(app.layout.focus, first);
        assert_eq!(
            pane_names(&app),
            [(first, vec!["a.txt".to_owned(), "b.txt".to_owned()])]
        );
        assert_eq!(app.doc.text(), "bbb", "搬過去的分頁成為作用中分頁");
        assert!(app.layout.others.is_empty());
    }

    /// 在目前的分頁開頭加一個字，讓它變成有未儲存的修改。
    fn make_active_tab_dirty(app: &mut App) {
        app.doc.buffer.insert(0, "x");
        assert!(app.doc.sync());
        assert!(app.doc.dirty);
    }

    /// 回答「關閉窗格」的對話框：和真實流程一樣，先把這個對話框取走再處理答案。
    fn answer_close_pane(app: &mut App, answer: modal::Answer, ctx: &egui::Context) {
        assert!(app.modal.take().is_some(), "要有對話框");
        app.resolve_modal(Then::ClosePane, answer, None, ctx);
    }

    fn modal_buttons(app: &App) -> Vec<modal::Answer> {
        app.modal
            .as_ref()
            .expect("要有對話框")
            .spec
            .buttons
            .iter()
            .map(|(_, a)| *a)
            .collect()
    }

    #[test]
    fn closing_a_pane_closes_all_its_tabs_instead_of_moving_them() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 1, Target::Split(first, Side::Right)); // [a] | [b]
        let second = app.layout.focus;
        app.request_close_pane(second);
        assert!(app.modal.is_none(), "沒有未儲存的修改，不問直接關");
        assert_eq!(app.layout.pane_count(), 1);
        assert_eq!(
            pane_names(&app)[0].1,
            ["a.txt"],
            "b 跟著窗格關掉，沒有搬到相鄰的窗格"
        );
        assert_eq!(app.doc.text(), "aaa");
        // 只剩一個窗格時關不掉
        app.request_close_pane(first);
        assert_eq!(app.layout.pane_count(), 1);
        assert!(app.modal.is_none());
    }

    #[test]
    fn closing_a_pane_asks_about_unsaved_edits_and_cancel_keeps_the_pane() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 1, Target::Split(first, Side::Right)); // [a] | [b]
        let second = app.layout.focus;
        make_active_tab_dirty(&mut app); // b 有未儲存的修改
        let ctx = egui::Context::default();
        app.request_close_pane(second);
        assert_eq!(app.layout.pane_count(), 2, "問完才關");
        assert_eq!(
            modal_buttons(&app),
            [modal::Answer::Yes, modal::Answer::No, modal::Answer::Cancel],
            "只有一份沒存，沒有「全部不儲存」"
        );
        answer_close_pane(&mut app, modal::Answer::Cancel, &ctx);
        assert_eq!(app.layout.pane_count(), 2, "取消：窗格留著，修改還在");
        assert!(app.doc.dirty);
        assert!(app.closing_pane.is_none() && app.close_skipped.is_empty());
        // 不儲存：整個窗格關掉，修改丟掉
        app.request_close_pane(second);
        answer_close_pane(&mut app, modal::Answer::No, &ctx);
        assert_eq!(app.layout.pane_count(), 1);
        assert_eq!(pane_names(&app)[0].1, ["a.txt"]);
        assert!(app.all_dirty().is_empty());
        assert_eq!(
            std::fs::read_to_string(_dir.path().join("b.txt")).unwrap(),
            "bbb",
            "沒有存檔"
        );
    }

    /// 巨集面板的「執行」、狀態列的功能表與下拉清單、設定面板等浮在窗格上面的東西：
    /// 按下去時底下是別的窗格，焦點不能被切過去，不然動作會作用在錯的窗格。
    #[test]
    fn pressing_a_floating_panel_over_another_pane_does_not_move_the_focus() {
        let (mut app, dir) = app_with_two_files();
        app.open_path(&dir.path().join("c.txt"));
        let first = app.layout.focus;
        app.move_tab(first, 2, Target::Split(first, Side::Right));
        let second = app.layout.focus;
        app.focus_pane(first);
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 700.0),
        ));
        let frame = |app: &mut App, events: Vec<egui::Event>, floating: Option<egui::Pos2>| {
            let mut r = raw.clone();
            r.events = events;
            let mut output = ctx.run_ui(r, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.panes_ui(ui);
                });
                if let Some(at) = floating {
                    // 各種浮動層：Foreground（面板、下拉）、Middle（視窗）
                    for (i, order) in [egui::Order::Foreground, egui::Order::Middle]
                        .into_iter()
                        .enumerate()
                    {
                        egui::Area::new(egui::Id::unique(("floating_test", i)))
                            .order(order)
                            .fixed_pos(at + egui::vec2(i as f32 * 300.0, 0.0))
                            .show(ui.ctx(), |ui| {
                                egui::Frame::popup(ui.style()).show(ui, |ui| {
                                    ui.add_space(60.0);
                                    ui.label("執行            ");
                                });
                            });
                    }
                }
            });
            output.textures_delta.clear();
        };
        let press = |pos: egui::Pos2, pressed: bool| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], None);
        let second_rect = app
            .pane_rects
            .iter()
            .find(|(id, _)| *id == second)
            .map(|(_, r)| *r)
            .unwrap();
        let at = second_rect.center() - egui::vec2(100.0, 30.0);
        // 浮動層先出現幾個畫面（等 egui 登記好圖層），再按在它上面
        frame(&mut app, vec![], Some(at));
        frame(&mut app, vec![], Some(at));
        for dx in [20.0, 320.0] {
            let on_panel = at + egui::vec2(dx, 30.0);
            frame(&mut app, press(on_panel, true), Some(at));
            assert_eq!(
                app.layout.focus, first,
                "按在浮動層上（dx={dx}），不換窗格焦點"
            );
            frame(&mut app, press(on_panel, false), Some(at));
        }
        // 浮動層不在了：同一個位置照常換焦點
        frame(&mut app, vec![], None);
        frame(&mut app, press(second_rect.center(), true), None);
        assert_eq!(app.layout.focus, second);
    }

    /// 回報的問題（有遇到）：按「不儲存」之後對話框又出現、窗格關不掉，「全部不儲存」才關得掉。
    /// 原因：按對話框按鈕時，按下的位置底下是別的窗格，那個窗格搶走焦點，「不儲存」就記在錯的分頁上。
    #[test]
    fn pressing_a_dialog_button_over_another_pane_does_not_move_the_focus() {
        let (mut app, dir) = app_with_two_files();
        app.open_path(&dir.path().join("c.txt"));
        let first = app.layout.focus; // [a b c]
        app.move_tab(first, 2, Target::Split(first, Side::Right)); // [a b] | [c]
        let second = app.layout.focus;
        app.focus_pane(first);
        app.switch_tab(0);
        make_active_tab_dirty(&mut app);
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 700.0),
        ));
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let mut r = raw.clone();
            r.events = events;
            let mut output = ctx.run_ui(r, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.panes_ui(ui);
                });
            });
            output.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        let over_second = app
            .pane_rects
            .iter()
            .find(|(id, _)| *id == second)
            .map(|(_, r)| r.center())
            .unwrap();
        let press = |pos: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ]
        };
        // 對話框開著（正在問 first 窗格的 a.txt）：按在 second 窗格上，焦點不能跑掉
        app.request_close_pane(first);
        assert!(app.modal.is_some());
        frame(&mut app, press(over_second));
        assert_eq!(
            app.layout.focus, first,
            "對話框開著時，按在別的窗格上不換焦點"
        );
        // 對話框關掉之後，點窗格照常換焦點
        app.modal = None;
        app.cancel_close_pane();
        frame(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: over_second,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        frame(&mut app, press(over_second));
        assert_eq!(app.layout.focus, second);
    }

    /// 窗格裡有好幾份未儲存的文件，每一份都按「不儲存」，窗格要關掉、對話框要消失。
    #[test]
    fn answering_dont_save_to_every_unsaved_file_of_a_pane_closes_it() {
        let (mut app, dir) = app_with_two_files();
        app.open_path(&dir.path().join("c.txt"));
        let first = app.layout.focus; // [a b c]
        app.move_tab(first, 2, Target::Split(first, Side::Right)); // [a b] | [c]
        let second = app.layout.focus;
        // 焦點在別的窗格（右邊），從左邊窗格的按鈕關閉它；a、b 都有未儲存的修改
        app.focus_pane(first);
        for i in 0..2 {
            app.switch_tab(i);
            make_active_tab_dirty(&mut app);
        }
        app.focus_pane(second);
        let ctx = egui::Context::default();
        app.request_close_pane(first);
        for round in 0..2 {
            assert!(app.modal.is_some(), "第 {round} 份：要有對話框");
            assert_eq!(app.layout.pane_count(), 2, "還沒問完，窗格還在");
            answer_close_pane(&mut app, modal::Answer::No, &ctx);
        }
        assert!(app.modal.is_none(), "問完了，對話框要消失");
        assert_eq!(app.layout.pane_count(), 1, "窗格要關掉");
        assert_eq!(pane_names(&app)[0].1, ["c.txt"]);
        assert!(app.closing_pane.is_none() && app.close_skipped.is_empty());
    }

    #[test]
    fn closing_a_pane_with_several_unsaved_files_offers_discard_all() {
        let (mut app, dir) = app_with_two_files();
        app.open_path(&dir.path().join("c.txt"));
        let first = app.layout.focus; // [a b c]
        app.move_tab(first, 2, Target::Split(first, Side::Right)); // [a b] | [c]
        let second = app.layout.focus;
        app.focus_pane(first);
        for i in 0..2 {
            app.switch_tab(i);
            make_active_tab_dirty(&mut app);
        }
        let ctx = egui::Context::default();
        app.request_close_pane(first);
        assert_eq!(
            modal_buttons(&app),
            [
                modal::Answer::Yes,
                modal::Answer::No,
                modal::Answer::NoToAll,
                modal::Answer::Cancel
            ]
        );
        // 「全部不儲存」：一次關掉整個窗格
        answer_close_pane(&mut app, modal::Answer::NoToAll, &ctx);
        assert_eq!(app.layout.pane_count(), 1);
        assert_eq!(app.layout.focus, second);
        assert_eq!(pane_names(&app)[0].1, ["c.txt"]);
        assert!(app.modal.is_none() && app.all_dirty().is_empty());
        for name in ["a.txt", "b.txt"] {
            assert!(
                std::fs::read_to_string(dir.path().join(name))
                    .unwrap()
                    .find('x')
                    .is_none(),
                "{name} 沒有存檔"
            );
        }
    }

    /// 回報的問題：多份未儲存時按一次「不儲存」，那個分頁要當場關掉；之後按「取消」，
    /// 已經關掉的不會回來，剩下的分頁（連同窗格）留著。
    #[test]
    fn dont_save_closes_that_tab_right_away_and_cancel_keeps_only_the_rest() {
        let (mut app, dir) = app_with_two_files();
        app.open_path(&dir.path().join("c.txt"));
        let first = app.layout.focus; // [a b c]
        app.move_tab(first, 2, Target::Split(first, Side::Right)); // [a b] | [c]
        app.focus_pane(first);
        for i in 0..2 {
            app.switch_tab(i);
            make_active_tab_dirty(&mut app);
        }
        let ctx = egui::Context::default();
        app.request_close_pane(first);
        assert_eq!(app.doc.name(), "a.txt", "先問 a");
        answer_close_pane(&mut app, modal::Answer::No, &ctx);
        assert_eq!(
            pane_names(&app)
                .iter()
                .find(|(id, _)| *id == first)
                .unwrap()
                .1,
            ["b.txt"],
            "a 當場關掉了"
        );
        assert_eq!(
            modal_buttons(&app),
            [modal::Answer::Yes, modal::Answer::No, modal::Answer::Cancel],
            "只剩一份沒問，不再給「全部不儲存」"
        );
        answer_close_pane(&mut app, modal::Answer::Cancel, &ctx);
        assert_eq!(app.layout.pane_count(), 2, "取消：窗格還在");
        assert_eq!(
            pane_names(&app)
                .iter()
                .find(|(id, _)| *id == first)
                .unwrap()
                .1,
            ["b.txt"],
            "a 沒有回來，b 留著"
        );
        assert!(app.doc.dirty && app.modal.is_none() && app.closing_pane.is_none());
        assert!(
            std::fs::read_to_string(dir.path().join("a.txt"))
                .unwrap()
                .find('x')
                .is_none(),
            "a 沒有存檔"
        );
    }

    #[test]
    fn untitled_documents_get_numbers_that_are_reused_and_freed_when_saved() {
        let mut app = App::new(None, Settings::default());
        app.number_untitled_docs();
        assert_eq!(app.doc.name(), "未命名 1");
        app.new_document(); // 已經在空白的未命名分頁上，照樣新增
        assert_eq!(app.doc.name(), "未命名 2");
        assert_eq!(app.tabs.len(), 2);
        let first = app.layout.focus;
        app.move_tab(first, 1, Target::Split(first, Side::Right)); // [未命名 1] | [未命名 2]
        let names: Vec<_> = pane_names(&app).into_iter().flat_map(|(_, n)| n).collect();
        assert_eq!(names, ["未命名 1", "未命名 2"], "搬到別的窗格也不會重編");
        // 關掉 1，下一個新的拿到最小的空號
        app.focus_pane(first);
        app.close_tab(0);
        app.number_untitled_docs();
        app.new_document();
        let names: Vec<_> = pane_names(&app).into_iter().flat_map(|(_, n)| n).collect();
        assert!(
            names.contains(&"未命名 1".to_owned()) && names.contains(&"未命名 2".to_owned()),
            "{names:?}"
        );
        // 存成檔案之後不再用編號，號碼讓出來
        let dir = tempfile::tempdir().unwrap();
        app.doc.path = Some(dir.path().join("x.txt"));
        app.number_untitled_docs();
        assert_eq!(app.doc.name(), "x.txt");
        assert_eq!(app.doc.untitled_number, 0);
    }

    #[test]
    fn closing_the_last_tab_of_a_pane_closes_the_pane_instead_of_leaving_a_blank_document() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 1, Target::Split(first, Side::Right)); // [a] | [b]
        app.close_tab(0); // 關掉右邊窗格唯一的分頁 b
        assert_eq!(app.layout.pane_count(), 1);
        assert_eq!(app.layout.focus, first);
        assert_eq!(app.doc.text(), "aaa");
        assert_eq!(app.tabs.len(), 1, "沒有多出空白文件");
    }

    #[test]
    fn opening_a_file_that_is_open_in_another_pane_switches_to_that_pane() {
        let (mut app, dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 0, Target::Split(first, Side::Left)); // [a] | [b]，焦點在 a
        assert_eq!(app.doc.text(), "aaa");
        app.open_path(&dir.path().join("b.txt"));
        assert_eq!(app.layout.focus, first, "焦點跳到開著 b 的窗格");
        assert_eq!(app.doc.text(), "bbb");
        assert_eq!(app.layout.pane_count(), 2, "沒有多開分頁或窗格");
        assert_eq!(
            pane_names(&app).iter().map(|(_, n)| n.len()).sum::<usize>(),
            2
        );
        // 新開的檔案放進有焦點的窗格
        app.open_path(&dir.path().join("c.txt"));
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.doc.text(), "ccc");
    }

    #[test]
    fn closing_with_several_unsaved_documents_offers_discard_all() {
        let (mut app, _dir) = app_with_two_files();
        let ctx = egui::Context::default();
        let has_discard_all = |app: &App| {
            app.modal
                .as_ref()
                .expect("要先問")
                .spec
                .buttons
                .iter()
                .any(|(_, a)| *a == modal::Answer::NoToAll)
        };
        // 只有一份沒存：沒有「全部不儲存」
        app.doc.buffer.insert(0, "x");
        assert!(app.doc.sync());
        app.next_close_prompt(&ctx);
        assert!(!has_discard_all(&app), "只剩一份時不需要");
        app.modal = None;
        // 兩份都沒存：有；選了之後直接關，不再問第二份
        app.switch_tab(0);
        app.doc.buffer.insert(0, "y");
        assert!(app.doc.sync());
        assert_eq!(app.all_dirty().len(), 2);
        app.close_skipped.clear();
        app.next_close_prompt(&ctx);
        assert!(has_discard_all(&app));
        let Pending { then, .. } = app.modal.take().unwrap();
        app.resolve_modal(then, modal::Answer::NoToAll, None, &ctx);
        assert!(app.allow_close && app.modal.is_none(), "直接關閉");
        // 先選「不儲存」略過第一份之後，剩下最後一份：同樣沒有「全部不儲存」
        app.allow_close = false;
        app.close_skipped.clear();
        app.next_close_prompt(&ctx);
        let Pending { then, .. } = app.modal.take().unwrap();
        app.resolve_modal(then, modal::Answer::No, None, &ctx);
        assert!(!has_discard_all(&app), "最後一份");
    }

    #[test]
    fn dirty_tabs_and_the_session_cover_every_pane() {
        let (mut app, dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 0, Target::Split(first, Side::Left)); // [a] | [b]
        app.doc.buffer.insert(0, "x"); // a 變髒（有焦點的窗格）
        assert!(app.doc.sync());
        app.focus_pane(first);
        app.doc.buffer.insert(0, "y"); // b 也髒（原本沒有焦點，現在有）
        assert!(app.doc.sync());
        assert_eq!(app.all_dirty().len(), 2, "兩個窗格各一個未儲存的分頁");
        let session = app.session_all();
        assert_eq!(session.panes.len(), 2);
        let names: Vec<_> = session
            .panes
            .iter()
            .flat_map(|p| p.files.iter())
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.txt", "b.txt"], "依畫面由左到右");
        assert_eq!(session.focus, app.layout.focus, "記住有焦點的窗格");
        assert!(
            session
                .layout
                .as_deref()
                .is_some_and(|l| l.starts_with('H')),
            "{:?}",
            session.layout
        );
        let _ = dir;
    }

    #[test]
    fn focusing_another_pane_keeps_a_recording_in_progress() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 0, Target::Split(first, Side::Left));
        app.editor.recording = Some(Vec::new());
        app.focus_pane(first);
        assert_eq!(app.layout.focus, first);
        assert!(
            app.editor.recording.is_some(),
            "錄製跟著使用者走，不屬於某個窗格"
        );
        assert!(app.layout.others.values().all(|s| s.len() >= 1));
    }

    #[test]
    fn dropping_a_dragged_tab_is_cancelled_when_nothing_useful_is_under_the_pointer() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.begin_tab_drag(first, 0);
        assert_eq!(
            app.tab_drag.as_ref().map(|d| d.label.as_str()),
            Some("a.txt")
        );
        app.begin_tab_drag(first, 9);
        assert_eq!(
            app.tab_drag.as_ref().unwrap().index,
            0,
            "不存在的分頁不能拖"
        );
    }

    // ── 預覽窗格與版面還原 ───────────────────────────────────

    /// 資料夾裡有 a.md、b.md、c.txt；回傳沒有使用者外掛的 App。
    fn app_for_preview() -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("a.md", "# 甲標題\n\n內文"),
            ("b.md", "# 乙標題"),
            ("c.txt", "純文字"),
        ] {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let mut app = App::new(None, Settings::default());
        app.preview_plugins.clear(); // 不要受使用者自己的外掛影響
        (app, dir)
    }

    fn wait_for_preview(
        app: &mut App,
        id: panes::PaneId,
        done: impl Fn(&preview::Rendered) -> bool,
    ) -> preview::Rendered {
        let ctx = egui::Context::default();
        for _ in 0..250 {
            let _ = app.update_preview(id, &ctx);
            if let Some(r) = app.previews.get(&id).and_then(|p| p.rendered()) {
                if done(r) {
                    return r.clone();
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("預覽一直沒有出現");
    }

    /// 回報的問題（有遇到）：從搜尋結果跳到命中的地方時，預覽有時沒有跟著跳到對應的位置。
    /// 編輯區是平滑捲過去的（好幾個畫面），預覽要在編輯區停下來之後對齊它。
    #[test]
    fn jumping_to_a_search_hit_leaves_the_preview_at_the_same_place_as_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let mut text = String::new();
        for i in 0..80 {
            text.push_str(&format!(
                "## 第 {i} 節\n\n這是第 {i} 節的內文，寫得夠長才會折行，折行之後同一段在預覽裡也會佔好幾列。再多寫幾個字湊長度。\n\n- 項目甲\n- 項目乙\n\n"
            ));
        }
        let path = dir.path().join("long.md");
        std::fs::write(&path, &text).unwrap();
        let mut app = App::new(None, Settings::default());
        app.preview_plugins.clear();
        app.open_path(&path);
        app.toggle_preview();
        let pv = app.preview_id().unwrap();
        let ctx = egui::Context::default();
        let mut time = 0.0f64;
        let mut frame = |app: &mut App| {
            time += 0.016;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 500.0),
            ));
            raw.time = Some(time);
            raw.focused = true;
            let mut output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.panes_ui(ui);
                });
            });
            output.textures_delta.clear();
        };
        // 等預覽轉好、兩邊都畫過
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline
            && app
                .previews
                .get(&pv)
                .and_then(|p| p.synced_line(app.doc.buffer.line_count()))
                .is_none()
        {
            frame(&mut app);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for _ in 0..20 {
            frame(&mut app);
        }
        let total = app.doc.buffer.line_count();
        let gap = |app: &App| {
            let (_, preview_line) = app.previews.get(&pv).unwrap().synced_line(total).unwrap();
            (preview_line - app.editor.top_line).abs()
        };
        assert!(gap(&app) < 3.0, "一開始兩邊就對齊：差 {}", gap(&app));
        // 從搜尋結果跳到很後面的一筆（和 goto_hit 一樣的做法）
        for target_line in [400usize, 120, 520, 30] {
            let start = app.doc.buffer.line_start(target_line);
            app.select_chars(start..start + 2);
            app.find.current_chars = Some(start..start + 2);
            app.find.reveal = true;
            for _ in 0..120 {
                frame(&mut app);
            }
            assert!(
                gap(&app) < 3.0,
                "跳到第 {target_line} 行之後：編輯區最上面是第 {} 行，預覽對到第 {} 行",
                app.editor.top_line,
                app.previews.get(&pv).unwrap().synced_line(total).unwrap().1
            );
        }
    }

    /// 預覽裡的各種內容（段落、粗體與連結、行內程式碼、程式碼區塊、表格、清單）都要把命中算進「第幾筆」，
    /// 否則標的位置會和編輯區的目前這一筆差幾筆。
    #[test]
    fn every_kind_of_preview_text_counts_its_search_hits_in_source_order() {
        let docs = [
            ("一般段落 needle 與 **needle** 與 `needle`，[needle](https://example.com/x) 結尾 needle", 5),
            ("```rust\nlet needle = 1;\nlet needle = 2;\n```", 2),
            ("```\nneedle\n```", 1),
            ("| needle | b |\n|---|---|\n| needle | `needle` |\n| c | [needle](x.md) |", 4),
            ("- needle\n- **needle** 二\n  - 巢狀 needle", 3),
            ("> 引用 needle\n>\n> 第二段 needle", 2),
            ("## 標題 needle", 1),
        ];
        for (n, (text, expected)) in docs.into_iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(format!("doc{n}.md"));
            // 前面先放一個不相關的區塊，確認「第幾個區塊」也對得上；最後一個區塊才是要檢查的
            std::fs::write(&path, format!("前言沒有搜尋字\n\n{text}\n")).unwrap();
            let mut app = App::new(None, Settings::default());
            app.preview_plugins.clear();
            app.open_path(&path);
            app.toggle_preview();
            app.folder.open = true;
            app.find.query = "needle".into();
            let source = app.doc.buffer.text();
            let last = source.rfind("needle").unwrap();
            let start = source[..last].chars().count();
            app.find.current_chars = Some(start..start + 6);
            let ctx = egui::Context::default();
            let mut time = 0.0f64;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut seen = None;
            while std::time::Instant::now() < deadline {
                time += 0.016;
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 600.0),
                ));
                raw.time = Some(time);
                raw.focused = true;
                let mut output = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        app.panes_ui(ui);
                    });
                });
                output.textures_delta.clear();
                seen = crate::preview_ui::hits_seen(&ctx);
                if seen.is_some_and(|s| s > 0) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert_eq!(seen, Some(expected), "第 {n} 份：{text:?}");
        }
    }

    /// 同上，用真實的長文件、窄窗格（折行很多），像使用者一樣一筆接一筆點搜尋結果。
    #[test]
    fn clicking_through_search_hits_in_a_real_document_keeps_the_preview_aligned() {
        // 畫面更新的間隔：快（60 fps）、慢（debug 版）、很慢
        for dt in [0.016f64, 0.08, 0.25] {
            clicking_through_search_hits(dt);
        }
    }

    fn clicking_through_search_hits(dt: f64) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/cli-ipc.en.md");
        let mut app = App::new(None, Settings::default());
        app.preview_plugins.clear();
        app.open_path(&path);
        app.toggle_preview();
        let pv = app.preview_id().unwrap();
        let ctx = egui::Context::default();
        let mut time = 0.0f64;
        let mut frame = |app: &mut App| {
            // 畫面更新得慢（debug 版、機器忙）：平滑捲動只佔幾個畫面
            time += dt;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720.0, 1000.0),
            ));
            raw.time = Some(time);
            raw.focused = true;
            let mut output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.panes_ui(ui);
                });
            });
            output.textures_delta.clear();
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline
            && app
                .previews
                .get(&pv)
                .and_then(|p| p.synced_line(app.doc.buffer.line_count()))
                .is_none()
        {
            frame(&mut app);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for _ in 0..15 {
            frame(&mut app);
        }
        let total = app.doc.buffer.line_count();
        let report = |app: &App| {
            let (_, pl) = app.previews.get(&pv).unwrap().synced_line(total).unwrap();
            (app.editor.top_line, pl)
        };
        let mut worst = 0.0f32;
        let mut compared = 0;
        let mut log = String::new();
        // 搜尋 repdf 的命中行（1 起算），含往回跳到前面的、和最後幾筆（兩邊都在最底）
        for (n, hit_line) in [249usize, 257, 253, 249, 251, 270].into_iter().enumerate() {
            let line = hit_line - 1;
            let start = app.doc.buffer.line_start(line);
            app.select_chars(start..start + 5);
            app.find.current_chars = Some(start..start + 5);
            app.find.reveal = true;
            // 點下去之後只過幾個畫面、不等它靜止，就取一次；再等它靜止，再取一次
            for _ in 0..4 {
                frame(&mut app);
            }
            let early = report(&app);
            for _ in 0..40 {
                frame(&mut app);
            }
            let (e, p) = report(&app);
            // 兩邊都捲到最底時，預覽最上面對到的行本來就不會等於編輯區最上面的行（各自把最後一屏塞滿），不比
            let at_bottom = app.editor.at_bottom;
            if !at_bottom {
                worst = worst.max((e - p).abs());
                compared += 1;
            }
            log.push_str(&format!(
                "#{n} 第{hit_line}行{}：剛跳過去 編輯區{:.1}/預覽{:.1}，靜止後 編輯區{e:.1}/預覽{p:.1}\n",
                if at_bottom { "（最底）" } else { "" },
                early.0,
                early.1
            ));
        }
        assert!(compared >= 4, "要有幾筆不在最底的才有意義：\n{log}");
        assert!(
            worst < 3.0,
            "畫面間隔 {dt} 秒：預覽和編輯區對不起來（最大差 {worst:.1} 行）：\n{log}"
        );
    }

    #[test]
    fn the_preview_button_opens_one_pane_on_the_right_keeps_the_focus_and_toggles_off() {
        let (mut app, dir) = app_for_preview();
        app.open_path(&dir.path().join("a.md"));
        let editor_pane = app.layout.focus;
        app.toggle_preview();
        assert_eq!((app.layout.pane_count(), app.tab_pane_count()), (2, 1));
        let pv = app.preview_id().unwrap();
        assert!(app.is_preview(pv));
        assert_eq!(
            app.layout.root.leaves(),
            vec![editor_pane, pv],
            "預覽在右邊"
        );
        assert_eq!(app.layout.focus, editor_pane, "焦點留在編輯的窗格");
        // 再按一次關掉（整個程式只有一個預覽窗格，不會越開越多）
        app.toggle_preview();
        assert_eq!(app.layout.pane_count(), 1);
        assert!(app.previews.is_empty() && app.preview_id().is_none());
        // 目前的文件沒有預覽（.txt、沒存過檔）也照開：預覽窗格會說明，切到有預覽的文件就顯示
        app.open_path(&dir.path().join("c.txt"));
        app.toggle_preview();
        assert_eq!(app.layout.pane_count(), 2);
        let pv = app.preview_id().unwrap();
        assert_eq!(
            app.update_preview(pv, &egui::Context::default()),
            preview_pane::Status::NoRenderer
        );
        app.toggle_preview();
        app.new_document();
        app.toggle_preview();
        assert_eq!(app.layout.pane_count(), 2);
    }
    #[test]
    fn an_unsaved_document_is_previewed_as_the_chosen_file_type() {
        let (mut app, _dir) = app_for_preview();
        app.new_document();
        app.doc.buffer.insert(0, "# 標題");
        app.doc.sync();
        app.toggle_preview();
        let pv = app.preview_id().unwrap();
        let ctx = egui::Context::default();
        assert_eq!(app.update_preview(pv, &ctx), preview_pane::Status::NoRenderer);
        // 選了 Markdown：馬上有預覽，繼續打字也跟著更新
        app.doc.lang = syntax::LangChoice::Named("Markdown");
        let headings = |r: &preview::Rendered| match r {
            preview::Rendered::Markdown(b, _) => {
                b.iter().filter(|b| matches!(b, preview::Block::Heading(..))).count()
            }
            _ => 0,
        };
        wait_for_preview(&mut app, pv, |r| headings(r) == 1);
        let at = app.doc.buffer.len_chars();
        app.doc.buffer.insert(at, "\n\n## 小標題");
        app.doc.sync();
        wait_for_preview(&mut app, pv, |r| headings(r) == 2);
        // 改選別的類型：同樣的內容換成那個類型的預覽
        app.doc.lang = syntax::LangChoice::Named("JSON");
        wait_for_preview(&mut app, pv, |r| matches!(r, preview::Rendered::Error(_)));
        app.doc.lang = syntax::LangChoice::Plain;
        assert_eq!(app.update_preview(pv, &ctx), preview_pane::Status::NoRenderer);
    }
    #[test]
    fn a_preview_pane_renders_in_the_background_follows_edits_and_the_active_tab() {
        let (mut app, dir) = app_for_preview();
        app.open_path(&dir.path().join("a.md"));
        app.toggle_preview();
        let pv = app.preview_id().unwrap();
        let r = wait_for_preview(&mut app, pv, |_| true);
        assert!(
            matches!(&r, preview::Rendered::Markdown(b, _) if matches!(&b[0], preview::Block::Heading(1, _))),
            "{r:?}"
        );
        // 改了文字：停一下之後預覽跟著更新
        let at = app.doc.buffer.len_chars();
        app.doc.buffer.insert(at, "\n\n## 新增的小標題");
        app.doc.sync();
        let r = wait_for_preview(
            &mut app,
            pv,
            |r| matches!(r, preview::Rendered::Markdown(b, _) if b.iter().any(|x| matches!(x, preview::Block::Heading(2, _)))),
        );
        assert!(matches!(r, preview::Rendered::Markdown(..)));
        // 換到沒有預覽的分頁：預覽窗格說沒有預覽；換回來又有
        let ctx = egui::Context::default();
        app.open_path(&dir.path().join("c.txt"));
        assert_eq!(
            app.update_preview(pv, &ctx),
            preview_pane::Status::NoRenderer
        );
        app.open_path(&dir.path().join("a.md"));
        assert!(matches!(
            app.update_preview(pv, &ctx),
            preview_pane::Status::Ready(_) | preview_pane::Status::Working
        ));
    }

    /// 檔案被別的程式改了（例如終端機裡的 Claude Code）：編輯器自動重新載入，預覽也要跟著更新。
    /// 重新載入會換掉整個緩衝區，修訂編號從頭算；沒改過的文件修訂編號本來就是 0，預覽不能只看它。
    #[test]
    fn the_preview_follows_a_file_changed_by_another_program() {
        let (mut app, dir) = app_for_preview();
        let a = dir.path().join("a.md");
        app.open_path(&a);
        app.toggle_preview();
        let pv = app.preview_id().unwrap();
        let heading = |r: &preview::Rendered| match r {
            preview::Rendered::Markdown(bl, ..) => match bl.first() {
                Some(preview::Block::Heading(1, s)) => s[0].text.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        wait_for_preview(&mut app, pv, |r| heading(r) == "甲標題");
        assert_eq!(app.doc.buffer.revision(), 0, "沒改過的文件，修訂編號是 0");
        std::fs::write(&a, "# 外部改的標題\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&a)
            .unwrap()
            .set_modified(later)
            .unwrap();
        app.check_external_changes();
        assert_eq!(app.doc.text(), "# 外部改的標題\n", "編輯器自動重新載入");
        let r = wait_for_preview(&mut app, pv, |r| heading(r) == "外部改的標題");
        assert_eq!(heading(&r), "外部改的標題");
    }

    #[test]
    fn dropping_a_tab_on_the_preview_pane_edge_splits_the_preview_pane_but_not_into_it() {
        let (mut app, dir) = app_for_preview();
        app.open_path(&dir.path().join("a.md"));
        app.open_path(&dir.path().join("c.txt"));
        let a = app.layout.focus;
        app.switch_tab(0);
        app.toggle_preview(); // [A][預覽]
        let pv = app.preview_id().unwrap();
        // 放進預覽窗格：不行
        app.move_tab(a, 1, Target::Into(pv));
        assert_eq!(
            (app.layout.pane_count(), app.tabs.len()),
            (2, 2),
            "預覽窗格不收分頁"
        );
        // 放到預覽窗格的下側：把預覽窗格切開，分頁變成預覽下面的新窗格
        app.move_tab(a, 1, Target::Split(pv, Side::Bottom));
        let b = app.layout.focus;
        assert_ne!(b, a);
        assert_eq!(app.layout.root.leaves(), vec![a, pv, b], "[A | (預覽 / B)]");
        assert_eq!(app.tab_pane_count(), 2);
        assert_eq!(app.doc.name(), "c.txt");
        // 預覽沒有因為任何窗格被關掉而消失：關掉 A（連同它的分頁），預覽還在，只剩 B 的分頁
        app.close_pane(a);
        assert_eq!(app.tab_pane_count(), 1);
        assert!(
            app.preview_id().is_some(),
            "預覽窗格是獨立的，不跟著某個窗格"
        );
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.layout.pane_count(), 2);
    }

    #[test]
    fn a_preview_pane_can_be_dragged_anywhere_and_always_shows_the_focused_document() {
        let (mut app, dir) = app_for_preview();
        app.open_path(&dir.path().join("a.md"));
        app.open_path(&dir.path().join("b.md"));
        let a = app.layout.focus;
        app.toggle_preview(); // [A][預覽]
        let pv = app.preview_id().unwrap();
        // b.md 拖到下面變成第二個一般窗格：[[A / B] | 預覽]
        app.move_tab(a, 1, Target::Split(a, Side::Bottom));
        let b = app.layout.focus;
        assert_eq!(app.layout.root.leaves(), vec![a, b, pv]);
        let ctx = egui::Context::default();
        let heading = |r: &preview::Rendered| match r {
            preview::Rendered::Markdown(bl, _) => match bl.first() {
                Some(preview::Block::Heading(1, s)) => s[0].text.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        // 焦點在 B（b.md）：預覽就是 b.md
        let r = wait_for_preview(&mut app, pv, |r| heading(r) == "乙標題");
        assert_eq!(heading(&r), "乙標題");
        // 焦點換到 A：預覽跟著換成 a.md
        app.focus_pane(a);
        let _ = app.update_preview(pv, &ctx);
        assert_eq!(app.previews[&pv].source, a);
        let r = wait_for_preview(&mut app, pv, |r| heading(r) == "甲標題");
        assert_eq!(heading(&r), "甲標題");
        // 拖預覽的標題：開始拖曳，放到 B 的左側
        app.begin_preview_drag(pv);
        assert!(
            app.tab_drag
                .as_ref()
                .is_some_and(|d| d.preview && d.pane == pv)
        );
        app.move_preview(pv, b, Side::Left);
        assert_eq!(app.layout.root.leaves(), vec![a, pv, b], "預覽在 B 的左邊");
        assert_eq!(app.layout.focus, a, "焦點不變");
        // 再放到 A 的下側
        app.move_preview(pv, a, Side::Bottom);
        assert_eq!(app.layout.pane_count(), 3);
        // 不合法的放法什麼都不做：放到自己、來源不是預覽、放到不存在的窗格
        let before = app.layout.root.leaves();
        app.move_preview(pv, pv, Side::Right);
        app.move_preview(a, b, Side::Right);
        app.move_preview(pv, 999, Side::Right);
        assert_eq!(app.layout.root.leaves(), before);
        assert!(app.is_preview(pv), "放不下也不會讓預覽消失");
        // 版面存起來再還原：預覽還在同一個位置，而且只有一個
        let session = session::Session::parse(&app.session_all().to_text());
        let mut fresh = App::new(None, Settings::default());
        fresh.preview_plugins.clear();
        fresh.restore_from(&session);
        assert_eq!((fresh.layout.pane_count(), fresh.previews.len()), (3, 1));
        assert_eq!(
            fresh.layout.root.to_spec(&|id| fresh.is_preview(id)),
            session.layout.clone().unwrap()
        );
    }
    #[test]
    fn closing_the_last_tab_next_to_a_preview_leaves_a_blank_document_and_keeps_the_preview_pane() {
        let (mut app, dir) = app_for_preview();
        app.open_path(&dir.path().join("a.md"));
        app.toggle_preview();
        app.close_tab(0);
        assert_eq!(app.tab_pane_count(), 1);
        assert_eq!(app.layout.pane_count(), 2, "預覽窗格還在（顯示沒有預覽）");
        assert!(app.doc.path.is_none());
        let pv = app.preview_id().unwrap();
        assert_eq!(
            app.update_preview(pv, &egui::Context::default()),
            preview_pane::Status::NoRenderer
        );
    }

    /// 三個檔案、兩個窗格、一個預覽窗格：[a.md, c.txt] | [b.md][預覽]，焦點在 b.md 的窗格。
    fn app_with_three_panes(dir: &std::path::Path) -> App {
        let mut app = App::new(None, Settings::default());
        app.preview_plugins.clear();
        for name in ["a.md", "b.md", "c.txt"] {
            app.open_path(&dir.join(name));
        }
        let first = app.layout.focus;
        app.move_tab(first, 1, Target::Split(first, Side::Right));
        app.toggle_preview();
        app
    }

    #[test]
    fn the_pane_layout_comes_back_after_a_restart_with_tabs_carets_focus_and_previews() {
        let (_app, dir) = app_for_preview();
        let mut app = app_with_three_panes(dir.path());
        app.editor.set_caret(&mut app.doc.buffer, 3, false);
        let before = app.session_all();
        assert_eq!(before.panes.len(), 2);
        assert_eq!(before.previews.len(), 1);
        // 存成文字再讀回來（就是關閉再重開）
        let session = session::Session::parse(&before.to_text());
        assert_eq!(session, before);

        let mut fresh = App::new(None, Settings::default());
        fresh.preview_plugins.clear();
        fresh.restore_from(&session);
        assert_eq!((fresh.layout.pane_count(), fresh.tab_pane_count()), (3, 2));
        assert_eq!(fresh.previews.len(), 1);
        assert_eq!(fresh.layout.focus, app.layout.focus, "焦點窗格");
        assert_eq!(fresh.doc.name(), "b.md");
        assert_eq!(fresh.editor.sel.head, 3, "游標位置");
        let names = |a: &App| {
            a.layout
                .root
                .leaves()
                .into_iter()
                .filter(|id| !a.is_preview(*id))
                .map(|id| {
                    let n = if id == a.layout.focus {
                        a.tabs.len()
                    } else {
                        a.layout.others[&id].len()
                    };
                    (0..n)
                        .map(|i| {
                            if id == a.layout.focus {
                                a.tabs.label(&a.doc, i).0
                            } else {
                                a.layout.others[&id].label_stashed(i).0
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&fresh), names(&app));
        assert_eq!(names(&fresh), vec![vec!["a.md", "c.txt"], vec!["b.md"]]);
        let pv = *fresh.previews.keys().next().unwrap();
        assert_eq!(
            fresh.previews[&pv].source, fresh.layout.focus,
            "預覽跟著有焦點的窗格（b.md）"
        );
        // 版面也一樣（比例、分割方向）
        assert_eq!(fresh.session_all().layout, before.layout);
        // 還原之後還能正常新增窗格（編號不會撞到舊的）
        let before_ids = fresh.layout.root.leaves();
        fresh.move_tab(
            fresh.layout.focus,
            0,
            Target::Split(fresh.layout.focus, Side::Bottom),
        ); // b.md 只有一個分頁：不動
        assert_eq!(fresh.layout.root.leaves(), before_ids);
    }

    #[test]
    fn restoring_skips_missing_files_and_drops_panes_that_end_up_empty_but_keeps_the_preview() {
        let (_app, dir) = app_for_preview();
        let app = app_with_three_panes(dir.path());
        let session = session::Session::parse(&app.session_all().to_text());
        // b.md 不見了：它的窗格拿掉，剩下 [a.md, c.txt]；預覽窗格是獨立的，還在
        std::fs::remove_file(dir.path().join("b.md")).unwrap();
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&session);
        assert_eq!((fresh.tab_pane_count(), fresh.layout.pane_count()), (1, 2));
        assert_eq!(fresh.previews.len(), 1);
        assert_eq!(fresh.tabs.len(), 2);
        assert_ne!(
            fresh.layout.focus, session.focus,
            "原本有焦點的窗格沒了，焦點移到還在的窗格"
        );
        // c.txt 也不見了：只剩 a.md
        std::fs::remove_file(dir.path().join("c.txt")).unwrap();
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&session);
        assert_eq!((fresh.tabs.len(), fresh.doc.name().as_str()), (1, "a.md"));
        // 全部不見了：什麼都不開，也不會當掉
        std::fs::remove_file(dir.path().join("a.md")).unwrap();
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&session);
        assert_eq!((fresh.layout.pane_count(), fresh.tabs.len()), (1, 1));
        assert!(fresh.doc.path.is_none());
    }

    #[test]
    fn an_old_flat_session_still_restores_into_one_pane_and_a_broken_layout_falls_back_to_it() {
        let (_app, dir) = app_for_preview();
        let a = dir.path().join("a.md");
        let b = dir.path().join("b.md");
        let old = session::Session::parse(&format!(
            "active = 1\nfile = {}\t0\nfile = {}\t2\n",
            a.display(),
            b.display()
        ));
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&old);
        assert_eq!((fresh.layout.pane_count(), fresh.tabs.len()), (1, 2));
        assert_eq!(fresh.doc.name(), "b.md", "作用中的分頁");
        assert_eq!(fresh.editor.sel.head, 2);
        // 版面文字壞掉：退回單一窗格，檔案還是開起來
        let mut broken = session::Session::parse(&format!(
            "layout = H0.5[P0\nfocus = 0\npane = 0\nactive = 0\nfile = {}\t0\n",
            a.display()
        ));
        broken.focus = 0;
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&broken);
        assert_eq!(
            (fresh.layout.pane_count(), fresh.doc.name().as_str()),
            (1, "a.md")
        );
    }

    #[test]
    fn terminal_settings_change_through_actions_are_clamped_and_leave_the_other_font_sizes_alone() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        let (editor_size, preview_size) = (app.settings.font_size, app.settings.preview_font_size);
        app.handle(Action::SetTerminalFontSize(20.0), &ctx);
        assert_eq!(app.settings.terminal_font_size, 20.0);
        app.handle(Action::SetTerminalFontSize(9999.0), &ctx);
        assert_eq!(app.settings.terminal_font_size, settings::MAX_FONT_SIZE);
        app.handle(Action::SetTerminalFontSize(f32::NAN), &ctx);
        assert_eq!(app.settings.terminal_font_size, DEFAULT_TERMINAL_FONT_SIZE);
        assert_eq!(
            (app.settings.font_size, app.settings.preview_font_size),
            (editor_size, preview_size),
            "各自獨立"
        );
        app.handle(Action::SetTerminalMinContrast(4.5), &ctx);
        assert_eq!(app.settings.terminal_min_contrast, 4.5);
        app.handle(Action::SetTerminalMinContrast(0.0), &ctx);
        assert_eq!(
            app.settings.terminal_min_contrast, MIN_TERMINAL_CONTRAST,
            "拉回範圍內，最小是不調整"
        );
        app.handle(Action::SetTerminalMinContrast(f32::INFINITY), &ctx);
        assert_eq!(
            app.settings.terminal_min_contrast,
            DEFAULT_TERMINAL_MIN_CONTRAST
        );
        // shell：邊打字邊存，所以前後的空白保留（下一個詞的開頭）；換行會被換成空白
        app.handle(Action::SetTerminalShell("pwsh ".into()), &ctx);
        assert_eq!(app.settings.terminal_shell, "pwsh ");
        app.handle(Action::SetTerminalShell("a\nb".into()), &ctx);
        assert_eq!(app.settings.terminal_shell, "a b");
    }

    #[test]
    fn running_a_file_opens_one_terminal_and_reuses_it_for_the_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let py = dir.path().join("a.py");
        std::fs::write(&py, "print(1)\n").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&py);
        assert!(app.run_rule().is_some(), "存成檔案的 .py 可以執行");
        app.run_in_terminal("/venv/bin/python", &[], &py, "--port 8080");
        assert_eq!(app.terminal_tabs().len(), 1, "第一次：開一個終端機");
        let first = app
            .doc
            .terminal
            .as_ref()
            .expect("終端機成為作用中的分頁")
            .pending_text();
        assert!(
            first.contains("/venv/bin/python")
                && first.contains("a.py")
                && first.ends_with("--port 8080\r"),
            "{first:?}"
        );
        assert!(!first.contains('\u{3}'), "新開的終端機不用先中斷");
        // 回到檔案再執行一次：還是同一個終端機（不會多開），先中斷上一次再切到檔案的資料夾
        app.open_path(&py);
        assert!(app.doc.terminal.is_none(), "回到檔案的分頁");
        app.run_in_terminal("/venv/bin/python", &[], &py, "");
        assert_eq!(app.terminal_tabs().len(), 1, "不會多開");
        let second = app.doc.terminal.as_ref().unwrap().pending_text();
        assert!(
            second.starts_with(&first) && second[first.len()..].starts_with('\u{3}'),
            "{second:?}"
        );
    }
    #[test]
    fn run_arguments_are_set_and_cleared_per_file_through_actions() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.handle(
            Action::SetRunArgs("/a/x.py".to_owned(), "--debug".to_owned()),
            &ctx,
        );
        assert_eq!(
            app.settings.run_args.get("/a/x.py").map(String::as_str),
            Some("--debug")
        );
        app.handle(
            Action::SetRunArgs("/a/x.py".to_owned(), "   ".to_owned()),
            &ctx,
        );
        assert!(app.settings.run_args.is_empty(), "空白就是沒有參數");
    }

    #[test]
    fn choosing_a_project_command_is_remembered_and_choosing_an_interpreter_clears_it() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        let key = project_cmd::command_choice_key("Python", "/proj");
        app.handle(
            Action::SetProjectCommand(key.clone(), Some("uv:file".to_owned())),
            &ctx,
        );
        assert_eq!(
            app.settings.runtime_choices.get(&key).map(String::as_str),
            Some("uv:file")
        );
        assert!(app.settings_dirty_since.is_some(), "要寫進設定");
        // 手動選了直譯器：不再用手動選的專案命令；別的專案的選擇不受影響
        app.handle(
            Action::SetProjectCommand(
                project_cmd::command_choice_key("Python", "/other"),
                Some("uv:file".to_owned()),
            ),
            &ctx,
        );
        app.handle(
            Action::SetRuntime("/proj".to_owned(), Some("/usr/bin/python3".to_owned())),
            &ctx,
        );
        assert!(!app.settings.runtime_choices.contains_key(&key));
        assert_eq!(
            app.settings
                .runtime_choices
                .get("/proj")
                .map(String::as_str),
            Some("/usr/bin/python3")
        );
        assert!(
            app.settings
                .runtime_choices
                .contains_key(&project_cmd::command_choice_key("Python", "/other"))
        );
        // 回到自動：直譯器與專案命令的手動選擇都清掉
        app.handle(
            Action::SetProjectCommand(key.clone(), Some("uv:file".to_owned())),
            &ctx,
        );
        app.handle(Action::SetRuntime("/proj".to_owned(), None), &ctx);
        assert!(
            !app.settings.runtime_choices.contains_key(&key)
                && !app.settings.runtime_choices.contains_key("/proj")
        );
        app.handle(
            Action::SetProjectCommand(project_cmd::command_choice_key("Python", "/other"), None),
            &ctx,
        );
        assert!(app.settings.runtime_choices.is_empty());
    }

    #[test]
    fn a_rust_file_outside_any_cargo_project_cannot_be_run() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap(); // 搜尋到這裡就停，不會用到外面的 Cargo.toml
        let rs = dir.path().join("a.rs");
        std::fs::write(&rs, "fn main() {}\n").unwrap();
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.open_path(&rs);
        assert_eq!(app.run_lang(), Some("Rust"));
        // 背景搜尋完以後：沒有專案設定，就沒有命令也沒有說明
        let start = std::time::Instant::now();
        let found = loop {
            if let Some(found) = app.project_commands(&ctx) {
                break found;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(20),
                "背景搜尋太久"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(found.is_empty());
        assert!(!app.can_run(&ctx));
    }

    #[test]
    fn running_needs_a_saved_file_with_a_language_that_has_a_runtime_rule() {
        let dir = tempfile::tempdir().unwrap();
        let rs = dir.path().join("a.rs");
        std::fs::write(&rs, "fn main() {}\n").unwrap();
        let mut app = App::new(None, Settings::default());
        assert!(app.run_rule().is_none(), "沒有存檔");
        app.open_path(&rs);
        assert!(app.run_rule().is_none(), "Rust 還沒有執行規則");
    }

    #[test]
    fn shell_scripts_are_runnable_by_shebang_or_extension_but_unclear_ones_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let p = dir.path().join(name);
            std::fs::write(&p, text).unwrap();
            p
        };
        let label = |app: &App| app.run_rule().map(|r| r.label);
        let mut app = App::new(None, Settings::default());
        app.open_path(&write("run.sh", "echo hi\n"));
        assert_eq!(label(&app), Some("bash"), "副檔名 .sh");
        app.open_path(&write("go.ps1", "Write-Host hi\n"));
        assert_eq!(label(&app), Some("PowerShell"));
        app.open_path(&write("build.bat", "@echo off\n"));
        assert_eq!(label(&app), Some("cmd"));
        app.open_path(&write("deploy", "#!/usr/bin/env zsh\necho hi\n"));
        assert_eq!(label(&app), Some("zsh"), "沒有副檔名，靠 shebang");
        app.open_path(&write("tool", "#!/usr/bin/env python3\nprint(1)\n"));
        assert_eq!(label(&app), Some("Python"), "沒有副檔名的 Python 腳本也行");
        app.open_path(&write("notes", "echo hi\n"));
        assert_eq!(
            label(&app),
            None,
            "沒有副檔名、也沒有 shebang：不是可以執行的腳本"
        );
        app.open_path(&write("a.txt", "just notes\n"));
        assert_eq!(label(&app), None, "不是 shell 的副檔名、也沒有 shebang");
        app.open_path(&write("b.txt", "#!/bin/bash\necho hi\n"));
        assert_eq!(
            label(&app),
            Some("bash"),
            "有明確的 shebang 就算，不管副檔名"
        );
        // 手動指定純文字：不猜
        app.open_path(&write("plain", "#!/bin/bash\n"));
        assert_eq!(label(&app), Some("bash"));
        app.doc.lang = syntax::LangChoice::Plain;
        assert_eq!(label(&app), None);
    }

    thread_local! {
        static ASSOC_CALLS: std::cell::RefCell<Vec<(Vec<String>, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn record_assoc(
        groups: &std::collections::BTreeSet<String>,
        on: bool,
    ) -> Result<file_assoc::Outcome, String> {
        ASSOC_CALLS.with(|c| c.borrow_mut().push((groups.iter().cloned().collect(), on)));
        Ok(file_assoc::Outcome::default())
    }

    thread_local! {
        static PAGE_OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn count_page_open() {
        PAGE_OPENS.with(|c| c.set(c.get() + 1));
    }

    fn blocked_assoc(
        _: &std::collections::BTreeSet<String>,
        _: bool,
    ) -> Result<file_assoc::Outcome, String> {
        Ok(file_assoc::Outcome {
            blocked: vec![".py".to_owned(), ".json".to_owned()],
        })
    }

    fn failing_assoc(
        _: &std::collections::BTreeSet<String>,
        _: bool,
    ) -> Result<file_assoc::Outcome, String> {
        Err("寫不進去".to_owned())
    }

    #[test]
    fn the_file_association_switch_and_categories_call_the_backend_and_only_stick_when_it_works() {
        ASSOC_CALLS.with(|c| c.borrow_mut().clear());
        PAGE_OPENS.with(|c| c.set(0));
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.open_default_apps = count_page_open; // 測試不能真的開出系統設定視窗
        app.assoc_backend = record_assoc;
        app.handle(Action::SetFileAssoc(true), &ctx);
        assert!(app.settings.file_assoc);
        assert_eq!(
            PAGE_OPENS.with(|c| c.get()),
            0,
            "沒有副檔名被擋：不用開系統設定"
        );
        // 取消勾選一類、再勾選另一類：每次都用目前的總開關與類別重新套用
        app.handle(Action::SetFileAssocGroup("config".to_owned(), false), &ctx);
        app.handle(Action::SetFileAssocGroup("text".to_owned(), true), &ctx);
        app.handle(Action::SetFileAssocGroup("text".to_owned(), true), &ctx); // 沒變：不用再套用
        app.handle(Action::SetFileAssoc(false), &ctx);
        let calls = ASSOC_CALLS.with(|c| c.borrow().clone());
        let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            calls,
            vec![
                (names(&["code", "config"]), true),
                (names(&["code"]), true),
                (names(&["code", "text"]), true),
                (names(&["code", "text"]), false),
            ]
        );
        assert!(!app.settings.file_assoc);
        assert_eq!(
            app.settings.file_assoc_groups.len(),
            2,
            "關掉總開關之後類別的勾選還在"
        );
        assert!(app.modal.is_none());
        // 有副檔名程式沒辦法設定（使用者已經自己選過）：提示使用者自己確認，列出是哪些
        app.assoc_backend = blocked_assoc;
        app.handle(Action::SetFileAssoc(true), &ctx);
        let message = &app.modal.as_ref().expect("要提示").spec.message;
        assert!(message.contains(".py .json"), "{message}");
        assert_eq!(
            PAGE_OPENS.with(|c| c.get()),
            1,
            "剛打開、有副檔名被擋：開啟系統的預設應用程式頁"
        );
        app.modal = None;
        // 已經開著時再勾選類別、又有副檔名被擋：只提示，不再開系統設定
        app.handle(Action::SetFileAssocGroup("text".to_owned(), false), &ctx);
        assert_eq!(PAGE_OPENS.with(|c| c.get()), 1);
        app.modal = None;
        // 失敗：不記成已開啟、顯示錯誤
        app.handle(Action::SetFileAssoc(false), &ctx);
        app.assoc_backend = failing_assoc;
        app.handle(Action::SetFileAssoc(true), &ctx);
        assert!(!app.settings.file_assoc);
        assert!(
            app.log
                .iter()
                .any(|(k, m)| *k == LogKind::Error && m.contains("寫不進去"))
        );
    }

    #[test]
    fn the_default_terminal_switch_only_sticks_when_the_system_accepts_it() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.default_terminal_backend = |_| Err("系統說不行".to_owned());
        app.handle(Action::SetDefaultTerminal(true), &ctx);
        assert!(!app.default_terminal);
        let message = &app.modal.as_ref().expect("要說明原因").spec.message;
        assert!(message.contains("系統說不行"), "{message}");
        app.modal = None;
        app.default_terminal_backend = |_| Ok(());
        app.handoff_backend = |_, _| Ok(());
        app.handle(Action::SetDefaultTerminal(true), &ctx);
        assert!(app.default_terminal && app.modal.is_none());
        app.handle(Action::SetDefaultTerminal(false), &ctx);
        assert!(!app.default_terminal);
    }

    #[test]
    fn the_default_terminal_is_undone_when_programs_cannot_be_received() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        static REGISTERED: AtomicBool = AtomicBool::new(false);
        let mut app = App::new(None, Settings::default());
        app.default_terminal_backend = |on| {
            REGISTERED.store(on, SeqCst);
            Ok(())
        };
        app.handoff_backend = |app, _| {
            assert!(REGISTERED.load(SeqCst) && app.default_terminal);
            Err("接不了".to_owned())
        };
        app.handle(Action::SetDefaultTerminal(true), &egui::Context::default());
        assert!(!REGISTERED.load(SeqCst), "登記要取消");
        assert!(!app.default_terminal);
        let message = &app.modal.as_ref().expect("要說明原因").spec.message;
        assert!(message.contains("接不了"), "{message}");
    }

    #[test]
    fn a_double_clicked_program_is_run_only_after_asking_and_can_be_edited_instead() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("it's.command");
        std::fs::write(&file, "echo hi\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new(None, Settings::default());
        let answer = |app: &mut App, answer| {
            app.pending_runs.push_back(file.clone());
            app.ask_next_run();
            let then = app.modal.take().expect("要先問").then;
            assert!(app.all_terminals_mut().is_empty(), "回答之前不能執行");
            app.resolve_modal(then, answer, None, &ctx);
        };
        answer(&mut app, modal::Answer::Cancel);
        assert!(app.all_terminals_mut().is_empty() && app.doc.path.is_none());
        answer(&mut app, modal::Answer::No);
        assert_eq!(app.doc.path.as_deref(), Some(file.as_path()));
        answer(&mut app, modal::Answer::Yes);
        let typed = app.all_terminals_mut()[0].pending_text();
        assert!(typed.contains(".command") && typed.ends_with('\r'), "{typed}");
    }

    #[test]
    fn an_ssh_link_connects_only_after_asking_and_a_malformed_one_never_does() {
        let ctx = egui::Context::default();
        let mut settings = Settings::default();
        settings.default_terminal_ask = false; // 執行檔案不問，ssh 網址還是要問
        let mut app = App::new(None, settings);
        let ask = |app: &mut App, url: &str| {
            app.pending_ssh.push_back(url.to_owned());
            app.ask_next_ssh();
            assert!(app.all_terminals_mut().is_empty(), "回答之前不能連線");
            app.modal.take().expect("要先問")
        };
        let bad = ask(&mut app, "ssh://-oProxyCommand=id/\u{1b}[2J");
        assert!(matches!(bad.then, Then::Notice), "格式不對只說明");
        assert!(!bad.spec.message.contains('\u{1b}'));

        let url = "ssh://trusted.com@evil.example:2222/";
        let asked = ask(&mut app, url);
        for line in ["evil.example\n", "trusted.com\n", "2222\n"] {
            assert!(asked.spec.message.contains(line), "{}", asked.spec.message);
        }
        app.resolve_modal(asked.then, modal::Answer::Cancel, None, &ctx);
        assert!(app.all_terminals_mut().is_empty());

        let asked = ask(&mut app, url);
        app.resolve_modal(asked.then, modal::Answer::Yes, None, &ctx);
        let typed = app.all_terminals_mut()[0].pending_text();
        assert!(typed.contains("ssh") && typed.contains("-p 2222 "), "{typed}");
        assert!(typed.contains("trusted.com@evil.example"), "{typed}");
        assert_eq!(typed.matches(['\r', '\n']).count(), 1, "只有結尾的 Enter：{typed}");
    }

    #[test]
    fn clicking_an_ssh_link_in_the_preview_asks_instead_of_opening_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        // 滑鼠從上往下找到連結再點；回傳：交給瀏覽器的網址、點完之後的 App
        let click = |text: &str| -> (Vec<String>, App) {
            std::fs::write(&path, text).unwrap();
            let mut app = App::new(None, Settings::default());
            app.preview_plugins.clear();
            app.open_path(&path);
            app.toggle_preview();
            let ctx = egui::Context::default();
            let (mut time, mut opened) = (0.0, Vec::new());
            let mut frame = |app: &mut App, events: Vec<egui::Event>| {
                time += 0.05;
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 600.0),
                ));
                raw.time = Some(time);
                raw.focused = true;
                raw.events = events;
                let mut output = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        app.panes_ui(ui);
                    });
                });
                output.textures_delta.clear();
                for c in &output.platform_output.commands {
                    if let egui::OutputCommand::OpenUrl(u) = c {
                        opened.push(u.url.clone());
                    }
                }
                output.platform_output.cursor_icon == egui::CursorIcon::PointingHand
            };
            // 預覽在背景轉換，所以多試幾輪
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let pos = 'found: loop {
                assert!(std::time::Instant::now() < deadline, "預覽裡找不到連結");
                for y in (20..200).step_by(6) {
                    let pos = egui::pos2(620.0, y as f32);
                    frame(&mut app, vec![egui::Event::PointerMoved(pos)]);
                    if frame(&mut app, vec![]) {
                        break 'found pos;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            for pressed in [true, false] {
                let event = egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                frame(&mut app, vec![event]);
            }
            (opened, app)
        };

        let label = "LINK".repeat(12);
        let (opened, mut app) = click(&format!("[{label}](ssh://me@example.com:2222)"));
        assert!(opened.is_empty(), "不能交給瀏覽器：{opened:?}");
        app.ask_next_ssh();
        assert!(app.all_terminals_mut().is_empty(), "回答之前不能連線");
        let asked = app.modal.take().expect("要先問");
        assert!(asked.spec.message.contains("example.com"));
        assert!(matches!(asked.then, Then::ConnectSsh(_)));

        // 不合格的 ssh 連結也不交給瀏覽器，只說明
        let (opened, mut app) = click(&format!("[{label}](ssh:example.com)"));
        assert!(opened.is_empty(), "{opened:?}");
        app.ask_next_ssh();
        assert!(matches!(app.modal.take().expect("要說明").then, Then::Notice));

        // 其他網址照舊
        let (opened, app) = click(&format!("[{label}](https://example.com/)"));
        assert_eq!(opened, ["https://example.com/"]);
        assert!(app.pending_ssh.is_empty());
    }

    #[test]
    fn the_cli_command_switch_calls_the_backend_reminds_about_path_and_only_sticks_when_it_works() {
        fn works(_: bool) -> Result<(), String> {
            Ok(())
        }
        fn fails(_: bool) -> Result<(), String> {
            Err("不行".to_owned())
        }
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.cli_backend = works;
        app.handle(Action::SetCliCommand(true), &ctx);
        assert!(app.settings.cli_command);
        let message = &app.modal.as_ref().expect("加入時要顯示提醒").spec.message;
        assert!(message.contains("PATH"), "{message}");
        assert_eq!(message.contains("export PATH"), !cfg!(windows), "{message}");
        app.modal = None;
        app.handle(Action::SetCliCommand(false), &ctx);
        assert!(
            !app.settings.cli_command && app.modal.is_none(),
            "移除時不用提醒"
        );
        app.cli_backend = fails;
        app.handle(Action::SetCliCommand(true), &ctx);
        assert!(
            !app.settings.cli_command && app.modal.is_none(),
            "加入失敗：不記成已開啟，也不顯示提醒"
        );
    }

    #[test]
    fn the_desktop_entry_switch_calls_the_backend_and_only_sticks_when_it_works() {
        use std::sync::atomic::{AtomicI32, Ordering};
        static LAST: AtomicI32 = AtomicI32::new(0);
        fn works(on: bool) -> Result<(), String> {
            LAST.store(if on { 1 } else { -1 }, Ordering::SeqCst);
            Ok(())
        }
        fn fails(_: bool) -> Result<(), String> {
            Err("不行".to_owned())
        }
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.desktop_backend = works;
        app.sync_desktop_entry();
        assert_eq!(LAST.load(Ordering::SeqCst), 0, "設定沒開時不碰系統");
        app.handle(Action::SetDesktopEntry(true), &ctx);
        assert!(app.settings.desktop_entry && app.modal.is_some());
        app.modal = None;
        LAST.store(0, Ordering::SeqCst);
        app.sync_desktop_entry();
        assert_eq!(LAST.load(Ordering::SeqCst), 1, "開著時啟動會更新成目前的位置");
        app.handle(Action::SetDesktopEntry(false), &ctx);
        assert!(!app.settings.desktop_entry && app.modal.is_none());
        assert_eq!(LAST.load(Ordering::SeqCst), -1);
        app.desktop_backend = fails;
        app.handle(Action::SetDesktopEntry(true), &ctx);
        assert!(!app.settings.desktop_entry, "失敗：不記成已開啟");
    }

    #[test]
    fn the_shell_menu_switch_calls_the_backend_and_only_sticks_when_it_works() {
        use std::sync::atomic::{AtomicI32, Ordering};
        // 0：沒呼叫過；1：最後一次要加入；-1：最後一次要移除
        static LAST: AtomicI32 = AtomicI32::new(0);
        fn works(on: bool, labels: &shell_integration::Labels) -> Result<(), String> {
            assert!(!labels.open.is_empty() && !labels.pick.is_empty());
            LAST.store(if on { 1 } else { -1 }, Ordering::SeqCst);
            Ok(())
        }
        fn fails(_: bool, _: &shell_integration::Labels) -> Result<(), String> {
            Err("拒絕存取".to_owned())
        }
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.shell_menu_backend = works;
        app.sync_shell_menu();
        assert_eq!(LAST.load(Ordering::SeqCst), 0, "設定沒開時不碰系統");
        app.handle(Action::SetShellMenu(true), &ctx);
        assert!(app.settings.shell_menu);
        assert_eq!(LAST.load(Ordering::SeqCst), 1);
        LAST.store(0, Ordering::SeqCst);
        app.sync_shell_menu();
        assert_eq!(
            LAST.load(Ordering::SeqCst),
            1,
            "開著時啟動會更新成目前的位置與語言"
        );
        app.handle(Action::SetShellMenu(false), &ctx);
        assert!(!app.settings.shell_menu);
        assert_eq!(LAST.load(Ordering::SeqCst), -1);
        // 失敗：開關維持原狀，輸出面板有錯誤
        app.shell_menu_backend = fails;
        let before = app.log.len();
        app.handle(Action::SetShellMenu(true), &ctx);
        assert!(!app.settings.shell_menu, "加入失敗，不能記成已開啟");
        assert!(app.log.len() > before && app.log.last().is_some_and(|l| l.1.contains("拒絕存取")));
    }

    #[test]
    fn paths_from_the_command_line_open_on_the_first_frame_and_a_folder_asks_which_files() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("sub"));
        std::fs::write(&a, "x").unwrap();
        std::fs::create_dir(&b).unwrap();
        std::fs::write(b.join("c.txt"), "y").unwrap();
        let mut app = App::new(None, Settings::default());
        app.file_dialogs = fake_dialog(|r| vec![r.dir.unwrap().join("c.txt")]);
        app.open_dropped(vec![a.clone(), b.clone()], &egui::Context::default());
        assert!(app.find_open_path(&a).is_some(), "檔案直接開");
        assert!(
            app.find_open_path(&b.join("c.txt")).is_some(),
            "資料夾：從交談窗選的檔案"
        );
    }

    #[test]
    fn tab_settings_change_through_actions_and_the_active_documents_file_type_decides_the_width() {
        let dir = tempfile::tempdir().unwrap();
        let (rs, py, txt) = (
            dir.path().join("a.rs"),
            dir.path().join("b.py"),
            dir.path().join("c.txt"),
        );
        for p in [&rs, &py, &txt] {
            std::fs::write(p, "x").unwrap();
        }
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.handle(Action::SetTabWidth(8), &ctx);
        app.handle(
            Action::SetLanguageTabWidth("Rust".to_owned(), Some(2)),
            &ctx,
        );
        app.handle(
            Action::SetLanguageTabWidth("Python".to_owned(), Some(4)),
            &ctx,
        );
        app.handle(Action::SetTabSpaces(true), &ctx);
        assert_eq!((app.settings.tab_width, app.settings.tab_spaces), (8, true));
        // 作用中的文件是什麼檔案類型，Tab 欄寬就是那一類的
        let width_after_opening = |app: &mut App, path: &std::path::Path| {
            app.open_path(path);
            app.apply_tab_settings();
            (
                feditor_core::motion::tab_width(),
                feditor_core::motion::tab_uses_spaces(),
            )
        };
        assert_eq!(width_after_opening(&mut app, &rs), (2, true));
        assert_eq!(width_after_opening(&mut app, &py), (4, true));
        assert_eq!(
            width_after_opening(&mut app, &txt),
            (8, true),
            "沒有個別設定的用預設的"
        );
        // 拿掉個別設定就回到預設；範圍也會拉回
        app.handle(
            Action::SetLanguageWrapStyle("Python".to_owned(), Some(syntax::WrapStyle::Hang)),
            &ctx,
        );
        assert_eq!(
            app.settings.wrap_style_for("Python"),
            Some(syntax::WrapStyle::Hang)
        );
        app.handle(
            Action::SetLanguageWrapStyle("Python".to_owned(), None),
            &ctx,
        );
        assert_eq!(
            app.settings.wrap_style_for("Python"),
            None,
            "移除之後用語言本身的預設"
        );
        app.handle(Action::SetLanguageTabWidth("Rust".to_owned(), None), &ctx);
        assert!(!app.settings.tab_widths.contains_key("Rust"));
        app.handle(Action::SetTabWidth(200), &ctx);
        assert_eq!(app.settings.tab_width, settings::MAX_TAB_COLUMNS);
        app.handle(Action::SetTabSpaces(false), &ctx);
        app.apply_tab_settings();
        assert!(!feditor_core::motion::tab_uses_spaces());
        feditor_core::motion::set_tab_width(4);
    }

    #[test]
    fn the_margin_guide_is_switched_on_and_off_and_its_column_is_kept_through_set_view() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        let d = app.settings.view;
        assert_eq!(
            (d.ruler, d.ruler_column),
            (true, settings::DEFAULT_RULER_COLUMN)
        );
        app.handle(
            Action::SetView(settings::ViewOptions {
                ruler_column: 72,
                ..d
            }),
            &ctx,
        );
        assert_eq!(app.settings.view.ruler_column, 72);
        app.handle(
            Action::SetView(settings::ViewOptions {
                ruler: false,
                ..app.settings.view
            }),
            &ctx,
        );
        let v = app.settings.view;
        assert_eq!((v.ruler, v.ruler_column), (false, 72), "沒啟用時欄數還在");
        app.handle(
            Action::SetView(settings::ViewOptions { ruler: true, ..v }),
            &ctx,
        );
        assert_eq!(
            app.settings.view.ruler_column, 72,
            "再勾選回來還是原本的欄數"
        );
        assert_eq!(
            app.settings.view.word_wrap, d.word_wrap,
            "其他的顯示選項不受影響"
        );
    }
    #[test]
    fn the_plain_terminal_button_uses_the_default_shell_and_the_dropdown_picks_another_one_for_that_terminal_only()
     {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        let shell_of = |app: &App| app.doc.terminal.as_ref().map(|t| t.shell().to_owned());
        // 沒設定：系統預設（空字串）
        app.handle(Action::NewTerminal, &ctx);
        assert_eq!(shell_of(&app).as_deref(), Some(""));
        // 設了預設終端機：按鈕用它；下拉清單選別的只影響那一個
        app.settings.terminal_shell = "pwsh -NoLogo".to_owned();
        app.handle(Action::NewTerminal, &ctx);
        assert_eq!(shell_of(&app).as_deref(), Some("pwsh -NoLogo"));
        app.handle(Action::NewTerminalWith("cmd".to_owned()), &ctx);
        assert_eq!(shell_of(&app).as_deref(), Some("cmd"));
        assert_eq!(
            app.settings.terminal_shell, "pwsh -NoLogo",
            "預設沒有被改掉"
        );
        app.handle(Action::NewTerminal, &ctx);
        assert_eq!(
            shell_of(&app).as_deref(),
            Some("pwsh -NoLogo"),
            "下一次按鈕還是用預設的"
        );
        // 標籤上的 shell 圖示要知道這個分頁跑的是哪個 shell；文字分頁沒有
        let (pane, idx) = app.terminal_tabs()[0];
        assert_eq!(app.pane_tab_terminal_shell(pane, idx).as_deref(), Some(""));
        assert_eq!(
            app.pane_tab_terminal_shell(app.layout.focus, app.tabs.active())
                .as_deref(),
            Some("pwsh -NoLogo")
        );
        let text_pane = app.layout.root.leaves()[0];
        assert_eq!(
            app.pane_tab_terminal_shell(text_pane, 0),
            None,
            "文字分頁沒有 shell"
        );
        // 開著的終端機不受之後改的設定影響
        let first = app.terminal_tabs()[0];
        app.focus_pane(first.0);
        app.switch_tab(first.1);
        app.settings.terminal_shell = "nu".to_owned();
        assert_eq!(
            shell_of(&app).as_deref(),
            Some(""),
            "已經開著的還是當初的 shell"
        );
    }

    #[test]
    fn the_preview_font_size_is_adjusted_separately_from_the_editor_font_size() {
        let ctx = egui::Context::default();
        let mut app = App::new(None, Settings::default());
        let editor_size = app.settings.font_size;
        app.handle(Action::SetPreviewFontSize(20.0), &ctx);
        assert_eq!(app.settings.preview_font_size, 20.0);
        assert_eq!(app.settings.font_size, editor_size, "編輯區的字級不受影響");
        assert!(app.settings_dirty_since.is_some(), "要寫進設定");
        app.handle(Action::SetPreviewFontSize(9999.0), &ctx);
        assert_eq!(
            app.settings.preview_font_size,
            settings::MAX_FONT_SIZE,
            "拉回範圍內"
        );
        app.handle(Action::SetPreviewFontSize(f32::NAN), &ctx);
        assert_eq!(
            app.settings.preview_font_size, DEFAULT_PREVIEW_FONT_SIZE,
            "不是數字就用預覽自己的預設"
        );
    }

    /// 設定面板「介面」頁：「預設開啟」那一列有一串勾選框（比一般列高），
    /// 它下面的「終端機指令」列不能疊在最後一個勾選框上。
    #[test]
    fn settings_row_after_the_tall_default_open_row_does_not_overlap_it() {
        if !cli_command::supported() {
            return; // 「預設開啟」後面有下一列的只有 macOS、Linux
        }
        let (app, _dir) = app_for_preview();
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 900.0),
        ));
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(raw.clone(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.settings_page(ui, 0);
                });
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                egui::Shape::Text(t) => out.push((
                    t.galley.job.text.clone(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for s in &shapes {
            texts(&s.shape, &mut found);
        }
        let rect_of = |text: &str| found.iter().find(|(t, _)| t == text).map(|(_, r)| *r);
        let last_group = file_assoc::GROUPS.last().unwrap().label().to_owned();
        let (Some(last), Some(cli)) = (rect_of(&last_group), rect_of(&t("終端機指令"))) else {
            panic!("找不到文字：{found:?}");
        };
        assert!(
            cli.top() >= last.bottom(),
            "「終端機指令」（{cli:?}）疊在「{last_group}」（{last:?}）上"
        );
    }

    #[test]
    fn clicking_the_preview_pane_gives_it_the_input_focus_and_clicking_an_editor_pane_takes_it_back()
     {
        let (mut app, dir) = app_for_preview();
        app.open_path(&dir.path().join("a.md"));
        app.toggle_preview();
        let pv = app.preview_id().unwrap();
        let editor_pane = app.layout.focus;
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 700.0),
        ));
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let mut r = raw.clone();
            r.events = events;
            let mut output = ctx.run_ui(r, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.panes_ui(ui);
                });
            });
            output.textures_delta.clear();
        };
        let press = |pos: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ]
        };
        frame(&mut app, vec![]); // 先排一次版面，才知道每個窗格在哪
        frame(&mut app, vec![]);
        let rect_of = |app: &App, id| {
            app.pane_rects
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, r)| *r)
                .unwrap()
        };
        assert!(!app.preview_focused, "一開始焦點在編輯區");
        // 點預覽窗格
        let pv_rect = rect_of(&app, pv);
        frame(&mut app, press(pv_rect.center()));
        assert!(app.preview_focused, "預覽窗格取得輸入焦點");
        assert_eq!(
            app.layout.focus, editor_pane,
            "一般窗格的焦點（預覽跟著它）不變"
        );
        frame(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: pv_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        // 點編輯的窗格：焦點回來
        let ed_rect = rect_of(&app, editor_pane);
        frame(&mut app, press(ed_rect.center()));
        assert!(!app.preview_focused);
        // 換分頁也把焦點交還編輯區
        app.preview_focused = true;
        app.new_document();
        frame(&mut app, vec![]);
        assert!(!app.preview_focused);
        // 關掉預覽就沒有預覽焦點這回事
        app.preview_focused = true;
        app.close_preview(pv);
        assert!(!app.preview_focused);
    }

    #[test]
    fn tab_in_the_find_bar_only_switches_between_the_search_and_replace_fields() {
        let mut app = App::new(None, Settings::default());
        app.folder.open = true;
        let ctx = egui::Context::default();
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 600.0),
            ));
            raw.events = events;
            let mut output = ctx.run_ui(raw, |ui| {
                egui::Panel::top("find").show(ui, |ui| {
                    app.find_panel(ui);
                });
                egui::CentralPanel::default().show(ui, |_| {});
            });
            output.textures_delta.clear();
        };
        let tab = |shift: bool| {
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: Some(egui::Key::Tab),
                pressed: true,
                repeat: false,
                modifiers: if shift {
                    egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::NONE
                },
            }]
        };
        let focus = |ctx: &egui::Context| {
            (
                ctx.memory(|m| m.has_focus(find_input_id())),
                ctx.memory(|m| m.has_focus(replace_input_id())),
            )
        };
        ctx.memory_mut(|m| m.request_focus(find_input_id()));
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert_eq!(focus(&ctx), (true, false), "一開始在搜尋框");
        assert!(!app.find.show_replace);
        // 取代列收著：Tab 把它展開，並切到取代框
        frame(&mut app, tab(false));
        frame(&mut app, vec![]);
        assert!(app.find.show_replace);
        assert_eq!(focus(&ctx), (false, true));
        // 取代框 → 搜尋框
        frame(&mut app, tab(false));
        frame(&mut app, vec![]);
        assert_eq!(focus(&ctx), (true, false));
        // Shift+Tab 也一樣只在兩個框之間切換，不會跳到別的元件
        frame(&mut app, tab(true));
        frame(&mut app, vec![]);
        assert_eq!(focus(&ctx), (false, true));
        frame(&mut app, tab(true));
        frame(&mut app, vec![]);
        assert_eq!(focus(&ctx), (true, false));
        // 連按多次，焦點始終在這兩個框其中之一
        for _ in 0..7 {
            frame(&mut app, tab(false));
            frame(&mut app, vec![]);
            let (f, r) = focus(&ctx);
            assert!(f ^ r, "焦點跑到別的元件去了");
        }
    }

    #[test]
    fn icon_buttons_drawn_in_mouse_only_mode_are_not_reachable_with_tab() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(300.0, 200.0),
        ));
        let mut output = ctx.run_ui(raw, |ui| {
            let normal = icons::small_button(ui, Icon::Close, "x", true);
            let mouse = icons::mouse_only(|| icons::small_button(ui, Icon::Close, "x", true));
            assert!(normal.sense.is_focusable(), "一般的按鈕可以用 Tab 聚焦");
            assert!(!mouse.sense.is_focusable(), "mouse_only 裡的按鈕不行");
            assert!(mouse.sense.senses_click(), "但還是可以點");
            let after = icons::small_button(ui, Icon::Close, "x", true);
            assert!(after.sense.is_focusable(), "離開 mouse_only 就恢復");
        });
        output.textures_delta.clear();
    }

    #[test]
    fn changing_tabs_hands_the_keyboard_focus_back_to_the_editor() {
        let (mut app, _dir) = app_with_two_files();
        app.pending_editor_focus = false;
        app.switch_tab(0);
        assert!(app.pending_editor_focus, "切換分頁");
        app.pending_editor_focus = false;
        app.new_document();
        assert!(app.pending_editor_focus, "新增分頁");
        app.pending_editor_focus = false;
        app.close_tab(app.tabs.active());
        assert!(app.pending_editor_focus, "關閉分頁");
    }

    /// 開一個現有的檔案、打字、Ctrl+Z：內容回到檔案的樣子，未儲存標記就要消失。
    #[test]
    fn undoing_typing_in_an_opened_file_clears_the_unsaved_mark() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "hello\nworld\n").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&file);
        assert!(!app.doc.dirty);
        let ctx = egui::Context::default();
        let pane = app.layout.focus;
        let mut time = 0.0;
        let mut frame = |app: &mut App, events: Vec<egui::Event>| {
            time += 0.016;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 400.0),
            ));
            raw.events = events;
            raw.time = Some(time);
            raw.focused = true;
            let mut output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let App {
                        doc,
                        editor,
                        settings,
                        ..
                    } = &mut *app;
                    pane_ops::show_pane_editor(
                        ui,
                        pane,
                        doc,
                        editor,
                        settings.view,
                        None,
                        None,
                        false,
                        settings,
                    );
                });
            });
            output.textures_delta.clear();
        };
        ctx.memory_mut(|m| m.request_focus(editor_id(pane)));
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        frame(&mut app, vec![egui::Event::Text("x".into())]);
        assert!(app.doc.dirty, "打了字：未儲存");
        let z = |pressed| egui::Event::Key {
            key: egui::Key::Z,
            physical_key: Some(egui::Key::Z),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        frame(&mut app, vec![z(true)]);
        assert_eq!(app.doc.text(), "hello\nworld\n", "復原回原本的內容");
        assert!(!app.doc.dirty, "回到檔案的內容：不該再是未儲存");
        // 用輸入法輸入（Caps Lock 切換的英文模式：一個字母一個「確認」事件）：連續打的字，一次 Ctrl+Z 也要整段復原
        for c in ["a", "b", "c"] {
            frame(
                &mut app,
                vec![
                    egui::Event::Ime(egui::ImeEvent::Preedit {
                        text: String::new(),
                        active_range_chars: None,
                    }),
                    egui::Event::Ime(egui::ImeEvent::Commit(c.into())),
                ],
            );
        }
        assert_eq!(app.doc.text(), "abchello\nworld\n");
        assert!(app.doc.dirty);
        frame(&mut app, vec![z(true)]);
        assert_eq!(
            app.doc.text(),
            "hello\nworld\n",
            "一次 Ctrl+Z 把剛打的 abc 整段復原"
        );
        assert!(!app.doc.dirty);
        // 一個字一個畫面（真的打字的樣子）
        for c in ["h", "i", " ", "t", "h", "e", "r", "e"] {
            frame(&mut app, vec![egui::Event::Text(c.into())]);
            frame(&mut app, vec![]);
        }
        assert!(app.doc.dirty);
        frame(&mut app, vec![z(true)]);
        assert_eq!(
            app.doc.text(),
            "hello\nworld\n",
            "一個字一個畫面打的字，一次 Ctrl+Z 也整段復原"
        );
        assert!(!app.doc.dirty);
        let i = app.tabs.active();
        assert!(!app.pane_label(pane, i).2, "分頁標籤也不再標未儲存");
        assert!(!app.pane_tab_text(pane, i).contains('●'));
    }

    #[test]
    fn undoing_typing_in_an_opened_file_clears_the_unsaved_mark_for_every_file_type() {
        for name in [
            "a.py", "b.md", "c.rs", "d.js", "e.json", "f.html", "g.c", "h.txt", "i.yaml", "j.toml",
            "k.css", "l.sh", "m.ps1",
        ] {
            undo_clears_mark_for(name);
        }
    }

    fn undo_clears_mark_for(name: &str) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(name);
        std::fs::write(&file, "hello\nworld\n").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&file);
        assert!(!app.doc.dirty);
        let ctx = egui::Context::default();
        let pane = app.layout.focus;
        let mut time = 0.0;
        let mut frame = |app: &mut App, events: Vec<egui::Event>| {
            time += 0.016;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 400.0),
            ));
            raw.events = events;
            raw.time = Some(time);
            raw.focused = true;
            let mut output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let App {
                        doc,
                        editor,
                        settings,
                        ..
                    } = &mut *app;
                    pane_ops::show_pane_editor(
                        ui,
                        pane,
                        doc,
                        editor,
                        settings.view,
                        None,
                        None,
                        false,
                        settings,
                    );
                });
            });
            output.textures_delta.clear();
        };
        ctx.memory_mut(|m| m.request_focus(editor_id(pane)));
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        frame(&mut app, vec![egui::Event::Text("x".into())]);
        assert!(app.doc.dirty, "打了字：未儲存");
        let z = |pressed| egui::Event::Key {
            key: egui::Key::Z,
            physical_key: Some(egui::Key::Z),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        frame(&mut app, vec![z(true)]);
        assert_eq!(app.doc.text(), "hello\nworld\n", "復原回原本的內容");
        assert!(!app.doc.dirty, "回到檔案的內容：不該再是未儲存");
        // 用輸入法輸入（Caps Lock 切換的英文模式：一個字母一個「確認」事件）：連續打的字，一次 Ctrl+Z 也要整段復原
        for c in ["a", "b", "c"] {
            frame(
                &mut app,
                vec![
                    egui::Event::Ime(egui::ImeEvent::Preedit {
                        text: String::new(),
                        active_range_chars: None,
                    }),
                    egui::Event::Ime(egui::ImeEvent::Commit(c.into())),
                ],
            );
        }
        assert_eq!(app.doc.text(), "abchello\nworld\n");
        assert!(app.doc.dirty);
        frame(&mut app, vec![z(true)]);
        assert_eq!(
            app.doc.text(),
            "hello\nworld\n",
            "一次 Ctrl+Z 把剛打的 abc 整段復原"
        );
        assert!(!app.doc.dirty);
        // 一個字一個畫面（真的打字的樣子）
        for c in ["h", "i", " ", "t", "h", "e", "r", "e"] {
            frame(&mut app, vec![egui::Event::Text(c.into())]);
            frame(&mut app, vec![]);
        }
        assert!(app.doc.dirty);
        frame(&mut app, vec![z(true)]);
        assert_eq!(
            app.doc.text(),
            "hello\nworld\n",
            "一個字一個畫面打的字，一次 Ctrl+Z 也整段復原"
        );
        assert!(!app.doc.dirty);
        let i = app.tabs.active();
        assert!(!app.pane_label(pane, i).2, "分頁標籤也不再標未儲存");
        assert!(!app.pane_tab_text(pane, i).contains('●'));
    }

    /// 自動換行跟著檔案類型：只有設定過的類型換行，其他類型照預設；編輯區真的依文件的類型決定。
    #[test]
    fn word_wrap_is_decided_per_file_type_in_the_editor_view() {
        let dir = tempfile::tempdir().unwrap();
        let long: String = "word ".repeat(400);
        let (md, py) = (dir.path().join("a.md"), dir.path().join("b.py"));
        std::fs::write(&md, &long).unwrap();
        std::fs::write(&py, &long).unwrap();
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.handle(
            Action::SetLanguageWordWrap(Some("Markdown".to_owned()), Some(true)),
            &ctx,
        );
        assert!(app.settings.word_wrap_for(Some("Markdown")));
        assert!(
            !app.settings.word_wrap_for(Some("Python")),
            "別的類型不受影響"
        );
        assert!(!app.settings.view.word_wrap, "預設值沒有被動到");
        let pane = app.layout.focus;
        let rows_of = |app: &mut App, path: &std::path::Path| -> usize {
            app.open_path(path);
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 400.0),
            ));
            let mut output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let App {
                        doc,
                        editor,
                        settings,
                        ..
                    } = &mut *app;
                    pane_ops::show_pane_editor(
                        ui,
                        pane,
                        doc,
                        editor,
                        settings.view,
                        None,
                        None,
                        false,
                        settings,
                    );
                });
            });
            output.textures_delta.clear();
            // 畫面上排了幾列文字：換行時一行會佔很多列
            output
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, egui::epaint::Shape::Text(_)))
                .count()
        };
        let wrapped = rows_of(&mut app, &md);
        let plain = rows_of(&mut app, &py);
        assert!(
            wrapped > plain,
            "Markdown 換行排成多列（{wrapped}），Python 一行到底（{plain}）"
        );
        // 移除個別設定：回到預設（不換行）
        app.handle(
            Action::SetLanguageWordWrap(Some("Markdown".to_owned()), None),
            &ctx,
        );
        assert!(!app.settings.word_wrap_for(Some("Markdown")));
    }

    #[test]
    fn a_path_that_does_not_exist_opens_a_blank_unsaved_document_named_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("a.txt");
        std::fs::write(&existing, "aaa").unwrap();
        let fresh = dir.path().join("brand new.py");
        let mut app = App::new(None, Settings::default());
        app.open_dropped(vec![fresh.clone()], &egui::Context::default());
        assert_eq!(app.tabs.len(), 1, "空白文件直接用掉");
        assert_eq!(app.doc.name(), "brand new.py");
        assert!(app.doc.dirty && app.doc.buffer.is_empty(), "空白、尚未儲存");
        assert_eq!(app.doc.path.as_deref(), Some(fresh.as_path()));
        assert!(!fresh.exists(), "存檔之前不建立檔案");
        assert!(app.pending_editor_focus);
        // 再開一次同一個路徑：切過去，不會多開
        app.open_dropped(vec![fresh.clone()], &egui::Context::default());
        assert_eq!(app.tabs.len(), 1);
        // 存在的檔案照舊開在新分頁；不存在的再開一個新分頁
        app.open_dropped(vec![existing.clone(), dir.path().join("second.txt")], &egui::Context::default());
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.doc.name(), "second.txt");
        assert!(app.doc.dirty);
        // 存檔會建立檔案
        app.doc.buffer.insert(0, "hi");
        app.doc.sync();
        assert!(app.save());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("second.txt")).unwrap(),
            "hi"
        );
        assert!(!app.doc.dirty);
        // 資料夾不存在：還是開，但提醒存檔會失敗
        app.open_dropped(vec![dir.path().join("no such dir").join("x.txt")], &egui::Context::default());
        assert!(
            app.log
                .iter()
                .any(|(k, m)| *k == LogKind::Warn && m.contains("不存在")),
            "要有警告"
        );
        // 檔名不合法（Windows 保留名）：不開
        let tabs = app.tabs.len();
        app.open_dropped(vec![dir.path().join("CON")], &egui::Context::default());
        assert_eq!(app.tabs.len(), tabs);
    }

    #[test]
    fn opening_a_file_hands_the_keyboard_focus_to_the_editor_in_every_case() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "aaa").unwrap();
        std::fs::write(&b, "bbb").unwrap();
        let mut app = App::new(None, Settings::default());
        app.pending_editor_focus = false;
        app.open_path(&a); // 目前是空白文件：直接用掉它，沒有新分頁
        assert_eq!(app.tabs.len(), 1);
        assert!(app.pending_editor_focus, "開在原本空白的文件裡");
        app.pending_editor_focus = false;
        app.open_path(&b); // 開在新分頁
        assert!(app.pending_editor_focus, "開在新分頁");
        app.pending_editor_focus = false;
        app.open_path(&a); // 已經開著：切過去
        assert!(app.pending_editor_focus, "已經開著、切過去");
        app.pending_editor_focus = false;
        app.open_dropped(vec![b.clone()], &egui::Context::default()); // 拖進來／檔案總管轉交的
        assert!(app.pending_editor_focus, "拖進視窗或從檔案總管轉交");
    }

    #[test]
    fn panes_draw_without_panicking_and_each_pane_gets_its_own_tab_bar() {
        let (mut app, _dir) = app_with_two_files();
        let first = app.layout.focus;
        app.move_tab(first, 0, Target::Split(first, Side::Left));
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 700.0),
        ));
        for _ in 0..3 {
            let mut output = ctx.run_ui(raw.clone(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    assert!(app.panes_ui(ui).is_none());
                });
            });
            output.textures_delta.clear();
        }
        assert_eq!(app.layout.pane_count(), 2);
        assert!(app.tab_drag.is_none());
    }

    #[test]
    fn new_document_state_is_reset() {
        let mut app = app_with("hello");
        app.editor.set_caret(&mut app.doc.buffer, 3, false);
        app.doc = Document::new();
        app.text_replaced();
        assert_eq!(app.editor.sel.head, 0);
        assert!(app.find.current.is_none());
    }

    #[test]
    fn reordering_and_sorting_tabs_keep_each_tab_content_and_the_active_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        for (n, text) in [("c.txt", "ccc"), ("a.txt", "aaa"), ("b.txt", "bbb")] {
            let p = dir.path().join(n);
            std::fs::write(&p, text).unwrap();
            app.open_path(&p);
        }
        let pane = app.layout.focus;
        let order = |app: &App| {
            (0..app.tabs.len())
                .map(|i| app.pane_label(pane, i).0)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&app), ["c.txt", "a.txt", "b.txt"]);
        assert_eq!(app.doc.text(), "bbb");
        app.reorder_tab(pane, 2, 0); // b 拖到最前面
        assert_eq!(order(&app), ["b.txt", "c.txt", "a.txt"]);
        assert_eq!(
            (app.tabs.active(), app.doc.text()),
            (0, "bbb"),
            "作用中的還是 b"
        );
        app.sort_tabs(pane, false);
        assert_eq!(order(&app), ["a.txt", "b.txt", "c.txt"]);
        assert_eq!((app.tabs.active(), app.doc.text()), (1, "bbb"));
        app.sort_tabs(pane, true);
        assert_eq!(order(&app), ["c.txt", "b.txt", "a.txt"]);
        assert_eq!((app.tabs.active(), app.doc.text()), (1, "bbb"));
    }

    #[test]
    fn opening_files_uses_tabs_reuses_blank_and_switches_to_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        std::fs::write(&a, "aaa").unwrap();
        std::fs::write(&b, "bbb").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        assert_eq!(app.tabs.len(), 1, "空白文件直接被用掉");
        app.open_path(&b);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.doc.text(), "bbb");
        app.open_path(&a);
        assert_eq!(app.tabs.len(), 2, "已經開著的檔案不重複開");
        assert_eq!(app.doc.text(), "aaa");
        app.new_document();
        assert_eq!(app.tabs.len(), 3);
        app.new_document();
        assert_eq!(
            app.tabs.len(),
            4,
            "已經在空白文件上，「新增」照樣多開一份（各有序號）"
        );
        // 開檔案時才會用掉作用中的空白分頁：不會因此多出空分頁
        let c = dir.path().join("c.txt");
        std::fs::write(&c, "ccc").unwrap();
        app.open_path(&c);
        assert_eq!(app.tabs.len(), 4, "作用中的空白分頁被開檔案用掉");
        assert_eq!(app.doc.text(), "ccc");
    }

    /// 不真的開交談窗，直接用 `run` 的結果。
    fn fake_dialog(run: fn(file_dialog::Request) -> Vec<PathBuf>) -> file_dialog::Backend {
        file_dialog::Backend {
            run,
            background: false,
        }
    }

    /// 等背景的選檔交談窗有結果並處理完。
    fn finish_picking(app: &mut App, ctx: &egui::Context) {
        let start = Instant::now();
        while app.picking.is_some() {
            assert!(start.elapsed() < Duration::from_secs(10), "一直沒有結果");
            std::thread::sleep(Duration::from_millis(5));
            app.poll_picking(ctx);
        }
    }

    #[test]
    fn a_background_file_dialog_does_not_block_and_the_file_opens_when_it_returns() {
        static RELEASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "aaa").unwrap();
        std::fs::write(&b, "bbb").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        app.file_dialogs = file_dialog::Backend {
            run: |r| {
                while !RELEASE.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                vec![r.dir.unwrap().join("b.txt")]
            },
            background: true,
        };
        app.handle(Action::Open, &ctx);
        app.poll_picking(&ctx);
        assert!(app.picking.is_some(), "使用者還在選，已經返回了");
        app.open_dropped(vec![b.clone()], &ctx);
        assert_eq!(app.doc.text(), "aaa", "選檔時不接受別的操作");
        RELEASE.store(true, std::sync::atomic::Ordering::SeqCst);
        finish_picking(&mut app, &ctx);
        assert_eq!(app.doc.text(), "bbb");
    }

    #[test]
    fn closing_an_untitled_tab_waits_for_the_background_save_dialog() {
        static TARGET: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        let dir = tempfile::tempdir().unwrap();
        let target = TARGET.get_or_init(|| dir.path().join("saved.txt"));
        let ctx = egui::Context::default();
        let mut app = App::new(None, Settings::default());
        app.new_document();
        make_active_tab_dirty(&mut app);
        // 按了儲存但在交談窗取消：分頁留著
        app.file_dialogs = file_dialog::Backend {
            run: |_| Vec::new(),
            background: true,
        };
        app.resolve_modal(Then::CloseTab, modal::Answer::Yes, None, &ctx);
        assert_eq!(app.tabs.len(), 2, "還沒選好，不能先關");
        finish_picking(&mut app, &ctx);
        assert_eq!(app.tabs.len(), 2);
        assert!(app.doc.dirty, "取消另存：分頁與修改都留著");
        // 選了檔名：存好才關
        app.file_dialogs.run = |_| vec![TARGET.get().unwrap().clone()];
        app.resolve_modal(Then::CloseTab, modal::Answer::Yes, None, &ctx);
        assert_eq!(app.tabs.len(), 2);
        finish_picking(&mut app, &ctx);
        assert_eq!(std::fs::read_to_string(target).unwrap(), "x");
        assert_eq!(app.tabs.len(), 1);
    }

    #[test]
    fn closing_the_window_continues_after_the_background_save_dialog() {
        static TARGET: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        let dir = tempfile::tempdir().unwrap();
        TARGET.get_or_init(|| dir.path().join("saved.txt"));
        let ctx = egui::Context::default();
        let mut app = app_with("abc");
        app.doc.buffer.insert(0, "x");
        app.doc.sync();
        app.file_dialogs = file_dialog::Backend {
            run: |_| Vec::new(),
            background: true,
        };
        app.resolve_modal(Then::CloseWindow, modal::Answer::Yes, None, &ctx);
        finish_picking(&mut app, &ctx);
        assert!(!app.allow_close, "取消另存：視窗不關");
        app.file_dialogs.run = |_| vec![TARGET.get().unwrap().clone()];
        app.resolve_modal(Then::CloseWindow, modal::Answer::Yes, None, &ctx);
        assert!(!app.allow_close, "還沒選好，不能先關");
        finish_picking(&mut app, &ctx);
        assert!(app.allow_close && !app.doc.dirty);
    }

    #[test]
    fn a_macro_dialog_leaves_the_document_untouched_until_it_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ask.js");
        std::fs::write(
            &path,
            "editor.insert(0, 'X'); if (editor.confirm('go?')) editor.insert(0, 'Y');",
        )
        .unwrap();
        let ctx = egui::Context::default();
        let mut app = app_with("abc");
        app.run_macro_file(path.clone());
        assert!(app.is_asking());
        assert_eq!(app.doc.text(), "abc");
        assert!(!app.doc.sync() && !app.doc.dirty);
        // 對話框被別的蓋掉：會再問一次
        app.modal = None;
        app.ask_macro_dialog();
        assert!(app.modal.take().is_some());
        app.resolve_modal(Then::MacroDialog, modal::Answer::Yes, None, &ctx);
        assert!(!app.is_asking());
        assert_eq!(app.doc.text(), "YXabc");
        assert!(app.doc.dirty);
        app.editor.undo(&mut app.doc.buffer);
        assert_eq!(app.doc.text(), "abc", "整支巨集是一個復原步驟");
        app.doc.sync();
        // 停止：還原
        app.run_macro_file(path);
        app.modal = None;
        app.resolve_modal(Then::MacroDialog, modal::Answer::Cancel, None, &ctx);
        assert_eq!(app.doc.text(), "abc");
        assert!(!app.is_asking());
    }

    #[test]
    fn save_as_does_not_write_another_document_when_the_active_tab_changed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("t.txt");
        let mut app = app_with("abc");
        app.number_untitled_docs();
        let key = app.doc_key();
        app.new_document();
        assert!(!app.save_as_to(&key, &target));
        assert!(!target.exists());
        app.switch_tab(0);
        assert!(app.save_as_to(&key, &target));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "abc");
    }

    #[test]
    fn dropped_files_open_in_tabs_and_a_dropped_folder_asks_which_files_to_open() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        std::fs::write(&a, "aaa").unwrap();
        std::fs::write(&b, "bbb").unwrap();
        let mut app = App::new(None, Settings::default());
        // 交談窗以拖進來的資料夾為起點；這裡假裝使用者在那個資料夾裡選了 b.txt
        app.file_dialogs = fake_dialog(|r| vec![r.dir.unwrap().join("b.txt")]);
        app.open_dropped(vec![
            a.clone(),
            dir.path().to_path_buf(), // 資料夾
            b.clone(),
            b.clone(), // 同一個檔案重複
        ], &egui::Context::default());
        assert_eq!(app.tabs.len(), 2, "a、b 各一個分頁（空白文件被 a 用掉）");
        assert_eq!(app.doc.text(), "bbb", "最後一個成為作用中分頁");
        let warns = app
            .log
            .iter()
            .filter(|(kind, _)| *kind == LogKind::Warn)
            .count();
        assert_eq!(warns, 0, "資料夾不再被略過");
        // 再拖一次已經開著的檔案：切過去，不重複開
        app.open_dropped(vec![a.clone()], &egui::Context::default());
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.doc.text(), "aaa");
    }

    #[test]
    fn file_dialogs_start_in_the_folder_of_the_current_file() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "aaa").unwrap();
        let mut app = App::new(None, Settings::default());
        assert_eq!(
            app.dialog_dir(),
            None,
            "還沒存檔的文件沒有資料夾，交給系統決定"
        );
        app.open_path(&a);
        assert_eq!(app.dialog_dir().as_deref(), Some(dir.path()));
        std::fs::remove_dir_all(dir.path()).unwrap();
        assert_eq!(app.dialog_dir(), None, "資料夾不見了就不指定");
    }

    #[test]
    fn cancelling_the_dialog_for_a_dropped_folder_opens_nothing_and_it_is_asked_once_per_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "aaa").unwrap();
        let mut app = App::new(None, Settings::default());
        app.file_dialogs = fake_dialog(|_| Vec::new()); // 使用者按了取消
        app.open_dropped(vec![dir.path().to_path_buf()], &egui::Context::default());
        assert_eq!(app.tabs.len(), 1);
        assert!(app.doc.path.is_none(), "什麼都沒開");
        // 同一個資料夾拖兩次（同一批）只問一次：第二次回傳的檔案如果被開了兩次就會多出分頁
        app.file_dialogs = fake_dialog(|r| vec![r.dir.unwrap().join("a.txt")]);
        app.open_dropped(vec![dir.path().to_path_buf(), dir.path().to_path_buf()], &egui::Context::default());
        assert_eq!(app.tabs.len(), 1, "只開了一次（空白文件被用掉）");
        assert!(app.doc.path.is_some());
    }

    #[test]
    fn output_panel_toggles_and_peeks_open_for_errors_and_macro_output_only() {
        let mut app = App::new(None, Settings::default());
        assert!(!app.output_expanded(), "預設收合");
        app.push(LogKind::Info, "一般訊息");
        app.push(LogKind::Warn, "警告");
        assert!(!app.output_expanded(), "一般訊息與警告不會把面板彈開");
        app.push(LogKind::Error, "出錯了");
        assert!(app.output_expanded(), "錯誤讓面板暫時展開");
        assert!(!app.settings.show_output, "暫時展開不改設定");
        assert!(app.settings_dirty_since.is_none(), "也不用寫檔");
        // 暫時展開中按切換 = 收合，而且不留下設定變更
        app.toggle_output();
        assert!(!app.output_expanded());
        assert!(app.settings_dirty_since.is_none());
        // 使用者自己展開：寫進設定；之後來新訊息不影響
        app.toggle_output();
        assert!(app.output_expanded() && app.settings.show_output);
        assert!(app.settings_dirty_since.is_some());
        app.push(LogKind::Output, "巨集輸出");
        app.toggle_output();
        assert!(
            !app.output_expanded() && !app.settings.show_output,
            "再按一次收合，連暫時展開也一併清掉"
        );
        app.push(LogKind::Output, "console.log");
        assert!(app.output_expanded(), "巨集輸出也會暫時展開");
    }

    #[test]
    fn turning_the_output_pane_off_hides_it_for_good_but_keeps_recording() {
        let ctx = egui::Context::default();
        let mut app = App::new(None, Settings::default());
        app.handle(Action::SetOutputPane(false), &ctx);
        assert!(!app.settings.output_pane && app.settings_dirty_since.is_some());
        app.push(LogKind::Error, "出錯了");
        assert!(!app.output_expanded(), "錯誤也不會把面板彈開");
        assert_eq!(app.log.len(), 1, "輸出照樣記錄");
        app.toggle_output();
        assert!(
            !app.output_expanded() && !app.settings.show_output,
            "快速鍵也展不開"
        );
        // 再打開：之前暫時展開的狀態不會冒出來，面板回到收合
        app.handle(Action::SetOutputPane(true), &ctx);
        assert!(!app.output_expanded());
        app.toggle_output();
        assert!(app.output_expanded());
    }

    #[test]
    fn shortcut_character_is_dropped_but_other_text_is_kept() {
        let mut ev = vec![
            egui::Event::Text("m".into()),
            egui::Event::Text("x".into()),
            egui::Event::Text("M".into()),
            egui::Event::Text("ab".into()),
        ];
        assert_eq!(drop_key_text(&mut ev, egui::Key::M), 2, "大小寫都要丟");
        assert_eq!(ev.len(), 2);
        let mut ev = vec![egui::Event::Text("1".into()), egui::Event::Text("-".into())];
        assert_eq!(drop_key_text(&mut ev, egui::Key::Num1), 1);
        assert_eq!(drop_key_text(&mut ev, egui::Key::Minus), 1);
        assert!(ev.is_empty());
        let mut ev = vec![egui::Event::Text("f6".into())];
        assert_eq!(drop_key_text(&mut ev, egui::Key::F6), 1, "名稱也比對");
    }

    #[test]
    fn recording_asks_for_a_name_and_empty_names_are_refused_without_saving() {
        let mut app = App::new(None, Settings::default());
        app.macros.clear(); // App::new 會讀這台機器真實的巨集資料夾，測試不能受它影響
        app.ask_recording_name("editor.type('x');".into(), None, None);
        let p = app.modal.as_ref().expect("要先問名稱");
        assert!(p.input.is_some(), "有文字框");
        assert_eq!(p.input.as_ref().unwrap().text, "錄製的巨集", "預設名稱");
        assert_eq!(
            p.spec.dismiss, None,
            "Esc 不能關掉，免得錄好的東西不小心丟掉"
        );
        let ctx = egui::Context::default();
        let Pending { then, .. } = app.modal.take().unwrap();
        // 空白名稱：不存檔，換一個帶錯誤訊息的新對話框，來源碼還在
        app.resolve_modal(then, modal::Answer::Yes, Some("   ".into()), &ctx);
        let p = app.modal.as_ref().expect("重新詢問");
        assert!(p.spec.error.as_deref().unwrap().contains("空"));
        assert!(matches!(&p.then, Then::SaveRecording(s) if s == "editor.type('x');"));
        // 放棄：沒有對話框，也不存檔
        let Pending { then, .. } = app.modal.take().unwrap();
        app.resolve_modal(then, modal::Answer::No, None, &ctx);
        assert!(app.modal.is_none());
        assert!(app.log.iter().any(|(_, t)| t.contains("放棄")));
    }

    #[test]
    fn default_recording_name_skips_names_already_in_use() {
        let mut app = App::new(None, Settings::default());
        let entry = |name: &str| macro_lib::MacroEntry {
            path: PathBuf::from(format!("{name}.js")),
            name: name.to_owned(),
            shortcut: None,
            langs: Vec::new(),
        };
        app.macros.clear(); // 不受這台機器真實的巨集資料夾影響
        assert_eq!(app.unused_macro_name(), "錄製的巨集");
        app.macros = vec![entry("錄製的巨集"), entry("錄製的巨集 2")];
        assert_eq!(app.unused_macro_name(), "錄製的巨集 3");
    }

    /// 巨集庫裡的一支巨集：寫成真的檔案（要能被改寫檔頭），回傳放進 `app.macros` 的那一筆。
    fn macro_file(dir: &std::path::Path, file: &str, header: &str) -> macro_lib::MacroEntry {
        let path = dir.join(file);
        std::fs::write(&path, format!("{header}run();\n")).unwrap();
        macro_lib::scan(dir)
            .into_iter()
            .find(|m| m.path == path)
            .unwrap()
    }

    #[test]
    fn toolbar_and_panel_actions_hand_the_keyboard_focus_back_to_the_editor() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        let actions: Vec<(&str, Action)> = vec![
            ("開始錄製", Action::ToggleRecord),
            ("停止錄製", Action::ToggleRecord),
            ("重跑上一個巨集", Action::RerunMacro),
            ("開關預覽", Action::TogglePreview),
            ("改選執行環境", Action::SetRuntime("/p".into(), None)),
            (
                "改選專案命令",
                Action::SetProjectCommand("/p#cmd:Rust".into(), None),
            ),
            ("重新搜尋執行環境", Action::RefreshRuntime(PathBuf::new())),
            ("用文字包住選取", Action::Wrap("(".into(), ")".into())),
        ];
        for (what, action) in actions {
            app.pending_editor_focus = false;
            app.handle(action, &ctx);
            assert!(
                app.pending_editor_focus,
                "{what}之後鍵盤焦點要回到編輯區，不然得點編輯區才能打字，點了就會清掉選取"
            );
        }
        // 巨集相關的對話框關掉之後也是
        let macros = tempfile::tempdir().unwrap();
        app.macros = vec![macro_file(macros.path(), "m.js", "// @name M\n")];
        for then in [
            Then::SaveRecording("x;".into()),
            Then::RenameMacro(0),
            Then::DeleteMacro(0),
        ] {
            app.pending_editor_focus = false;
            app.resolve_modal(then, modal::Answer::Cancel, None, &ctx);
            assert!(app.pending_editor_focus);
        }
        // 設定面板、搜尋等本來就要輸入的地方不受影響：只有上面這些動作才會交還
        app.pending_editor_focus = false;
        app.handle(Action::FindNext, &ctx);
        assert!(!app.pending_editor_focus);
    }

    #[test]
    fn macro_panel_columns_line_up_whatever_the_names_and_shortcuts_are() {
        let dir = tempfile::tempdir().unwrap();
        let rs = dir.path().join("a.rs");
        std::fs::write(&rs, "fn main() {}\n").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&rs);
        app.macros = vec![
            macro_file(dir.path(), "a.js", "// @name 短\n// @shortcut Alt+M\n"),
            macro_file(
                dir.path(),
                "b.js",
                "// @name 名稱很長很長很長很長的巨集\n// @lang Rust\n",
            ),
            macro_file(dir.path(), "c.js", "// @name C\n// @shortcut Ctrl+Alt+K\n"),
        ];
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 700.0),
        ));
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(raw.clone(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.macro_panel(ui);
                });
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                egui::Shape::Text(t) => out.push((
                    t.galley.job.text.clone(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for s in &shapes {
            texts(&s.shape, &mut found);
        }
        let rects = |text: &str| {
            found
                .iter()
                .filter(|(t, _)| t == text)
                .map(|(_, r)| *r)
                .collect::<Vec<_>>()
        };
        // 適用的檔案類型下拉清單：不管名稱多長、有沒有快捷鍵，文字都從同一個 x 開始
        let mut lefts: Vec<f32> = rects("所有檔案")
            .iter()
            .chain(rects("Rust").iter())
            .map(|r| r.left())
            .collect();
        assert_eq!(lefts.len(), 3, "三列各有一個下拉清單：{found:?}");
        lefts.sort_by(f32::total_cmp);
        assert!(lefts[2] - lefts[0] < 0.5, "下拉清單沒有對齊：{lefts:?}");
        // 快捷鍵文字靠右對齊在同一欄
        let (alt_m, ctrl_k) = (rects("Alt+M"), rects("Ctrl+Alt+K"));
        assert!(alt_m.len() == 1 && ctrl_k.len() == 1, "{found:?}");
        assert!(
            (alt_m[0].right() - ctrl_k[0].right()).abs() < 0.5,
            "快捷鍵沒有靠右對齊：{:?} {:?}",
            alt_m[0],
            ctrl_k[0]
        );
    }

    #[test]
    fn macro_panel_is_only_as_wide_as_its_content_even_with_a_lot_of_room() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        app.macros = vec![
            macro_file(dir.path(), "a.js", "// @name 中標\n// @shortcut Alt+M\n"),
            macro_file(dir.path(), "b.js", "// @name 小標\n// @shortcut Alt+S\n"),
        ];
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, 700.0),
        ));
        let mut width = 0.0;
        for _ in 0..3 {
            let mut output = ctx.run_ui(raw.clone(), |ui| {
                let shown = egui::Area::new(egui::Id::unique("macro_area_test"))
                    .fixed_pos(egui::pos2(100.0, 50.0))
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| app.macro_panel(ui))
                    });
                width = shown.response.rect.width();
            });
            output.textures_delta.clear();
        }
        assert!(width < 480.0, "名稱很短時面板不該被撐寬：{width}");
    }

    #[test]
    fn closing_other_tabs_keeps_the_chosen_ones_and_asks_about_each_unsaved_one_in_turn() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        for _ in 0..3 {
            app.new_document(); // 共四個分頁
        }
        let pane = app.layout.focus;
        let name_of = |app: &App, i: usize| app.pane_label(pane, i).0;
        let keep_name = name_of(&app, 1);
        app.handle(Action::CloseTabs(pane, pane_ops::CloseKeep::Only(1)), &ctx);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(name_of(&app, 0), keep_name, "留下的是指定的那一個");

        // 有未儲存的：停下來問，答「不儲存」之後接著關下一個
        let mut app = App::new(None, Settings::default());
        for _ in 0..3 {
            app.new_document();
        }
        let pane = app.layout.focus;
        for i in [3usize, 1] {
            app.switch_tab(i);
            app.doc.buffer.insert(0, "x");
            app.doc.sync();
        }
        app.handle(Action::CloseTabs(pane, pane_ops::CloseKeep::Nothing), &ctx);
        assert!(app.modal.is_some(), "最後面那個未儲存的先問");
        assert_eq!(app.tabs.len(), 4, "還沒回答，什麼都沒關");
        app.resolve_modal(Then::CloseTab, modal::Answer::No, None, &ctx);
        assert!(app.modal.is_some(), "下一個未儲存的也要問");
        assert_eq!(app.tabs.len(), 2, "第一份處理完就關了，中間乾淨的直接關掉，停在下一個未儲存的");
        app.resolve_modal(Then::CloseTab, modal::Answer::Cancel, None, &ctx);
        assert!(app.closing_tabs.is_empty(), "取消：剩下的都不關了");
        assert!(app.tabs.len() >= 2);
    }

    #[test]
    fn close_keep_says_which_tabs_stay() {
        use pane_ops::CloseKeep::*;
        let kept = |k: pane_ops::CloseKeep| (0..5).filter(|&i| k.keeps(i)).collect::<Vec<_>>();
        assert_eq!(kept(Only(2)), vec![2]);
        assert_eq!(kept(UpTo(2)), vec![0, 1, 2]);
        assert_eq!(kept(From(2)), vec![2, 3, 4]);
        assert!(kept(Nothing).is_empty());
    }

    #[test]
    fn the_wrap_tool_surrounds_the_selection_and_hands_the_focus_back_without_clearing_it() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.doc.buffer = feditor_core::Buffer::from_text("say hello now");
        app.editor.sel = editor::model::Selection { anchor: 4, head: 9 };
        app.pending_editor_focus = false;
        app.handle(Action::Wrap("\"".into(), "\"".into()), &ctx);
        assert_eq!(app.doc.buffer.text(), "say \"hello\" now");
        assert_eq!(
            app.editor.sel.range(),
            5..10,
            "選取還在，按完可以直接接著打字或再包一層"
        );
        assert!(
            app.pending_editor_focus,
            "鍵盤焦點回到編輯區，不用點編輯區（點了會清掉選取）"
        );
        assert!(app.doc.dirty, "文件標成有修改");
        app.handle(Action::Wrap("(".into(), ")".into()), &ctx);
        assert_eq!(app.doc.buffer.text(), "say \"(hello)\" now");
    }

    #[test]
    fn wrap_presets_are_well_formed_and_custom_text_understands_backslash_escapes() {
        let presets = wrap_presets();
        assert!(
            presets.len() >= 8
                && presets.iter().all(|p| !p.prefix.is_empty()
                    && !p.suffix.is_empty()
                    && p.shown.contains('…')
                    && !p.name.is_empty())
        );
        let fence = presets.iter().find(|p| p.shown == "```…```").unwrap();
        assert_eq!(
            (fence.prefix, fence.suffix),
            ("```\n", "\n```"),
            "程式碼區塊前後各一行"
        );
        assert_eq!(unescape_wrap_text(r"a\nb\tc\\d"), "a\nb\tc\\d");
        assert_eq!(
            unescape_wrap_text(r"\x 與結尾的\"),
            r"\x 與結尾的\",
            "不認得的跳脫照原樣"
        );
        assert_eq!(unescape_wrap_text("<b>"), "<b>");
    }

    #[test]
    fn files_the_user_opens_are_remembered_newest_first_but_restoring_and_searching_do_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let file = |n: &str| {
            let p = dir.path().join(n);
            std::fs::write(&p, n).unwrap();
            p
        };
        let (a, b, c) = (file("a.txt"), file("b.txt"), file("c.txt"));
        let mut app = App::new(None, Settings::default());
        app.open_path(&a); // 還原上次的分頁、搜尋結果、巨集編輯走的是 open_path：不算「使用者開檔案」
        assert!(app.settings.recent_files.is_empty());
        app.open_path_recent(&a);
        app.open_path_recent(&b);
        app.open_dropped(vec![c.clone()], &egui::Context::default());
        let abs = |p: &std::path::Path| {
            std::path::absolute(p)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(
            app.settings.recent_files,
            [abs(&c), abs(&b), abs(&a)],
            "最近的在最前面"
        );
        assert!(app.settings_dirty_since.is_some(), "要寫進設定檔");
        app.open_path_recent(&a); // 已經開著、切過去：也算，移到最前面
        assert_eq!(app.settings.recent_files[0], abs(&a));
        assert_eq!(app.settings.recent_files.len(), 3, "不重複");
        // 開不了的檔案不記
        app.open_path_recent(&dir.path().join("不存在.txt"));
        assert_eq!(app.settings.recent_files.len(), 3);
    }

    #[test]
    fn only_the_ten_most_recent_files_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        for i in 0..13 {
            let p = dir.path().join(format!("f{i}.txt"));
            std::fs::write(&p, "x").unwrap();
            app.open_path_recent(&p);
        }
        assert_eq!(app.settings.recent_files.len(), recent::MAX_RECENT);
        assert!(
            app.settings.recent_files[0].ends_with("f12.txt")
                && app.settings.recent_files[9].ends_with("f3.txt")
        );
    }

    #[test]
    fn opening_from_the_recent_list_moves_the_file_up_and_a_missing_file_is_dropped_with_a_warning()
    {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.open_path_recent(&a);
        app.open_path_recent(&b);
        let first = app.settings.recent_files[1].clone(); // a
        app.handle(Action::OpenRecent(first.clone()), &ctx);
        assert_eq!(app.settings.recent_files[0], first, "點了的移到最前面");
        assert_eq!(
            app.doc
                .path
                .as_deref()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .as_deref(),
            Some("a.txt")
        );
        // 清單裡的檔案在清單外被刪了（沒有開在分頁裡）：開不了，從清單拿掉並說明
        let c = dir.path().join("c.txt");
        std::fs::write(&c, "c").unwrap();
        let gone = recent::push(&mut app.settings.recent_files, &c).unwrap();
        std::fs::remove_file(&c).unwrap();
        app.handle(Action::OpenRecent(gone.clone()), &ctx);
        assert!(!app.settings.recent_files.contains(&gone));
        assert!(
            app.log
                .iter()
                .any(|(k, t)| matches!(k, LogKind::Warn) && t.contains("已從最近開啟的清單移除"))
        );
    }

    #[test]
    fn clearing_the_recent_list_empties_it_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "a").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path_recent(&a);
        app.handle(Action::ClearRecent, &egui::Context::default());
        assert!(app.settings.recent_files.is_empty());
        assert!(app.log.iter().any(|(_, t)| t.contains("已清除")));
        let before = app.log.len();
        app.handle(Action::ClearRecent, &egui::Context::default());
        assert_eq!(app.log.len(), before, "已經是空的：不重複說");
    }

    /// 設定面板在某一頁的高度：連畫幾個畫面（讓需要多畫一次才穩定的版面穩定下來）後，面板外框的高度。
    fn settings_panel_height(app: &App, ctx: &egui::Context, tab: usize) -> f32 {
        let mut height = 0.0;
        app.settings_tab_request.set(Some(tab));
        for _ in 0..4 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 1000.0),
            ));
            let mut output = ctx.run_ui(raw, |ui| {
                let shown = egui::Area::new(egui::Id::unique("settings_area"))
                    .fixed_pos(egui::pos2(100.0, 50.0))
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| app.settings_panel(ui))
                    });
                height = shown.response.rect.height();
            });
            output.textures_delta.clear();
        }
        height
    }

    #[test]
    fn the_lan_page_draws_with_lan_on_an_open_pairing_and_paired_machines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lan_machines.conf");
        let mut app = App::new(None, Settings::default());
        app.lan_book_path = Some(path.clone());
        app.settings.lan_port = free_test_port();
        let ctx = egui::Context::default();
        app.handle(Action::SetLanEnabled(true), &ctx);
        app.handle(Action::LanNewPairing, &ctx);
        app.lan_book.upsert(lan_machines::Machine { id: "m1".into(), name: "mac".into(), secret: "S1".into(), paired_at: 1 });
        *app.lan_rename.borrow_mut() = Some(("m1".to_owned(), "新名稱".to_owned()));
        *app.lan_form.borrow_mut() = ("192.168.0.150".to_owned(), "ABCDE-FGHJK-LMNPQ-RSTUV".to_owned(), String::new());
        assert!(app.lan_state.is_some() && app.settings.lan_enabled);
        // 沒有 panic（RefCell 重複借用…）才算畫得出來；高度要有（不是空的）
        let height = settings_panel_height(&app, &egui::Context::default(), LAN_TAB);
        assert!(height > 150.0, "區網頁畫出來的高度太小：{height}");
        assert!(height < 700.0, "區網頁（配對中、有已配對的機器）高到放不進一般的畫面：{height}");
        // 同一個環境連續畫幾次（面板會記住最寬的那一頁）也不能 panic
        let shared = egui::Context::default();
        for _ in 0..3 {
            settings_panel_height(&app, &shared, LAN_TAB);
        }
    }

    #[test]
    fn the_settings_panel_is_as_tall_as_the_page_shown() {
        let app = App::new(None, Settings::default());
        let tabs = SETTINGS_TABS.len();
        // 每一頁單獨量一次（全新的畫面環境）
        let alone: Vec<f32> = (0..tabs)
            .map(|tab| settings_panel_height(&app, &egui::Context::default(), tab))
            .collect();
        assert!(
            alone.iter().all(|h| *h < 520.0),
            "每一頁都不該高到超出一般的畫面（快捷鍵頁靠捲軸）：{alone:?}"
        );
        // 同一個環境依序看過每一頁，先看最高的，再回頭看矮的
        let ctx = egui::Context::default();
        let tallest = (0..tabs)
            .max_by(|&a, &b| alone[a].total_cmp(&alone[b]))
            .unwrap();
        settings_panel_height(&app, &ctx, tallest);
        for tab in 0..tabs {
            let after = settings_panel_height(&app, &ctx, tab);
            assert!(
                (after - alone[tab]).abs() < 0.5,
                "第 {tab} 頁單獨看是 {}，看過最高的一頁之後變成 {after}",
                alone[tab]
            );
        }
    }

    #[test]
    fn the_macro_docs_button_opens_the_page_in_the_interface_language() {
        assert_eq!(
            macro_docs_url(false),
            "https://github.com/codemee/feditor/blob/main/docs/macros.md"
        );
        assert_eq!(
            macro_docs_url(true),
            "https://github.com/codemee/feditor/blob/main/docs/macros.en.md"
        );
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.handle(Action::OpenMacroDocs, &ctx);
        let opened = ctx.output(|o| o.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(u) if u.url.ends_with("docs/macros.md") || u.url.ends_with("docs/macros.en.md"))));
        assert!(opened, "要送出開啟網址的指令");
    }

    #[test]
    fn installing_or_removing_project_rules_takes_effect_without_a_restart() {
        const RULES: &str = "[[project]]\nlanguages = [\"Go\"]\nmanifest = [\"go.mod\"]\ntool = \"go\"\n[[project.command]]\nargs = [\"test\"]\n";
        let kind = ext_install::Kind::Project;
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new(None, Settings::default());
        app.project_rules_dir = Some(dir.path().to_path_buf());
        assert!(!app.project_runtime.supports("Go"));
        let mut answer = |app: &mut App, action: JobAction, answer: modal::Answer| {
            let (tx, rx) = std::sync::mpsc::channel();
            let job = InstallJob { action, reply: Some(tx), expired: None };
            app.finish_install(job, answer, &ctx);
            rx.recv().unwrap()
        };
        let plan = || ext_install::plan(kind, "go", RULES, dir.path()).unwrap();
        // 按取消：沒有寫入
        assert!(answer(&mut app, JobAction::Install(plan()), modal::Answer::Cancel).is_err());
        assert!(!app.project_runtime.supports("Go") && !dir.path().join("go.toml").exists());
        assert!(answer(&mut app, JobAction::Install(plan()), modal::Answer::Yes).is_ok());
        assert!(app.project_runtime.supports("Go"), "裝好立刻認得 Go");
        let removal = ext_install::plan_remove(kind, "go", dir.path()).unwrap();
        assert!(answer(&mut app, JobAction::Remove(removal), modal::Answer::Yes).is_ok());
        assert!(!app.project_runtime.supports("Go"), "移除之後立刻不認得");
    }

    #[test]
    fn the_examples_page_applies_what_it_lists_and_fits_on_the_screen() {
        let root = tempfile::tempdir().unwrap();
        let dir_of = |kind: ext_install::Kind| Some(root.path().join(kind.word()));
        let ctx = egui::Context::default();
        let mut app = App::new(None, Settings::default());
        app.project_rules_dir = dir_of(ext_install::Kind::Project);
        assert_eq!(SETTINGS_TABS[EXAMPLES_TAB], "範例");
        // 全部會套用、一個會略過（兩段都有，最高）：都放得進一般的畫面
        app.examples = example_pack::check(&dir_of);
        let height = |app: &App| settings_panel_height(app, &egui::Context::default(), EXAMPLES_TAB);
        assert!(height(&app) < 520.0, "{}", height(&app));
        app.examples[0].skip = Some("已經有 uppercase.js".to_owned());
        assert!(height(&app) < 520.0, "{}", height(&app));

        app.apply_examples(&dir_of, &ctx);
        assert!(app.project_runtime.supports("Go"), "套用後立刻生效");
        assert!(example_pack::check(&dir_of).iter().all(|e| e.skip.is_some()));
        let applied = |app: &App| app.log.iter().filter(|(_, m)| m.contains("已套用範例")).count();
        assert_eq!(applied(&app), 1);
        app.apply_examples(&dir_of, &ctx);
        assert_eq!(applied(&app), 1, "沒有東西可以套用時不說套用了");
    }

    #[test]
    fn show_shortcuts_opens_the_settings_panel_on_the_shortcuts_page() {
        let mut app = App::new(None, Settings::default());
        app.macro_open = true;
        app.handle(Action::ShowShortcuts, &egui::Context::default());
        assert!(app.settings_open && !app.macro_open);
        assert_eq!(app.settings_tab_request.get(), Some(SHORTCUTS_TAB));
        assert_eq!(SETTINGS_TABS[SHORTCUTS_TAB], "快捷鍵");
    }

    #[test]
    fn the_shortcuts_page_lists_built_in_shortcuts_and_the_macros_that_have_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        app.macros = vec![
            macro_file(
                dir.path(),
                "a.js",
                "// @name 通用巨集\n// @shortcut Ctrl+Alt+U\n",
            ),
            macro_file(
                dir.path(),
                "b.js",
                "// @name 只給 Python\n// @lang Python\n// @shortcut Alt+P\n",
            ),
            macro_file(dir.path(), "c.js", "// @name 沒設快捷鍵\n"),
        ];
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 1400.0),
        ));
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(raw.clone(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.settings_page(ui, SHORTCUTS_TAB);
                });
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for s in &shapes {
            texts(&s.shape, &mut found);
        }
        // 清單超過一定高度就用捲軸：畫面上看得到的是最上面一段（內建的），巨集在最下面，要捲過去才會畫出來
        for expected in ["Ctrl+S", "Ctrl+Shift+S", "Ctrl+N"] {
            assert!(
                found.iter().any(|t| t == expected),
                "快捷鍵頁沒有「{expected}」：{found:?}"
            );
        }
        let rows = shortcuts::macro_rows(&app.macros, app.doc_lang());
        let listed: Vec<(&str, &str)> = rows
            .iter()
            .map(|(name, _, keys, _)| (name.as_str(), keys.as_str()))
            .collect();
        assert!(listed.contains(&("通用巨集", "Ctrl+Alt+U")), "{listed:?}");
        assert!(
            rows.iter()
                .any(|(name, langs, keys, _)| name == "只給 Python"
                    && langs == &["Python"]
                    && keys == "Alt+P"),
            "{listed:?}"
        );
        assert!(
            !rows.iter().any(|(name, ..)| name.contains("沒設快捷鍵")),
            "沒有快捷鍵的巨集不列"
        );
    }

    #[test]
    fn recording_can_limit_the_macro_to_the_current_file_type() {
        let dir = tempfile::tempdir().unwrap();
        let rs = dir.path().join("a.rs");
        std::fs::write(&rs, "fn main() {}\n").unwrap();
        let mut app = App::new(None, Settings::default());
        app.macros.clear();
        // 沒有語言的文件（新的空白文件）：沒有選項，只能是所有檔案
        app.ask_recording_name("x;".into(), None, None);
        assert!(
            app.modal
                .as_ref()
                .unwrap()
                .input
                .as_ref()
                .unwrap()
                .choices
                .is_empty()
        );
        app.modal = None;
        app.open_path(&rs);
        app.ask_recording_name("x;".into(), None, None);
        let input = app.modal.as_ref().unwrap().input.as_ref().unwrap();
        assert_eq!(input.choices, ["所有檔案", "只有 Rust 檔案"]);
        assert_eq!(input.choice, 0, "預設是所有檔案");
        // 輸入有誤重新詢問時，保留使用者剛才選的
        app.modal = None;
        app.modal_choice = 1;
        app.ask_recording_name("x;".into(), Some(String::new()), Some("錯".into()));
        assert_eq!(
            app.modal.as_ref().unwrap().input.as_ref().unwrap().choice,
            1
        );
    }

    #[test]
    fn the_file_types_dropdown_lists_every_language_and_toggling_one_gives_the_new_list() {
        let names = macro_type_names(&[]);
        assert!(
            ["Rust", "Python", "Go"]
                .iter()
                .all(|n| names.iter().any(|x| x == n)),
            "目前支援的語言都在清單裡：{names:?}"
        );
        // 檔頭寫了清單裡沒有的名稱：列在最前面，才能取消
        let with_extra = macro_type_names(&["Klingon".to_owned(), "rust".to_owned()]);
        assert_eq!(with_extra[0], "Klingon");
        assert_eq!(
            with_extra
                .iter()
                .filter(|n| n.eq_ignore_ascii_case("rust"))
                .count(),
            1,
            "已經有的不重複列"
        );
        // 勾選加在後面，取消拿掉（不分大小寫），其餘順序不變
        let langs = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(toggled_langs(&[], "Rust", true), ["Rust"]);
        assert_eq!(
            toggled_langs(&langs(&["Rust"]), "Python", true),
            ["Rust", "Python"]
        );
        assert_eq!(
            toggled_langs(&langs(&["Rust", "Python"]), "rust", false),
            ["Python"]
        );
        assert!(
            toggled_langs(&langs(&["Python"]), "Python", false).is_empty(),
            "全部取消就回到所有檔案"
        );
    }

    #[test]
    fn choosing_file_types_rewrites_the_lang_tag_and_clearing_them_makes_the_macro_universal() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        app.macros = vec![macro_file(dir.path(), "m.js", "// @name M\n")];
        let ctx = egui::Context::default();
        let read = || std::fs::read_to_string(dir.path().join("m.js")).unwrap();
        // 改完會重新掃描「真正的」巨集資料夾，所以每次都先把測試用的清單放回去，免得改到使用者自己的巨集
        let reload = |app: &mut App| app.macros = macro_lib::scan(dir.path());
        app.handle(
            Action::SetMacroLangs(0, vec!["Rust".into(), "Python".into()]),
            &ctx,
        );
        assert_eq!(read(), "// @lang Rust, Python\n// @name M\nrun();\n");
        reload(&mut app);
        assert_eq!(app.macros[0].langs, ["Rust", "Python"]);
        app.handle(Action::SetMacroLangs(0, vec!["Go".into()]), &ctx);
        assert_eq!(read(), "// @lang Go\n// @name M\nrun();\n");
        reload(&mut app);
        app.handle(Action::SetMacroLangs(0, Vec::new()), &ctx);
        assert_eq!(read(), "// @name M\nrun();\n", "清空：回到所有檔案");
        reload(&mut app);
        assert!(app.macros[0].langs.is_empty());
        assert!(app.modal.is_none(), "不再跳對話框");
    }
    #[test]
    fn macros_for_different_file_types_may_share_a_shortcut_but_overlapping_scopes_may_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        let key = egui::KeyboardShortcut::new(
            egui::Modifiers::ALT | egui::Modifiers::COMMAND,
            egui::Key::K,
        );
        app.macros = vec![
            macro_file(
                dir.path(),
                "rust.js",
                "// @name R\n// @lang Rust\n// @shortcut Ctrl+Alt+K\n",
            ),
            macro_file(dir.path(), "py.js", "// @name P\n// @lang Python\n"),
            macro_file(dir.path(), "all.js", "// @name A\n"),
        ];
        let by_name = |app: &App, n: &str| app.macros.iter().position(|m| m.name == n).unwrap();
        // Python 專用的可以用 Rust 專用的那個快捷鍵
        let p = by_name(&app, "P");
        app.set_macro_shortcut(p, Some(key));
        assert!(
            std::fs::read_to_string(dir.path().join("py.js"))
                .unwrap()
                .contains("@shortcut Ctrl+Alt+K")
        );
        // 通用的和任何範圍都重疊：拒絕
        app.macros = macro_lib::scan(dir.path());
        let a = by_name(&app, "A");
        app.set_macro_shortcut(a, Some(key));
        assert!(
            !std::fs::read_to_string(dir.path().join("all.js"))
                .unwrap()
                .contains("@shortcut"),
            "通用的不能搶"
        );
        assert!(app.log.iter().any(|(_, t)| t.contains("已經是巨集")));
        // 把 Python 專用的改成也適用 Rust：範圍重疊，快捷鍵衝突，不改並說明原因
        let ctx = egui::Context::default();
        app.macros = macro_lib::scan(dir.path());
        let p = by_name(&app, "P");
        app.handle(
            Action::SetMacroLangs(p, vec!["Python".into(), "Rust".into()]),
            &ctx,
        );
        assert!(
            app.log.iter().any(|(_, t)| t.contains("重疊")),
            "要說明原因"
        );
        assert_eq!(
            macro_lib::parse_langs(&std::fs::read_to_string(dir.path().join("py.js")).unwrap()),
            ["Python"]
        );
    }

    #[test]
    fn a_macro_limited_to_a_file_type_does_not_run_on_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let rs = dir.path().join("a.rs");
        let txt = dir.path().join("a.txt");
        std::fs::write(&rs, "fn main() {}\n").unwrap();
        std::fs::write(&txt, "plain\n").unwrap();
        let macros = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        app.macros = vec![
            macro_file(macros.path(), "py.js", "// @name P\n// @lang Python\n"),
            macro_file(macros.path(), "all.js", "// @name A\n"),
        ];
        app.open_path(&rs);
        assert_eq!(app.doc_lang(), Some("Rust"));
        let (py, all) = (app.macros[0].clone(), app.macros[1].clone());
        assert!(!py.applies_to(app.doc_lang()) && all.applies_to(app.doc_lang()));
        // 面板、快捷鍵、F5 都走這個檢查：不適用就不執行，也不記成「上一個巨集」
        app.run_macro_entry(0);
        assert!(app.last_macro.is_none());
        assert!(
            app.log.iter().any(|(_, t)| t.contains("只適用於 Python")),
            "要說明原因"
        );
        app.last_macro = Some(py.path.clone());
        let before = app.log.len();
        app.handle(Action::RerunMacro, &egui::Context::default());
        assert!(
            app.log.len() > before && app.log.last().unwrap().1.contains("只適用於"),
            "F5 也一樣"
        );
        // 通用的照常執行
        app.run_macro_entry(1);
        assert_eq!(app.last_macro.as_deref(), Some(all.path.as_path()));
        // 純文字檔：只有通用的適用
        app.open_path(&txt);
        assert_eq!(app.doc_lang(), None);
        assert!(!py.applies_to(None) && all.applies_to(None));
    }

    #[test]
    fn recording_saves_the_current_language_only_when_the_limited_choice_is_picked() {
        let dir = tempfile::tempdir().unwrap();
        let rs = dir.path().join("a.rs");
        std::fs::write(&rs, "fn main() {}\n").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&rs);
        app.modal_choice = 0;
        assert!(app.recording_langs().is_empty(), "預設：所有檔案");
        app.modal_choice = 1;
        assert_eq!(app.recording_langs(), ["Rust"]);
        // 沒有語言的檔案（純文字）選不到第二個選項；就算殘留著 1 也不會寫出空的限定
        let txt = dir.path().join("a.txt");
        std::fs::write(&txt, "plain\n").unwrap();
        app.open_path(&txt);
        assert!(app.recording_langs().is_empty());
    }

    #[test]
    fn renaming_a_macro_rewrites_its_name_and_empty_names_ask_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.js");
        std::fs::write(&path, "// @shortcut F6\nrun();\n").unwrap();
        let mut app = App::new(None, Settings::default());
        app.macros = vec![macro_lib::MacroEntry {
            path: path.clone(),
            name: "m".into(),
            shortcut: None,
            langs: Vec::new(),
        }];
        let ctx = egui::Context::default();
        app.resolve_modal(
            Then::RenameMacro(0),
            modal::Answer::Yes,
            Some("  ".into()),
            &ctx,
        );
        assert!(
            app.modal.as_ref().unwrap().spec.error.is_some(),
            "空名稱要重新詢問"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "// @shortcut F6\nrun();\n",
            "沒有動檔案"
        );
        app.modal = None;
        app.resolve_modal(
            Then::RenameMacro(0),
            modal::Answer::Yes,
            Some(" 新名稱 ".into()),
            &ctx,
        );
        assert!(app.modal.is_none());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "// @name 新名稱\n// @shortcut F6\nrun();\n"
        );
        // 取消：什麼都不做
        app.resolve_modal(
            Then::RenameMacro(0),
            modal::Answer::Cancel,
            Some("別的".into()),
            &ctx,
        );
        assert!(std::fs::read_to_string(&path).unwrap().contains("新名稱"));
    }

    #[test]
    fn renaming_a_tab_file_renames_it_on_disk_and_refuses_bad_or_taken_names() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        std::fs::write(&a, "aaa").unwrap();
        std::fs::write(&b, "bbb").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        app.open_path(&b); // 作用中是 b
        let ctx = egui::Context::default();
        // 詢問時：預設是原檔名，只選主檔名
        app.ask_rename_file(None, None);
        let p = app.modal.as_ref().unwrap();
        assert_eq!(p.input.as_ref().unwrap().text, "b.txt");
        app.modal = None;
        // 別的分頁已經開著 a.txt：拒絕並重新詢問，帶著使用者打的字
        app.resolve_modal(
            Then::RenameFile,
            modal::Answer::Yes,
            Some("a.txt".into()),
            &ctx,
        );
        let p = app.modal.as_ref().expect("重新詢問");
        assert!(p.spec.error.as_deref().unwrap().contains("a.txt"));
        assert_eq!(p.input.as_ref().unwrap().text, "a.txt");
        assert!(b.exists());
        app.modal = None;
        // 不合法的檔名
        app.resolve_modal(
            Then::RenameFile,
            modal::Answer::Yes,
            Some("x/y.txt".into()),
            &ctx,
        );
        assert!(app.modal.as_ref().unwrap().spec.error.is_some());
        app.modal = None;
        // 成功
        app.resolve_modal(
            Then::RenameFile,
            modal::Answer::Yes,
            Some("c.md".into()),
            &ctx,
        );
        assert!(app.modal.is_none());
        let c = dir.path().join("c.md");
        assert!(c.exists() && !b.exists());
        assert_eq!(app.doc.path.as_deref(), Some(c.as_path()));
        assert_eq!(app.doc.text(), "bbb");
        assert_eq!(app.tabs.len(), 2);
        // 取消：不動
        app.resolve_modal(
            Then::RenameFile,
            modal::Answer::Cancel,
            Some("zzz.txt".into()),
            &ctx,
        );
        assert!(c.exists());
    }

    /// 測試用：App 的配色清單只用內建的，不受這台機器 themes 資料夾裡的檔案影響。
    fn app_with_builtin_schemes() -> App {
        let mut app = App::new(None, Settings::default());
        app.schemes = scheme::builtins();
        app
    }

    #[test]
    fn light_and_dark_use_their_own_scheme_and_unknown_names_fall_back() {
        use scheme::Role;
        let ctx = egui::Context::default();
        let mut app = app_with_builtin_schemes();
        app.settings.set_scheme_name(true, "Nord");
        app.settings.set_scheme_name(false, "GitHub Light");
        app.apply_schemes(&ctx);
        let by_name = |n: &str| {
            scheme::builtins()
                .into_iter()
                .find(|s| s.name == n)
                .unwrap()
        };
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).visuals.extreme_bg_color,
            by_name("Nord").get(Role::EditorBg)
        );
        assert_eq!(
            ctx.style_of(egui::Theme::Light).visuals.panel_fill,
            by_name("GitHub Light").get(Role::PanelBg)
        );
        // 只改深色：淺色不動
        let light_before = ctx.style_of(egui::Theme::Light).visuals.panel_fill;
        app.handle(Action::SetScheme(true, "Dracula".into()), &ctx);
        assert_eq!(app.settings.scheme_name(true), "Dracula");
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).visuals.extreme_bg_color,
            by_name("Dracula").get(Role::EditorBg)
        );
        assert_eq!(
            ctx.style_of(egui::Theme::Light).visuals.panel_fill,
            light_before
        );
        assert!(app.settings_dirty_since.is_some(), "選擇要寫進設定");
        // 設定檔裡的名稱不存在（例如自訂配色檔被刪了）：退回預設，不會壞掉
        app.settings.set_scheme_name(false, "已經被刪掉的配色");
        app.apply_schemes(&ctx);
        assert_eq!(
            ctx.style_of(egui::Theme::Light).visuals.panel_fill,
            by_name(scheme::DEFAULT_LIGHT).get(Role::PanelBg)
        );
    }

    #[test]
    fn editing_a_scheme_previews_live_and_closing_restores_the_chosen_one() {
        use scheme::Role;
        let ctx = egui::Context::default();
        let mut app = app_with_builtin_schemes();
        app.settings.set_scheme_name(true, "Dracula");
        let mut edit = scheme::pick(&app.schemes, true, "Dracula").clone();
        edit.set(Role::EditorBg, egui::Color32::from_rgb(9, 8, 7));
        app.scheme_edit = Some(edit);
        app.apply_schemes(&ctx);
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).visuals.extreme_bg_color,
            egui::Color32::from_rgb(9, 8, 7),
            "編輯中的顏色立刻預覽"
        );
        // 沒按儲存就放掉：回到清單裡選的那一套
        app.scheme_edit = None;
        app.apply_schemes(&ctx);
        let dracula = scheme::builtins()
            .into_iter()
            .find(|s| s.name == "Dracula")
            .unwrap();
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).visuals.extreme_bg_color,
            dracula.get(Role::EditorBg)
        );
        // 編輯中的是深色配色，淺色那一邊不受影響
        let light = ctx.style_of(egui::Theme::Light).visuals.panel_fill;
        let mut edit = dracula.clone();
        edit.set(Role::PanelBg, egui::Color32::from_rgb(1, 1, 1));
        app.scheme_edit = Some(edit);
        app.apply_schemes(&ctx);
        assert_eq!(ctx.style_of(egui::Theme::Light).visuals.panel_fill, light);
    }

    #[test]
    fn saving_a_scheme_as_a_custom_one_validates_the_name_and_selects_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_builtin_schemes();
        // 沒有正在編輯的配色
        assert!(app.save_scheme_as(dir.path(), "X").is_err());
        let mut edit = scheme::pick(&app.schemes, true, "Dracula").clone();
        edit.set(scheme::Role::SynKeyword, egui::Color32::from_rgb(1, 2, 3));
        app.scheme_edit = Some(edit);
        // 空的、與內建同名：拒絕，編輯中的還在
        assert!(
            app.save_scheme_as(dir.path(), "  ")
                .unwrap_err()
                .contains("空")
        );
        assert!(
            app.save_scheme_as(dir.path(), "Nord")
                .unwrap_err()
                .contains("內建")
        );
        assert!(app.scheme_edit.is_some());
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "拒絕時不寫檔"
        );
        // 成功：寫出檔案、設為深色主題的配色、結束編輯
        app.save_scheme_as(dir.path(), "我的 Dracula").unwrap();
        assert!(app.scheme_edit.is_none());
        assert_eq!(app.settings.scheme_name(true), "我的 Dracula");
        assert_eq!(app.settings.scheme_name(false), "", "淺色不受影響");
        let (custom, messages) = scheme::load_custom(dir.path());
        assert!(messages.is_empty());
        assert_eq!(custom.len(), 1);
        assert_eq!(custom[0].name, "我的 Dracula");
        assert!(custom[0].dark);
    }

    #[test]
    fn save_as_never_overwrites_another_custom_scheme() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_builtin_schemes();
        let mut mine = scheme::default_for(true);
        mine.name = "甲".into();
        mine.builtin = false;
        let path = scheme::save_custom(dir.path(), &mine).unwrap();
        mine.path = Some(path.clone());
        app.schemes = scheme::combined(&[mine.clone()]);
        // 正在編輯別的配色，想另存成「甲」：已經有了，拒絕
        app.scheme_edit = Some(scheme::pick(&app.schemes, true, "Dracula").clone());
        assert!(
            app.save_scheme_as(dir.path(), "甲")
                .unwrap_err()
                .contains("已經有")
        );
        // 正在編輯「甲」本身再存成「甲」：寫回原檔
        app.scheme_edit = Some(mine.clone());
        let before = std::fs::read_dir(dir.path()).unwrap().count();
        app.save_scheme_as(dir.path(), "甲").unwrap();
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            before,
            "沒有多出新檔案"
        );
    }

    #[test]
    fn dropped_files_are_ignored_while_a_dialog_is_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "aaa").unwrap();
        let mut app = App::new(None, Settings::default());
        app.modal = Some(Pending::new(
            modal::Spec::new("t", "m").button("好", modal::Answer::Yes),
            Then::External,
        ));
        app.open_dropped(vec![a], &egui::Context::default());
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.doc.text(), "", "對話框還沒回答，不開檔");
    }

    #[test]
    fn switching_tabs_keeps_edits_and_clears_search_state() {
        let mut app = app_with("cat dog cat");
        app.find.query = "cat".to_owned();
        app.find_step(false);
        assert!(app.find.current.is_some());
        app.doc.buffer.insert(0, "x");
        app.doc.sync();
        app.new_document();
        assert!(app.find.current.is_none(), "搜尋結果屬於原本的分頁");
        assert_eq!(app.doc.text(), "");
        app.switch_tab(0);
        assert_eq!(app.doc.text(), "xcat dog cat");
        assert!(app.doc.dirty, "未儲存狀態跟著分頁");
        assert_eq!(app.tabs.dirty_tabs(&app.doc), vec![0]);
    }

    fn later(path: &std::path::Path) {
        let t = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn external_change_reloads_a_clean_document_and_keeps_the_caret() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "hello world").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&p);
        app.editor.set_caret(&mut app.doc.buffer, 5, false);
        std::fs::write(&p, "hello brave new world").unwrap();
        later(&p);
        app.handle_external_change(|_| panic!("沒有未儲存的修改，不該詢問"));
        assert_eq!(app.doc.text(), "hello brave new world");
        assert!(!app.doc.dirty);
        assert_eq!(app.editor.sel.head, 5);
        // 已經是最新版：再檢查一次什麼都不做
        app.handle_external_change(|_| panic!("不該詢問"));
    }

    #[test]
    fn external_change_with_unsaved_edits_asks_and_remembers_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "disk v1").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&p);
        app.doc.buffer.insert(0, "mine ");
        app.doc.sync();
        std::fs::write(&p, "disk v2").unwrap();
        later(&p);
        let mut asked = 0;
        app.handle_external_change(|_| {
            asked += 1;
            false
        });
        assert_eq!(asked, 1);
        assert_eq!(app.doc.text(), "mine disk v1", "選擇保留就不動編輯器的內容");
        assert!(app.doc.dirty);
        app.handle_external_change(|_| panic!("同一個版本不要一直問"));
        // 之後又變更一次，這次選擇重新載入
        std::fs::write(&p, "disk v3").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(10))
            .unwrap();
        app.handle_external_change(|_| true);
        assert_eq!(app.doc.text(), "disk v3");
        assert!(!app.doc.dirty);
    }

    #[test]
    fn background_tabs_in_every_pane_follow_external_changes_and_deletions() {
        use crate::document::DiskState;
        let dir = tempfile::tempdir().unwrap();
        let [a, b, c] = ["a.txt", "b.txt", "c.txt"].map(|n| {
            let p = dir.path().join(n);
            std::fs::write(&p, format!("{n} v1")).unwrap();
            p
        });
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        app.open_path(&b);
        app.open_path(&c); // 作用中是 c；a、b 是同一個窗格的背景分頁
        // 把 a 搬到新窗格，讓「其他窗格」也有一個背景分頁
        let focus = app.layout.focus;
        app.move_tab(focus, 0, pane_ops::Target::Split(focus, panes::Side::Right));
        let other = *app.layout.others.keys().next().expect("應該有另一個窗格");
        app.focus_pane(other);
        app.focus_pane(focus);
        let text_of = |app: &mut App, name: &str| -> Option<(String, DiskState)> {
            let mut found = None;
            let sets = std::iter::once(&mut app.tabs).chain(app.layout.others.values_mut());
            for (n, set) in sets.enumerate() {
                for tab in set.background_mut(n == 0) {
                    if tab.doc.name() == name {
                        found = Some((tab.doc.text().to_owned(), tab.doc.disk_state));
                    }
                }
            }
            found
        };
        let bump = |p: &std::path::Path, text: &str, secs: u64| {
            std::fs::write(p, text).unwrap();
            let t = std::time::SystemTime::now() + std::time::Duration::from_secs(secs);
            std::fs::File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        };
        // 乾淨的背景分頁：自動重新載入（兩個窗格都要）
        bump(&a, "a.txt v2", 5);
        bump(&b, "b.txt v2", 5);
        app.check_background_docs();
        assert_eq!(
            text_of(&mut app, "a.txt").unwrap().0,
            "a.txt v2",
            "其他窗格的背景分頁"
        );
        assert_eq!(
            text_of(&mut app, "b.txt").unwrap().0,
            "b.txt v2",
            "同窗格的背景分頁"
        );
        // 有未儲存修改的背景分頁：不動內容，只標記，而且只提醒一次
        {
            let tab = app
                .layout
                .others
                .values_mut()
                .flat_map(|s| s.background_mut(false))
                .find(|t| t.doc.name() == "a.txt")
                .unwrap();
            tab.doc.buffer.insert(0, "mine ");
            tab.doc.sync();
        }
        let logs_before = app.log.len();
        bump(&a, "a.txt v3", 10);
        app.check_background_docs();
        app.check_background_docs();
        let (text, state) = text_of(&mut app, "a.txt").unwrap();
        assert_eq!(text, "mine a.txt v2");
        assert_eq!(state, DiskState::Stale);
        assert_eq!(app.log.len(), logs_before + 1, "只提醒一次");
        // 被刪除：標記，內容還在
        std::fs::remove_file(&b).unwrap();
        app.check_background_docs();
        assert_eq!(
            text_of(&mut app, "b.txt").unwrap(),
            ("b.txt v2".to_owned(), DiskState::Missing)
        );
        // 作用中的分頁被刪除也要標記
        std::fs::remove_file(&c).unwrap();
        app.check_external_changes();
        assert_eq!(app.doc.disk_state, DiskState::Missing);
        // 標籤上看得到
        let id = app.layout.focus;
        let active = app.tabs.active();
        assert!(app.pane_tab_text(id, active).contains(t(" （已刪除）")));
    }

    #[test]
    fn terminals_are_tabs_that_open_in_their_own_pane_and_can_join_any_tab_bar() {
        let mut app = App::new(None, Settings::default());
        app.new_terminal();
        assert_eq!(app.layout.pane_count(), 2, "新終端機在自己的窗格");
        assert!(app.doc.terminal.is_some(), "焦點在新的終端機分頁");
        assert_eq!(app.doc.name(), "終端機 1");
        let term_pane = app.layout.focus;
        let editor_pane = app.layout.root.leaves()[0];
        assert_ne!(term_pane, editor_pane);
        assert_eq!(app.terminal_tabs(), vec![(term_pane, 0)]);
        // 終端機分頁不是「空白文件」：開檔案不會把它吃掉
        assert!(!app.is_pristine());
        // 把終端機分頁拖進編輯窗格的標籤列：兩個分頁在同一個窗格，終端機窗格消失
        app.move_tab(term_pane, 0, Target::Into(editor_pane));
        assert_eq!(app.layout.pane_count(), 1);
        assert_eq!(app.tabs.len(), 2);
        assert!(app.doc.terminal.is_some(), "搬過去之後它是作用中的分頁");
        // 切回文字分頁、再切回終端機：shell 還活著（同一個 TerminalPane）
        app.switch_tab(0);
        assert!(app.doc.terminal.is_none());
        app.switch_tab(1);
        assert_eq!(app.doc.terminal.as_ref().map(|t| t.number()), Some(1));
        // 再開一個：編號 2，在新窗格；兩個終端機各自獨立
        app.new_terminal();
        assert_eq!(app.doc.name(), "終端機 2");
        assert_eq!(app.terminal_tabs().len(), 2);
        // 拖到側邊：切成新窗格，關掉終端機分頁就結束那個 shell
        let focus = app.layout.focus;
        app.move_tab(focus, 0, Target::Split(editor_pane, Side::Right));
        assert!(app.layout.pane_count() >= 2);
        // 工作階段裡只有文字文件，沒有終端機
        assert_eq!(app.session_all().file_count(), 0);
        // 關掉兩個終端機分頁
        for _ in 0..4 {
            if let Some((pane, i)) = app.terminal_tabs().first().copied() {
                app.focus_pane(pane);
                app.switch_tab(i);
                app.close_tab(i);
            }
        }
        assert!(app.terminal_tabs().is_empty());
    }
    #[test]
    fn remote_send_reaches_any_terminal_and_is_labelled_only_when_sent_with_from() {
        use crate::cli::SendItem::Text;
        let mut app = App::new(None, Settings::default());
        app.new_terminal();
        app.doc.terminal.as_mut().unwrap().set_custom_name("伺服器");
        app.new_terminal();
        app.doc.terminal.as_mut().unwrap().set_custom_name("審查");
        let request = |terminal: Option<&str>, list: bool, from: Option<u64>| {
            let (reply, _rx) = std::sync::mpsc::channel();
            single_instance::SendRequest {
                terminal: terminal.map(str::to_owned),
                terminal_id: None,
                items: vec![Text("hi".into())],
                paste: false,
                delay_ms: None,
                new_terminal: None,
                from_uid: from,
                lookup: false,
                list,
                remote: Some("機器B@192.168.1.5".to_owned()),
                reply,
            }
        };
        let pending = |app: &mut App, name: &str| -> String {
            app.all_terminals_mut()
                .into_iter()
                .find(|t| t.name() == name)
                .unwrap()
                .pending_text()
        };
        let uid_of = |app: &mut App, name: &str| -> u64 {
            app.all_terminals_mut()
                .into_iter()
                .find(|t| t.name() == name)
                .map(|t| t.uid())
                .unwrap()
        };
        // 區網訊息開著時，所有終端機都看得到、送得進去（不用逐一允許）
        let uid = uid_of(&mut app, "審查");
        // 沒用 --from：和本機互傳一樣，原樣送進去，不加前綴（可以直接當指令送給 shell）
        assert_eq!(app.handle_send(&request(Some("審查"), false, None)), Ok(String::new()));
        assert_eq!(pending(&mut app, "審查"), "hi", "沒用 --from 就沒有前綴");
        // 用了 --from：標出來源（機器與位址、寄件端的終端機編號）與收件者
        let before = pending(&mut app, "審查");
        assert_eq!(app.handle_send(&request(Some("審查"), false, Some(3))), Ok(String::new()));
        assert_eq!(
            pending(&mut app, "審查")[before.len()..],
            format!("[from 機器B@192.168.1.5 #3 to 審查 #{uid}] hi"),
            "要標出來源（含寄件端的終端機編號）與收件者"
        );
        assert_eq!(pending(&mut app, "伺服器"), "", "沒指定的不會收到");
        let err = app.handle_send(&request(Some("不存在"), false, None)).unwrap_err();
        assert!(err.contains("找不到") && err.contains("審查") && err.contains("伺服器"), "{err}");
        // 有好幾個終端機又沒指定名稱：要求指定
        assert!(app.handle_send(&request(None, false, None)).unwrap_err().contains("-t"));
        // list 列出所有終端機
        let list = app.handle_send(&request(None, true, None)).unwrap();
        assert!(list.contains("審查") && list.contains("伺服器"), "{list}");
    }

    /// 管理員終端機不收外面送來的東西：不然一般權限的程式就能以系統管理員身分執行指令。
    #[test]
    fn nothing_can_be_sent_into_an_administrator_terminal() {
        use crate::cli::SendItem::{Key, Text};
        let mut app = App::new(None, Settings::default());
        app.new_terminal();
        app.doc.terminal.as_mut().unwrap().set_custom_name("一般");
        let normal = app.doc.terminal.as_ref().unwrap().uid();
        app.new_terminal();
        let admin = app.doc.terminal.as_mut().unwrap();
        admin.set_custom_name("管理員");
        admin.set_elevated();
        let admin = admin.uid();
        let request = |name: Option<&str>, id: Option<u64>, from: Option<u64>, remote: bool| {
            let (reply, _rx) = std::sync::mpsc::channel();
            single_instance::SendRequest {
                terminal: name.map(str::to_owned),
                terminal_id: id,
                items: vec![Text("whoami".into()), Key("Enter".into())],
                paste: false,
                delay_ms: None,
                new_terminal: None,
                from_uid: from,
                lookup: false,
                list: false,
                remote: remote.then(|| "機器B@192.168.1.5".to_owned()),
                reply,
            }
        };
        let pending = |app: &mut App, uid: u64| -> String {
            app.all_terminals_mut()
                .into_iter()
                .find(|t| t.uid() == uid)
                .unwrap()
                .pending_text()
        };
        // 用名稱、用編號、沒指定（作用中的就是它）、帶寄件人，以及區網的另一台機器
        for r in [
            request(Some("管理員"), None, None, false),
            request(None, Some(admin), None, false),
            request(None, None, None, false),
            request(None, Some(admin), Some(normal), false),
            request(Some("管理員"), None, None, true),
            request(None, Some(admin), Some(3), true),
        ] {
            let err = app.handle_send(&r).unwrap_err();
            assert!(err.contains("系統管理員"), "{err}");
        }
        assert_eq!(pending(&mut app, admin), "", "一個字都不能進去");
        // 其他終端機照常；從管理員終端機送出去也可以
        assert!(app.handle_send(&request(Some("一般"), None, None, false)).is_ok());
        assert!(app.handle_send(&request(Some("一般"), None, Some(admin), false)).is_ok());
        assert!(pending(&mut app, normal).starts_with("whoami\r"));
    }

    /// 沒人用的埠（先綁一個臨時埠再放掉）：平行跑的測試之間不會搶到同一個。
    fn free_test_port() -> u16 {
        std::net::TcpListener::bind(("0.0.0.0", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn a_port_in_use_does_not_turn_the_shared_setting_off_and_the_reason_is_kept_until_retry_works() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        app.lan_book_path = Some(dir.path().join("lan_machines.conf"));
        let ctx = egui::Context::default();
        // 另一個視窗（這裡用一個普通的 socket 代替）佔著埠
        let blocker = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        app.settings.lan_port = blocker.local_addr().unwrap().port();
        let before = app.log.len();
        app.handle(Action::SetLanEnabled(true), &ctx);
        assert!(app.settings.lan_enabled, "設定不能因為這個視窗開不起來就被關掉");
        assert!(app.lan_server.is_none() && app.lan_state.is_none());
        let error = app.lan_error.clone().expect("要記下原因，設定面板才顯示得出來");
        assert!(error.contains(&app.settings.lan_port.to_string()) && error.contains("使用"), "{error}");
        assert!(app.log.len() > before, "輸出面板也要有警告");
        // 還是占著：再試一次還是同樣的狀態
        app.handle(Action::LanRetry, &ctx);
        assert!(app.settings.lan_enabled && app.lan_server.is_none() && app.lan_error.is_some());
        // 占用的那個關了：重試成功，原因清掉
        drop(blocker);
        app.handle(Action::LanRetry, &ctx);
        assert!(app.lan_server.is_some() && app.lan_error.is_none(), "{:?}", app.lan_error);
        // 關掉開關也清掉原因
        app.handle(Action::SetLanEnabled(false), &ctx);
        assert!(app.lan_error.is_none() && app.lan_server.is_none());
    }

    #[test]
    fn the_lan_page_draws_while_the_port_is_taken_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(None, Settings::default());
        app.lan_book_path = Some(dir.path().join("lan_machines.conf"));
        let ctx = egui::Context::default();
        let blocker = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        app.settings.lan_port = blocker.local_addr().unwrap().port();
        app.handle(Action::SetLanEnabled(true), &ctx);
        assert!(app.lan_error.is_some() && app.lan_state.is_none());
        let height = settings_panel_height(&app, &egui::Context::default(), LAN_TAB);
        assert!(height > 150.0 && height < 700.0, "{height}");
    }

    #[test]
    fn the_lan_switch_pairing_and_the_machine_list_work_through_actions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lan_machines.conf");
        let mut app = App::new(None, Settings::default());
        app.lan_book_path = Some(path.clone()); // 不碰真正的通訊錄
        let ctx = egui::Context::default();
        app.settings.lan_port = free_test_port();
        app.settings.lan_name = "測試機".to_owned();
        app.handle(Action::SetLanEnabled(true), &ctx);
        assert!(app.settings.lan_enabled && app.lan_server.is_some() && app.lan_state.is_some());
        let state = app.lan_state.clone().unwrap();
        assert_eq!(*state.name.lock().unwrap(), "測試機");
        let id = lan_machines::Book::load_from(&path).self_id;
        assert_eq!(id.len(), 16, "第一次開啟要產生這台的識別碼並存起來");
        // 改名會更新給對方看的名稱，不合格的名稱先不存
        app.handle(Action::SetLanName("辦公室".to_owned()), &ctx);
        assert_eq!(*state.name.lock().unwrap(), "辦公室");
        app.handle(Action::SetLanName("a\tb".to_owned()), &ctx);
        assert_eq!(app.settings.lan_name, "辦公室");
        // 新增配對 / 取消
        assert!(state.offer.lock().unwrap().is_none());
        app.handle(Action::LanNewPairing, &ctx);
        assert!(state.offer.lock().unwrap().is_some());
        app.handle(Action::LanCancelPairing, &ctx);
        assert!(state.offer.lock().unwrap().is_none());
        // 通訊錄：移除、改名
        let mut book = lan_machines::Book::load_from(&path);
        for (id, name) in [("m1", "mac"), ("m2", "pc")] {
            book.upsert(lan_machines::Machine { id: id.into(), name: name.into(), secret: "S1".into(), paired_at: 1 });
        }
        book.save_to(&path).unwrap();
        app.lan_reload_book();
        app.handle(Action::LanRenameMachine("m1".into(), "蘋果".into()), &ctx);
        assert_eq!(lan_machines::Book::load_from(&path).find_by_id("m1").unwrap().name, "蘋果");
        let before = app.log.len();
        app.handle(Action::LanRenameMachine("m1".into(), "pc".into()), &ctx); // 名稱衝突
        assert!(app.log.len() > before, "要顯示錯誤");
        assert_eq!(lan_machines::Book::load_from(&path).find_by_id("m1").unwrap().name, "蘋果");
        app.handle(Action::LanRemoveMachine("m2".into()), &ctx);
        let after = lan_machines::Book::load_from(&path);
        assert!(after.find_by_id("m2").is_none() && after.find_by_id("m1").is_some());
        assert_eq!(app.lan_book.machines.len(), 1, "畫面上的副本也要更新");
        assert_eq!(after.self_id, id, "識別碼不能被動到");
        // 改埠會重新監聽，關閉就停掉
        let old_port = app.lan_server.as_ref().unwrap().port();
        // 新的埠要向系統要一個空的：猜「舊埠 + 1」在別的程式剛好占用時會失敗（CI 上發生過）
        let new_port = loop {
            let p = free_test_port();
            if p != old_port {
                break p;
            }
        };
        app.handle(Action::SetLanPort(new_port), &ctx);
        assert_eq!(app.lan_server.as_ref().map(|s| s.port()), Some(new_port));
        app.handle(Action::SetLanEnabled(false), &ctx);
        assert!(!app.settings.lan_enabled && app.lan_server.is_none() && app.lan_rx.is_none() && app.lan_state.is_none());
    }

    #[test]
    fn send_goes_to_the_named_terminal_in_any_pane_without_changing_focus() {
        use crate::cli::SendItem::{Key, Text};
        let mut app = App::new(None, Settings::default());
        let editor_pane = app.layout.focus;
        app.new_terminal(); // 終端機 1
        app.doc.terminal.as_mut().unwrap().set_custom_name("伺服器");
        app.new_terminal(); // 終端機 2，在另一個窗格
        let focused_before = (app.layout.focus, app.tabs.active());
        let pending = |app: &mut App, name: &str| -> String {
            app.all_terminals_mut()
                .into_iter()
                .find(|t| t.name() == name)
                .unwrap()
                .pending_text()
        };
        // 名稱（不分大小寫）、預設名稱的編號：各送到自己那一個，焦點不動
        assert_eq!(
            app.send_to_terminal(
                Some("伺服器"),
                &[Text("cargo run".into()), Key("Enter".into())],
                false
            ),
            Ok(())
        );
        assert_eq!(
            app.send_to_terminal(Some("終端機 2"), &[Key("Ctrl+C".into())], false),
            Ok(())
        );
        assert_eq!(
            app.send_to_terminal(Some("2"), &[Text("x".into())], false),
            Ok(())
        );
        assert_eq!(pending(&mut app, "伺服器"), "cargo run\r");
        assert_eq!(pending(&mut app, "終端機 2"), "\u{3}x");
        assert_eq!(
            (app.layout.focus, app.tabs.active()),
            focused_before,
            "不改變焦點與顯示的分頁"
        );
        // 編號只對預設名稱有效：「伺服器」的編號 1 不能用
        assert!(
            app.send_to_terminal(Some("1"), &[Text("x".into())], false)
                .unwrap_err()
                .contains("找不到")
        );
        // 找不到：訊息列出現有的名稱
        let err = app
            .send_to_terminal(Some("不存在"), &[Text("x".into())], false)
            .unwrap_err();
        assert!(
            err.contains("不存在") && err.contains("伺服器") && err.contains("終端機 2"),
            "{err}"
        );
        // 沒指定名稱：作用中的分頁是終端機就用它；焦點在編輯區、又有好幾個終端機就要求指定
        assert_eq!(
            app.send_to_terminal(None, &[Text("y".into())], false),
            Ok(())
        );
        assert_eq!(pending(&mut app, "終端機 2"), "\u{3}xy");
        app.focus_pane(editor_pane);
        assert!(app.doc.terminal.is_none());
        assert!(
            app.send_to_terminal(None, &[Text("z".into())], false)
                .unwrap_err()
                .contains("-t")
        );
        // 壞的按鍵不會送出任何東西
        assert!(
            app.send_to_terminal(
                Some("伺服器"),
                &[Text("w".into()), Key("Nonsense".into())],
                false
            )
            .is_err()
        );
        assert_eq!(pending(&mut app, "伺服器"), "cargo run\r");
    }

    #[test]
    fn double_clicking_a_terminal_tab_renames_it_and_an_empty_name_restores_the_default() {
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.new_terminal();
        assert_eq!(app.doc.name(), "終端機 1");
        app.start_rename_tab(app.tabs.active(), &egui::Context::default());
        assert!(
            matches!(
                app.modal.as_ref().map(|m| &m.then),
                Some(&Then::RenameTerminal)
            ),
            "要問新名字，不是另存新檔"
        );
        app.modal = None;
        app.resolve_modal(
            Then::RenameTerminal,
            modal::Answer::Yes,
            Some("  伺服器  ".into()),
            &ctx,
        );
        assert_eq!(app.doc.name(), "伺服器", "前後空白去掉");
        assert_eq!(
            app.pane_tab_text(app.layout.focus, app.tabs.active()),
            "伺服器"
        );
        app.resolve_modal(
            Then::RenameTerminal,
            modal::Answer::Cancel,
            Some("別的".into()),
            &ctx,
        );
        assert_eq!(app.doc.name(), "伺服器", "取消不改");
        app.resolve_modal(
            Then::RenameTerminal,
            modal::Answer::Yes,
            Some("   ".into()),
            &ctx,
        );
        assert_eq!(app.doc.name(), "終端機 1", "留空改回預設");
        // 取了名字之後，新的終端機仍然拿到最小的空號（編號和名字無關）
        app.resolve_modal(
            Then::RenameTerminal,
            modal::Answer::Yes,
            Some("終端機 1".into()),
            &ctx,
        );
        app.new_terminal();
        assert_eq!(app.doc.name(), "終端機 2");
    }

    #[test]
    fn terminal_tabs_are_remembered_with_their_names_and_positions_and_come_back_as_new_shells() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&a, "aaa").unwrap();
        std::fs::write(&b, "bbb").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        app.open_path(&b);
        let editor_pane = app.layout.focus;
        // 兩個終端機：「終端機 1」，和一個自己取名的「伺服器」，都拖進編輯窗格；位置是 a、終端機 1、b、伺服器
        app.new_terminal();
        app.new_terminal();
        let ctx = egui::Context::default();
        app.resolve_modal(
            Then::RenameTerminal,
            modal::Answer::Yes,
            Some("伺服器".into()),
            &ctx,
        );
        let second = app.layout.focus;
        app.move_tab(second, 0, Target::Into(editor_pane));
        let first = app
            .terminal_tabs()
            .into_iter()
            .find(|(p, _)| *p != editor_pane)
            .expect("還有另一個終端機");
        app.move_tab(first.0, first.1, Target::Into(editor_pane));
        let names: Vec<String> = (0..app.tabs.len())
            .map(|i| app.pane_label(editor_pane, i).0)
            .collect();
        assert_eq!(app.tabs.len(), 4, "{names:?}");

        let saved = session::Session::parse(&app.session_all().to_text());
        assert_eq!(saved.panes.len(), 1);
        assert_eq!(saved.panes[0].files.len(), 2);
        assert_eq!(saved.panes[0].terminals.len(), 2);
        // 每個終端機記下它的資料夾（這裡是開它時的檔案所在資料夾），重開後從那裡開始
        assert!(
            saved.panes[0]
                .terminals
                .iter()
                .all(|t| t.dir.as_deref() == Some(dir.path())),
            "{:?}",
            saved.panes[0].terminals
        );

        // 重新執行：同樣的檔案與終端機分頁、同樣的名字與順序，每個終端機是新開的 shell
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&saved);
        assert_eq!(fresh.tabs.len(), 4);
        let order = |app: &App| -> Vec<String> {
            let pane = app.layout.focus;
            (0..app.tabs.len())
                .map(|i| app.pane_label(pane, i).0)
                .collect()
        };
        assert_eq!(order(&fresh), order(&app));
        assert_eq!(fresh.terminal_tabs().len(), 2);
        assert_eq!(fresh.tabs.active(), app.tabs.active(), "作用中的分頁也一樣");
        // 存檔再讀回來是同一份（還原沒有改變記錄的內容）
        assert_eq!(
            session::Session::parse(&fresh.session_all().to_text()),
            saved
        );
    }

    #[cfg(windows)]
    #[test]
    fn administrator_terminals_are_neither_recorded_nor_restored() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "aaa").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        app.new_terminal(); // 終端機 1：一般權限
        app.new_terminal_elevated(None); // 終端機 2：管理員
        let tabs = app.terminal_tabs();
        assert_eq!(tabs.len(), 2);
        assert!(
            tabs.iter().any(|&(p, i)| app.pane_tab_terminal_elevated(p, i)),
            "其中一個是管理員終端機"
        );
        let text = app.session_all().to_text();
        let saved = session::Session::parse(&text);
        let recorded: Vec<_> = saved.panes.iter().flat_map(|p| &p.terminals).collect();
        assert_eq!(recorded.len(), 1, "只記一般權限的終端機：{text}");
        assert_eq!(recorded[0].number, 1, "記下來的是「終端機 1」：{text}");

        // 重新執行：只回來一般的那個，而且沒有任何一個是管理員
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&saved);
        let back = fresh.terminal_tabs();
        assert_eq!(back.len(), 1);
        assert!(
            back.iter().all(|&(p, i)| !fresh.pane_tab_terminal_elevated(p, i)),
            "不會以管理員身分回來"
        );

        // 只有管理員終端機的工作階段：什麼終端機都不記
        let mut only = App::new(None, Settings::default());
        only.new_terminal_elevated(None);
        assert_eq!(only.terminal_tabs().len(), 1);
        let saved = session::Session::parse(&only.session_all().to_text());
        assert!(
            saved.panes.iter().all(|p| p.terminals.is_empty()),
            "{saved:?}"
        );
    }

    #[test]
    fn a_pane_with_only_a_terminal_comes_back_and_a_missing_file_does_not_block_the_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "aaa").unwrap();
        let mut app = App::new(None, Settings::default());
        app.open_path(&a);
        app.new_terminal();
        assert_eq!(app.layout.pane_count(), 2);
        let saved = session::Session::parse(&app.session_all().to_text());
        // 檔案被刪掉之後：終端機窗格還是會回來
        std::fs::remove_file(&a).unwrap();
        let mut fresh = App::new(None, Settings::default());
        fresh.restore_from(&saved);
        assert_eq!(fresh.terminal_tabs().len(), 1, "終端機還原了");
        assert_eq!(fresh.doc.name(), "終端機 1");
    }

    #[test]
    fn a_preview_link_to_a_local_file_opens_it_in_a_new_tab_and_a_missing_one_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.md"), dir.path().join("b.md"));
        std::fs::write(&a, "[b](b.md)").unwrap();
        std::fs::write(&b, "# bee").unwrap();
        let mut app = App::new(None, Settings::default());
        let ctx = egui::Context::default();
        app.open_path(&a);
        assert_eq!(app.tabs.len(), 1);
        app.handle(Action::OpenLocalFile(b.clone()), &ctx);
        assert_eq!(app.tabs.len(), 2, "新分頁");
        assert_eq!(app.doc.name(), "b.md");
        // 再點一次：不重複開，切到它
        app.switch_tab(0);
        app.handle(Action::OpenLocalFile(b.clone()), &ctx);
        assert_eq!((app.tabs.len(), app.doc.name().as_str()), (2, "b.md"));
        // 不存在：不開分頁，輸出面板有警告
        let logs = app.log.len();
        app.handle(Action::OpenLocalFile(dir.path().join("missing.md")), &ctx);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.log.len(), logs + 1);
    }

    #[test]
    fn closing_a_clean_tab_removes_it() {
        let mut app = app_with("one");
        app.new_document();
        app.doc.buffer.insert(0, "two");
        app.doc.mark_synced();
        assert_eq!(app.tabs.len(), 2);
        app.close_tab(1);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.doc.text(), "one");
    }
}
/// 命令列模式（說明、版本、錯誤訊息）輸出文字。Windows 的正式版是視窗程式，沒有主控台：
/// 先接上啟動它的終端機；標準輸出被導向（檔案、管線）時照舊寫到那裡。
fn cli_print(to_stderr: bool, text: &str) {
    use std::io::Write;
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        };
        // SAFETY: 單純的系統呼叫，沒有指標參數
        let redirected = unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
            let handle = GetStdHandle(if to_stderr {
                STD_ERROR_HANDLE
            } else {
                STD_OUTPUT_HANDLE
            });
            !handle.is_null() && handle as isize != -1
        };
        if !redirected
            && let Ok(mut console) = std::fs::OpenOptions::new().write(true).open("CONOUT$")
        {
            let _ = console.write_all(text.as_bytes());
            return;
        }
    }
    if to_stderr {
        let _ = std::io::stderr().write_all(text.as_bytes());
    } else {
        let _ = std::io::stdout().write_all(text.as_bytes());
    }
}

/// 繪圖設定。
///
/// Windows 使用 DX12 + DirectComposition；本機對照實驗中 Hwnd 會抖、Visual 不會。
/// 使用官方 wgpu，不回移 RESTART 修正。保留 AutoNoVsync／最多一幀。
/// `WGPU_BACKEND`、`WGPU_DX12_PRESENTATION_SYSTEM` 仍可覆寫預設值。
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut options = eframe::egui_wgpu::WgpuConfiguration::default();
    options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    options.surface.desired_maximum_frame_latency = Some(1);
    #[cfg(windows)]
    {
        let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        if std::env::var_os("WGPU_BACKEND").is_none() {
            setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        }
        if std::env::var_os("WGPU_DX12_PRESENTATION_SYSTEM").is_none() {
            setup.instance_descriptor.backend_options.dx12.presentation_system =
                eframe::wgpu::Dx12SwapchainKind::DxgiFromVisual;
        }
        options.wgpu_setup = eframe::egui_wgpu::WgpuSetup::CreateNew(setup);
    }
    options
}

fn main() -> eframe::Result {
    // 共用模組的介面字串也走 FEditor 的翻譯表
    egui_kit_tr::set_translator(feditor_core::i18n::t);
    egui_kit_markdown::set_host(egui_kit_markdown::Host {
        syntax_colors: theme::syntax_colors,
        button: |ui, button, tip| {
            let icon = match button {
                egui_kit_markdown::Button::Copy => icons::Icon::Copy,
                egui_kit_markdown::Button::Save => icons::Icon::Download,
            };
            icons::small_button(ui, icon, tip, true)
        },
        load_font: |name| fonts::load_family(name).map(|font| font.bytes),
        default_font_name: fonts::default_monospace_name,
        cjk_font: fonts::diagram_cjk_font,
        can_read: |_| true,
        open_url: |ctx, url| ctx.open_url(egui::OpenUrl::new_tab(url)),
    });
    // 管理員終端機的 helper：由 FEditor 用 UAC 啟動，不開視窗，也不走一般的命令列解析
    #[cfg(windows)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == elevated_host::FLAG)
    {
        std::process::exit(elevated_host::run(std::env::args_os().skip(2)));
    }
    // 系統要把主控台程式交給預設終端機、而 FEditor 沒在執行：COM 把我們開起來。照一般啟動開視窗，參數不是給我們的
    #[cfg(windows)]
    let for_handoff = std::env::args_os().nth(1).is_some_and(|a| a == handoff::FLAG);
    #[cfg(not(windows))]
    let for_handoff = false;
    if for_handoff {
        // COM 啟動的程式從 system32 開始；之後開的終端機不該跟著在那裡
        if let Some(home) = std::env::var_os("USERPROFILE") {
            let _ = std::env::set_current_dir(home);
        }
    }
    let own_args = std::env::args_os().skip(if for_handoff { usize::MAX } else { 1 });
    let own_args = cli::implied_args(std::env::args_os().next().as_deref())
        .into_iter()
        .chain(own_args);
    let mut args = match cli::parse(own_args) {
        Ok(a) => a,
        Err(e) => {
            // terminal 子命令的錯誤：不用把整份說明都印出來，指到 terminal 的說明就好
            let hint = if e.starts_with("terminal") {
                "用 feditor terminal --help 查看用法（某個子命令的說明：feditor terminal send --help）\n"
            } else if e.starts_with("skill") {
                cli::SKILL_USAGE
            } else if e.starts_with("uninstall") {
                cli::UNINSTALL_USAGE
            } else if e.starts_with("install") {
                cli::INSTALL_USAGE
            } else {
                cli::USAGE
            };
            cli_print(true, &format!("feditor: {e}\n\n{hint}"));
            std::process::exit(2);
        }
    };
    // `feditor terminal send --help` 之類：印出那個子命令的說明
    if let Some(text) = args.help_for {
        cli_print(false, text);
        return Ok(());
    }
    // `--instance`（或舊的 `--port`）：在做任何和別的 FEditor 溝通的事之前先決定執行個體名稱（之後開的終端機也會帶著它）
    if let Some(name) = &args.instance {
        single_instance::set_instance(name);
    } else if let Some(port) = args.port {
        single_instance::set_instance(&single_instance::instance_for_port(port));
    }
    if args.help {
        cli_print(false, cli::USAGE);
        return Ok(());
    }
    if args.version {
        cli_print(false, &format!("feditor {}\n", env!("CARGO_PKG_VERSION")));
        return Ok(());
    }
    // `feditor skill list|show`：列出或印出內建的 Agent skill，給助理讀（和這個版本相符）
    if let Some(cmd) = &args.skill {
        match agent_skill::cli_text(cmd) {
            Ok(text) => cli_print(false, &text),
            Err(e) => {
                cli_print(true, &format!("feditor: {e}\n"));
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // `feditor install 種類 檔案`：讀檔、交給執行中的 FEditor，等使用者在視窗裡確認，結果印出來就結束
    if let Some(cmd) = &args.install {
        let result = (|| -> Result<String, String> {
            let meta = std::fs::metadata(&cmd.file)
                .map_err(|e| format!("{}: {e}", cmd.file.display()))?;
            if !meta.is_file() {
                return Err(format!("{} 不是檔案", cmd.file.display()));
            }
            if meta.len() > ext_install::MAX_BYTES as u64 {
                return Err(format!(
                    "{} 太大了（上限 {} KB）",
                    cmd.file.display(),
                    ext_install::MAX_BYTES / 1024
                ));
            }
            let content = std::fs::read_to_string(&cmd.file)
                .map_err(|_| format!("{} 不是 UTF-8 文字檔", cmd.file.display()))?;
            let name = cmd
                .name
                .clone()
                .or_else(|| cmd.file.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .unwrap_or_default();
            single_instance::install(cmd.kind, &name, &content)
        })();
        match result {
            Ok(info) => cli_print(false, &format!("{info}\n")),
            Err(e) => {
                cli_print(true, &format!("feditor: {e}\n"));
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // `feditor uninstall 種類 名稱`：請執行中的 FEditor 在視窗裡讓使用者確認後移除，結果印出來就結束
    if let Some(cmd) = &args.uninstall {
        match single_instance::uninstall(cmd.kind, &cmd.name) {
            Ok(info) => cli_print(false, &format!("{info}\n")),
            Err(e) => {
                cli_print(true, &format!("feditor: {e}\n"));
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // `feditor pair 位址 --code 配對碼`：和區網上另一台機器配對，結果印出來就結束
    if let Some(cmd) = &args.pair {
        let settings = Settings::load();
        let my_name = if settings.lan_name.is_empty() {
            lan::default_machine_name()
        } else {
            settings.lan_name.clone()
        };
        match lan::pair(&cmd.host, &cmd.code, cmd.name.as_deref(), &my_name) {
            Ok(machine) => cli_print(
                false,
                &format!("已和「{}」配對（識別碼 {}）\n", machine.name, machine.id),
            ),
            Err(e) => {
                cli_print(true, &format!("feditor pair: {e}\n"));
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // `feditor machines …`：列出、移除、改名配對過的機器（直接讀寫通訊錄檔案，FEditor 開著也可以）
    if let Some(cmd) = &args.machines {
        let Some(path) = lan_machines::Book::default_path() else {
            cli_print(true, "feditor machines: 找不到使用者設定目錄\n");
            std::process::exit(1);
        };
        let mut book = lan_machines::Book::load_from(&path);
        let result = match cmd {
            cli::MachinesCmd::List => {
                for m in &book.machines {
                    cli_print(false, &format!("{}\t{}\t{}\n", m.name, m.id, m.paired_at));
                }
                Ok(())
            }
            cli::MachinesCmd::Remove(name) => {
                if book.remove(name) {
                    book.save_to(&path)
                } else {
                    Err(format!("沒有配對過叫「{name}」的機器"))
                }
            }
            cli::MachinesCmd::Rename(old, new) => book.rename(old, new).and_then(|()| book.save_to(&path)),
        };
        if let Err(e) = result {
            cli_print(true, &format!("feditor machines: {e}\n"));
            std::process::exit(1);
        }
        return Ok(());
    }
    // `feditor terminal …`：把要求（送文字按鍵、開新終端機、查名稱、列清單）交給執行中的 FEditor 就結束，不開視窗
    if let Some(mut send) = args.send {
        let what = if send.lookup {
            "terminal name"
        } else if send.list {
            "terminal list"
        } else if send.new_terminal.is_some() {
            "terminal new"
        } else {
            "terminal send"
        };
        let result = send
            .resolve_from(std::env::var(cli::FROM_ENV).ok().as_deref())
            .and_then(|()| {
                send.resolve_inputs(
                    || {
                        let mut text = Vec::new();
                        std::io::Read::read_to_end(&mut std::io::stdin(), &mut text)
                            .map_err(|e| format!("讀不到標準輸入：{e}"))?;
                        Ok(String::from_utf8_lossy(&text).into_owned())
                    },
                    |path| {
                        std::fs::read(path)
                            .map(|b| String::from_utf8_lossy(&b).into_owned())
                            .map_err(|e| format!("讀不到檔案 {path}：{e}"))
                    },
                )
            })
            .and_then(|()| match &args.host {
                // 區網上另一台機器（見 lan.rs）：要先配對過；這台自己開著區網訊息的話，把接收的埠告訴對方（來源前綴用）
                Some(host) => {
                    let settings = Settings::load();
                    let reply_port = settings.lan_enabled.then_some(settings.lan_port);
                    lan::send_remote(host, &send, reply_port)
                }
                None => single_instance::send(&send),
            });
        match result {
            // 開了新終端機、查名稱、列清單：印出結果（新終端機的名稱讓呼叫的人之後用 -t 指它）
            Ok(name) if !name.is_empty() => cli_print(false, &format!("{name}\n")),
            Ok(_) => {}
            Err(e) => {
                cli_print(true, &format!("feditor {what}: {e}\n"));
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    // macOS：Finder 的「打開方式」是送 Apple Event，要在事件迴圈開始之前就註冊好處理器
    #[cfg(target_os = "macos")]
    macos_open::install();

    if let Some(run) = &mut args.run
        && let Err(e) = run.resolve_cwd()
    {
        cli_print(true, &format!("feditor: {e}\n"));
        std::process::exit(1);
    }

    // 用命令列的路徑啟動：已經有 FEditor 在執行就交給它開，這個行程直接結束（見 single_instance）
    let paths: Vec<PathBuf> = args.targets.iter().map(|t| t.path.clone()).collect();
    let goto: Vec<cli::Target> = args
        .targets
        .iter()
        .filter(|t| t.line.is_some())
        .cloned()
        .collect();
    let claim = match &args.run {
        Some(run) => single_instance::claim_run(run, args.new_window),
        None => single_instance::claim(&args.targets, args.wait, args.new_window),
    };
    let listener = match claim {
        single_instance::Claim::Forwarded(code) => {
            // `--wait` 時結束碼要傳給呼叫的程式（例如 git）：0 是成功，非 0 是帶著沒存的修改關掉了
            if code != 0 {
                std::process::exit(code);
            }
            return Ok(());
        }
        single_instance::Claim::Primary(listener) => Some(listener),
        single_instance::Claim::Standalone => None,
    };

    let settings = Settings::load();
    feditor_core::i18n::apply(settings.language); // 之後產生的所有介面字串都用這個語言
    // macOS：icon-macos.png 自帶 Apple 範本的圓角方形底（見 ui/assets/make_macos_icon.py），
    // 邊距與 .icns 相同，所以執行時設定的圖示和未執行時一樣大。
    // 一定要指定圖示：eframe 沒指定時會換上內建的黑底預設圖示。
    #[cfg(target_os = "macos")]
    let icon_png: &[u8] = include_bytes!("../assets/icon-macos.png");
    #[cfg(not(target_os = "macos"))]
    let icon_png: &[u8] = include_bytes!("../assets/icon.png");
    let icon = eframe::icon_data::from_png_bytes(icon_png).expect("內建圖示損毀");
    let options = eframe::NativeOptions {
        // 最小寬度要放得下整條工具列（左邊的功能鈕加上右邊的設定與視窗按鈕），否則左右兩段會疊在一起
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_app_id("feditor") // Linux：對應 .desktop 的 StartupWMClass，工作列才找得到圖示
            .with_decorations(!window_chrome::CUSTOM)
            .with_transparent(window_chrome::ROUNDED) // 圓角外面要看得到後面的視窗
            .with_fullsize_content_view(window_chrome::MAC)
            .with_titlebar_shown(!window_chrome::MAC)
            .with_title_shown(!window_chrome::MAC)
            .with_min_inner_size([window_chrome::MIN_WINDOW_WIDTH, 300.0]),
        wgpu_options: wgpu_options(),
        ..Default::default()
    };
    eframe::run_native(
        "FEditor",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            if std::env::var_os("FEDITOR_RENDER_DIAGNOSTICS").is_some()
                && let Some(state) = &cc.wgpu_render_state
            {
                cli_print(true, &format!(
                    "FEditor rendering: adapter={:?}; dx12_presentation={}\n",
                    state.adapter.get_info(),
                    std::env::var("WGPU_DX12_PRESENTATION_SYSTEM").unwrap_or_else(|_| "Visual".into()),
                ));
            }
            install_fonts(&cc.egui_ctx, &settings);
            egui_extras::install_image_loaders(&cc.egui_ctx); // 預覽 SVG 與 Markdown 圖片用
            svg_text::install(&cc.egui_ctx); // SVG 裡的文字，要在上一行之後
            // Linux：winit 查不到系統配色，自己問桌面環境，「跟隨系統」才會對
            #[cfg(target_os = "linux")]
            system_theme::start(&cc.egui_ctx);
            cc.egui_ctx.set_theme(settings.theme);
            // 關掉 egui 內建的「Ctrl ＋／－ 縮放整個介面」：我們的 Ctrl ＋／－ 是調整編輯區字級
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            apply_font_size(&cc.egui_ctx, settings.font_size);
            // 命令列參數都視為要開啟的路徑（檔案直接開；資料夾顯示選檔交談窗）：右鍵選單選了好幾個檔案時一起帶進來
            let initial = None;
            let restore = paths.is_empty();
            // 先載入自訂語言，這樣還原的分頁一開始就有顏色
            let syntax_msgs = syntax::load_user_languages(syntax::syntax_dir().as_deref());
            let mut app = App::new(initial, settings);
            #[cfg(target_os = "macos")]
            {
                app.cli_paths = paths.clone();
            }
            app.startup_paths = paths;
            app.startup_goto = goto;
            app.pending_terminals.extend(args.run);
            app.project_rules_dir = project_rules::rules_dir();
            app.load_project_rules();
            // 只在真正啟動時檢查（測試也會建立 App，不能受這台機器上 skill 的狀態影響）
            app.check_outdated_skills();
            if let Some(listener) = listener {
                let ctx = cc.egui_ctx.clone();
                app.incoming = Some(single_instance::serve(listener, move || {
                    ctx.request_repaint()
                }));
            }
            #[cfg(target_os = "macos")]
            {
                let ctx = cc.egui_ctx.clone();
                macos_open::set_wake(move || ctx.request_repaint());
            }
            // 讓別的程式拖過來的文字也收得進來（winit 只收檔案）
            #[cfg(windows)]
            {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(handle) = cc.window_handle()
                    && let RawWindowHandle::Win32(h) = handle.as_raw()
                {
                    text_drop::install(h.hwnd.get(), cc.egui_ctx.clone());
                    // 自繪標題列：視窗邊緣縮放與最大化鈕的貼齊版面選單
                    win_frame::install(h.hwnd.get(), cc.egui_ctx.clone());
                }
            }
            // Wayland：視窗外圍的陰影
            #[cfg(target_os = "linux")]
            {
                use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
                if let (Ok(display), Ok(window)) = (cc.display_handle(), cc.window_handle())
                    && let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) =
                        (display.as_raw(), window.as_raw())
                {
                    window_shadow::start(display.display, window.surface);
                }
            }
            app.sync_shell_menu();
            app.sync_cli_command();
            app.sync_desktop_entry();
            app.sync_lan(&cc.egui_ctx);
            app.sync_file_assoc();
            app.default_terminal = default_terminal::is_default();
            if let Err(e) = default_terminal::refresh() {
                app.push(LogKind::Warn, e);
            }
            if let Err(e) = app.sync_handoffs(&cc.egui_ctx) {
                app.push(LogKind::Warn, e);
            }
            app.os_recent_enabled = true;
            app.sync_recent_os();
            for m in syntax_msgs {
                app.push(LogKind::Warn, m);
            }
            app.apply_schemes(&cc.egui_ctx); // 淺色、深色各套上自己選的配色
            // 不帶檔名啟動：把上次開著的檔案開回來。之後才開始記錄，免得還原到一半就覆蓋掉
            if restore {
                app.restore_session();
            }
            app.session_enabled = true;
            app.save_session();
            app.start_font_scan(cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
    )
}
