//! 終端機：一種特別的分頁。shell 與跳脫序列的處理在 `terminal.rs`，這裡負責畫面、輸入與 App 這一側的管理。
//!
//! 終端機分頁的內容放在 [`crate::document::Document::terminal`]：它和文字分頁一樣跟著 `Document` 搬來搬去，
//! 所以可以拖進任何窗格的標籤列、也可以拖到窗格側邊切成新窗格；分頁不在前景時，shell 照常在背景執行。
//! 鍵盤焦點用 egui 的焦點機制：點一下終端機畫面，它的元件拿到焦點，這一幀開頭把所有按鍵、文字、
//! 複製貼上事件從輸入裡取走、送給 shell，編輯區與全域快捷鍵就不會收到。

use std::sync::atomic::{AtomicU64, Ordering};

use alacritty_terminal::grid::{Dimensions, Grid, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use eframe::egui::{self, Color32};
use feditor_core::i18n::t;
use feditor_core::tf;

use crate::document::Document;
use crate::editor::model::EditorState;
use crate::panes::{PaneId, Side as PaneSide};
use crate::tabs::Tab;
use crate::terminal::{self, GridSize, Terminal};
use crate::terminal_text::{self, Glyph, Segment};
use crate::{App, LogKind};

/// 在編輯區與各個終端機之間切換焦點（沒有終端機就開一個）。不用 Ctrl+C／V／D 等 shell 要用的鍵。
pub const TOGGLE_TERMINAL: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Backtick);
/// 新增一個終端機。
pub const NEW_TERMINAL: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers {
        shift: true,
        ..egui::Modifiers::COMMAND
    },
    egui::Key::Backtick,
);

/// 每個終端機一個編號，畫面元件的 id 用它（分頁搬到別的窗格，焦點與 id 都不變）。
static NEXT_UID: AtomicU64 = AtomicU64::new(1);

/// 畫終端機時用到的設定（來自設定檔）。
pub struct TerminalOptions {
    pub font_size: f32,
    pub min_contrast: f32,
}

impl TerminalOptions {
    pub fn from_settings(s: &crate::settings::Settings) -> Self {
        Self {
            font_size: s.terminal_font_size,
            min_contrast: s.terminal_min_contrast,
        }
    }
}

/// 拖進視窗、要送進終端機的東西。
pub(crate) enum DropPayload<'a> {
    /// 檔案或資料夾的路徑：依 shell 的規則加引號。
    Paths(&'a [std::path::PathBuf]),
    /// 文字：原樣貼上。
    Text(&'a str),
}

pub struct TerminalPane {
    uid: u64,
    /// 顯示在標題上的編號（目前沒人用的最小正整數）。
    number: usize,
    /// 使用者自己取的名字；沒有就用「終端機 N」。
    custom_name: Option<String>,
    /// 還沒開 shell（第一次畫的時候才知道有幾格）。開失敗時是錯誤訊息。
    term: Option<Terminal>,
    error: Option<String>,
    /// shell 的起始資料夾。
    dir: Option<std::path::PathBuf>,
    /// shell 還沒開起來（第一次畫面才開）時先收下的輸入，開好之後馬上送進去（「執行目前檔案」用）。
    pending_input: Vec<u8>,
    /// 這個終端機要執行的 shell（程式加參數）；空字串是系統預設。開的時候就決定了，之後改設定不影響已經開著的。
    shell: String,
    /// 下一個畫面要把鍵盤焦點給它。
    pub(crate) want_focus: bool,
    /// 滑鼠滾輪累積的捲動量（行）。
    scroll_acc: f32,
    /// 拖曳選取時滑鼠在畫面外，自動捲動還沒湊滿一行的零頭。
    drag_scroll_acc: f32,
    /// 正在拖曳捲軸（按下去的時候滑鼠在捲軸那一條上，放開才結束）。
    scrollbar_drag: bool,
    /// 游標閃爍的起點（egui 的時間，秒）：按鍵送出去的那一刻重設，游標先亮著。
    cursor_epoch: f64,
    /// 輸入法用的游標位置：最後一次游標顯示時的（行, 欄, 時間），見 [`ime_anchor`]。
    ime_anchor: Option<(i32, usize, f64)>,
    /// 輸入法正在組的字（還沒確定，不送給 shell；畫在游標的位置）。
    preedit: Option<crate::editor::model::Preedit>,
    /// 程式要求滑鼠回報時，目前按著哪個鍵（0 左、1 中、2 右），以及最後回報的格子（避免同一格重複回報移動）。
    mouse_button: Option<u8>,
    last_mouse_cell: Option<(usize, usize)>,
    /// 終端機內的搜尋列（Ctrl+Shift+F）；`None` 是沒開。
    search: Option<Search>,
    /// 程式（用 `ESC[?1004h` 要求焦點回報之後）以為這個終端機有沒有焦點；程式一開始都當作有。
    app_thinks_focused: bool,
    /// 沒有焦點的時候收到了通知（鈴聲），使用者還沒回來看：分頁上顯示鈴鐺。
    attention: bool,
    /// 剛剛從工作階段還原、送了復原命令的 Agent 代號與時間：Agent 還沒啟動起來（或終端機還沒開）時，
    /// 在 [`RESUME_GRACE`] 內先當作它還在，免得這時存檔把它漏掉。
    resumed_agent: Option<(String, std::time::Instant)>,
    /// 這個終端機的 shell 以系統管理員身分執行（按住 Ctrl 點「新增終端機」開的）。完全不記進工作階段
    /// （見 [`crate::tabs::TabSet::session_records`]）：重開之後不會出現，也不會變成一般權限的終端機回來。
    elevated: bool,
    /// 正在向使用者要系統管理員權限（UAC）、等 helper 連上；有結果（成功或失敗）之後就是 `None`。
    /// 一併記下送出要求時的大小：helper 是照這個大小開的，所以終端機也要先用它，之後的調整照常傳過去。
    elevation: Option<(crate::elevate::Request, GridSize, (u16, u16))>,
    /// 系統交過來的程式（FEditor 是預設終端機時）：不是我們開的，所以不記進工作階段，免得下次啟動又執行一次。
    /// 內容是程式的名稱（`python`），程式沒有設標題時顯示在分頁上。
    adopted: Option<String>,
    /// 直接執行這個程式，不開 `shell`（`feditor -e`）。這時 `adopted` 也有值：一樣不記進工作階段。
    command: Option<terminal::ShellCommand>,
}

/// 管理員終端機的強調色（分頁、框線）：要醒目到不可能沒注意到，所以用橘紅，和一般的選取色分開。
pub(crate) fn admin_accent(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(255, 106, 0) // EVA 二號機的橘
    } else {
        egui::Color32::from_rgb(204, 68, 0)
    }
}

/// 送出復原命令之後，多久之內偵測不到 Agent 還是當作它在跑。
const RESUME_GRACE: std::time::Duration = std::time::Duration::from_secs(30);

/// 終端機內搜尋的狀態。
struct Search {
    query: String,
    /// 每個符合項目是一串欄位範圍（跨越折行時不只一段），依畫面由上到下排。
    matches: Vec<Vec<Segment>>,
    /// 目前選的是第幾筆。
    current: Option<usize>,
    /// 上次掃描時的搜尋字串與時間：字串改了、或過了一小段時間（輸出會一直變），才重新掃描。
    scanned_query: String,
    scanned_at: Option<std::time::Instant>,
    /// 下一個畫面把鍵盤焦點給搜尋框。
    focus_input: bool,
    /// 下一個畫面把畫面捲到目前這一筆。
    jump: bool,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            query: String::new(),
            matches: Vec::new(),
            current: None,
            scanned_query: String::new(),
            scanned_at: None,
            focus_input: true,
            jump: false,
        }
    }
}

impl Search {
    /// 往較早（`older`）或較新的符合項目移動，繞完一圈接回另一頭。
    fn step(&mut self, older: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        self.current = Some(match (self.current, older) {
            (None, true) => n - 1,
            (None, false) => 0,
            (Some(0), true) => n - 1,
            (Some(c), true) => c - 1,
            (Some(c), false) => (c + 1) % n,
        });
        self.jump = true;
    }
}

/// 游標隱藏多久之後，輸入法不再沿用「最後一次顯示的位置」而改用游標目前的位置（秒）。
/// 重繪畫面中途隱藏的時間只有幾毫秒；程式一直把游標藏著（自己畫游標）才會超過。
const IME_ANCHOR_SECS: f64 = 1.0;

/// 輸入法（組字的字、候選視窗）該放的位置：（行, 欄）。游標顯示時就是游標；隱藏時沿用最後一次顯示的位置
/// （重繪到一半的游標位置沒有意義），隱藏超過 [`IME_ANCHOR_SECS`] 或從來沒顯示過就用游標目前的位置。
/// 回傳（要用的位置, 要記下來的「最後顯示的位置」）。
fn ime_anchor(
    prev: Option<(i32, usize, f64)>,
    cursor: (i32, usize),
    visible: bool,
    now: f64,
) -> ((i32, usize), Option<(i32, usize, f64)>) {
    if visible {
        return (cursor, Some((cursor.0, cursor.1, now)));
    }
    match prev {
        Some((line, col, at)) if now - at < IME_ANCHOR_SECS => ((line, col), prev),
        _ => (cursor, prev),
    }
}

const SEARCH_RESCAN: std::time::Duration = std::time::Duration::from_millis(400);

/// 格線上一列的字元。
fn push_row(grid: &Grid<Cell>, line: i32, out: &mut Vec<Glyph>) {
    let row = &grid[Line(line)];
    for col in 0..grid.columns() {
        let cell = &row[Column(col)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        out.push(Glyph {
            c: if cell.c == '\0' { ' ' } else { cell.c },
            line,
            col,
            wide: cell.flags.contains(Flags::WIDE_CHAR),
        });
    }
}

/// 這一列的行尾是不是折行（下一列接著它）。
fn row_wraps(grid: &Grid<Cell>, line: i32) -> bool {
    grid.columns() > 0
        && grid[Line(line)][Column(grid.columns() - 1)]
            .flags
            .contains(Flags::WRAPLINE)
}

/// 從第 `first` 列開始的邏輯行（沿著折行往下接），以及它之後下一列的列號。
fn logical_from(grid: &Grid<Cell>, first: i32) -> (Vec<Glyph>, i32) {
    let bottom = grid.bottommost_line().0;
    let mut out = Vec::new();
    let mut line = first;
    loop {
        push_row(grid, line, &mut out);
        if line < bottom && row_wraps(grid, line) {
            line += 1;
        } else {
            return (out, line + 1);
        }
    }
}

/// 這一格是不是連結的一部分：程式用 OSC 8 標出來的（只算能開的 `http`、`https`、`mailto`），或文字裡的網址。
fn link_at_cell(grid: &Grid<Cell>, line: i32, col: usize) -> bool {
    let inside = line >= -(grid.history_size() as i32)
        && line < grid.screen_lines() as i32
        && col < grid.columns();
    if !inside {
        return false;
    }
    if grid[Line(line)][Column(col)]
        .hyperlink()
        .is_some_and(|h| terminal_text::openable_link(h.uri()))
    {
        return true;
    }
    let glyphs = logical_containing(grid, line);
    glyphs
        .iter()
        .position(|g| g.line == line && col >= g.col && col < g.col + g.width())
        .and_then(|i| terminal_text::url_at(&glyphs, i))
        .is_some()
}

/// 滑鼠事件要不要送給程式：程式開了滑鼠回報才送；按住 Shift 照一般終端機的做法取消回報；
/// 按住 Ctrl 而且滑鼠正指著連結時，點擊歸 FEditor（開網址）。
fn mouse_goes_to_program(mouse_mode: bool, shift: bool, ctrl_over_link: bool) -> bool {
    mouse_mode && !shift && !ctrl_over_link
}

/// 包含第 `line` 列的邏輯行（先沿著折行往上找到開頭）。
fn logical_containing(grid: &Grid<Cell>, line: i32) -> Vec<Glyph> {
    let top = grid.topmost_line().0;
    let mut start = line;
    while start > top && row_wraps(grid, start - 1) {
        start -= 1;
    }
    logical_from(grid, start).0
}

/// 掃描整個終端機（含往上捲出去的歷史），找出所有符合的項目。
fn scan_matches(grid: &Grid<Cell>, query: &str) -> Vec<Vec<Segment>> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    let (top, bottom) = (grid.topmost_line().0, grid.bottommost_line().0);
    let mut line = top;
    while line <= bottom {
        let (glyphs, next) = logical_from(grid, line);
        for (start, end) in terminal_text::find_matches(&glyphs, query) {
            out.push(terminal_text::segments(&glyphs, start, end));
        }
        line = next;
    }
    out
}

fn search_input_id(uid: u64) -> egui::Id {
    egui::Id::unique(("terminal_search_input", uid))
}

impl std::fmt::Debug for TerminalPane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalPane")
            .field("number", &self.number)
            .finish_non_exhaustive()
    }
}

impl TerminalPane {
    /// 這個終端機的識別編號（每個終端機各不相同，關掉也不會重複使用）。
    pub fn uid(&self) -> u64 {
        self.uid
    }

    /// 測試用：還沒送出的輸入。
    #[cfg(test)]
    pub fn pending_text(&self) -> String {
        String::from_utf8_lossy(&self.pending_input).into_owned()
    }

    /// 把一段文字當成使用者輸入送給 shell。shell 還沒開起來就先收著，開好之後送出。
    pub fn queue_input(&mut self, text: &str) {
        match &self.term {
            Some(term) => term.write(text.as_bytes().to_vec()),
            None => self.pending_input.extend_from_slice(text.as_bytes()),
        }
    }

    /// 終端機的名稱（分頁標籤最前面那段）：自己取的名字，沒有就是預設的「終端機 2」。
    pub fn name(&self) -> String {
        self.custom_name
            .clone()
            .unwrap_or_else(|| self.default_title())
    }

    /// `feditor terminal send`：把文字與按鍵送給 shell（不改變焦點）。shell 還沒開起來就先收著，開好之後送出。
    pub fn send_input(
        &mut self,
        items: &[crate::cli::SendItem],
        paste: bool,
    ) -> Result<(), String> {
        self.send_input_delayed(items, paste, None)
    }

    /// 同 [`Self::send_input`]，`delay` 是貼上和後面的按鍵之間要等多久（`--delay`），`None` 是依文字長度自動決定。
    /// 管理員終端機一律拒絕：任何一般權限的程式都能執行 `feditor`（配對過的別台機器也能送進來），
    /// 收下就等於讓它們以系統管理員身分執行指令。本機與區網、用名稱或編號指定，最後都經過這裡。
    pub fn send_input_delayed(
        &mut self,
        items: &[crate::cli::SendItem],
        paste: bool,
        delay: Option<std::time::Duration>,
    ) -> Result<(), String> {
        if self.elevated {
            return Err(format!(
                "「{}」是以系統管理員身分執行的終端機，為了安全不接受 feditor terminal send，請直接在裡面輸入",
                self.name()
            ));
        }
        let mode = self.term.as_ref().map_or(TermMode::NONE, |t| t.mode());
        let chunks = terminal::send_chunks(items, paste, mode)?;
        match &self.term {
            Some(term) => {
                term.term.lock().scroll_display(Scroll::Bottom);
                term.write_chunks(chunks, delay);
            }
            None => self.pending_input.extend_from_slice(&chunks.concat()),
        }
        Ok(())
    }

    pub fn new(dir: Option<std::path::PathBuf>, number: usize, shell: String) -> Self {
        Self {
            uid: NEXT_UID.fetch_add(1, Ordering::Relaxed),
            number,
            custom_name: None,
            term: None,
            error: None,
            dir,
            pending_input: Vec::new(),
            shell,
            want_focus: true,
            scroll_acc: 0.0,
            drag_scroll_acc: 0.0,
            scrollbar_drag: false,
            cursor_epoch: 0.0,
            ime_anchor: None,
            preedit: None,
            mouse_button: None,
            last_mouse_cell: None,
            search: None,
            app_thinks_focused: true,
            attention: false,
            resumed_agent: None,
            elevated: false,
            elevation: None,
            adopted: None,
            command: None,
        }
    }

    /// 直接執行 `words`（`feditor -e` 後面的字）的終端機。
    fn for_command(dir: Option<std::path::PathBuf>, number: usize, words: &[String]) -> Self {
        let command = terminal::program_command(words, &|p| {
            std::path::Path::new(p).is_file() || terminal::exists_in_path(p)
        });
        // 整個命令是一個字串時由 shell 執行，名稱取命令的第一個字，不是 `sh`
        let program = if command.program == words[0] {
            command.program.clone()
        } else {
            terminal::split_command(&words[0]).swap_remove(0)
        };
        let name = std::path::Path::new(&program)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned());
        let mut pane = Self::new(dir, number, format!("\"{program}\""));
        pane.adopted = Some(name.unwrap_or_default());
        pane.command = Some(command);
        pane
    }

    /// 接手一個已經在執行的程式 `program`（見 [`Terminal::adopt`]）。
    #[cfg(windows)]
    fn adopt(number: usize, term: Terminal, program: Option<std::path::PathBuf>) -> Self {
        let shell = program
            .as_ref()
            .map(|p| format!("\"{}\"", p.display()))
            .unwrap_or_default();
        let mut pane = Self::new(None, number, shell);
        pane.term = Some(term);
        pane.adopted = Some(
            program
                .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .unwrap_or_default(),
        );
        pane
    }

    /// 重開 FEditor 時不該把它開回來：管理員終端機，以及系統交過來的程式。
    pub fn skip_session(&self) -> bool {
        self.elevated || self.adopted.is_some()
    }

    /// 這個終端機要以系統管理員身分執行 shell（第一次畫面開 shell 的時候會彈出 UAC）。
    pub fn set_elevated(&mut self) {
        self.elevated = true;
    }

    /// shell 是不是以系統管理員身分執行（含還在等使用者按 UAC 的）。
    pub fn is_elevated(&self) -> bool {
        self.elevated
    }

    /// 要記進工作階段的 Agent 代號：shell 底下正在跑的 Agent；偵測不到、但剛送過復原命令就沿用那個。
    pub fn session_agent(&self) -> Option<String> {
        if let Some(id) = self.term.as_ref().and_then(Terminal::running_agent) {
            return Some(id);
        }
        self.resumed_agent
            .as_ref()
            .filter(|(_, at)| at.elapsed() < RESUME_GRACE)
            .map(|(id, _)| id.clone())
    }

    /// 還原工作階段時：在這個終端機執行 Agent `id` 的復原命令 `command`。
    pub fn resume_agent(&mut self, id: &str, command: &str) {
        self.queue_input(&format!("{command}\r"));
        self.resumed_agent = Some((id.to_owned(), std::time::Instant::now()));
    }

    /// 每個畫面呼叫一次：把「這個終端機現在有沒有焦點」告訴程式，並處理鈴聲。
    /// - 程式用 `ESC[?1004h` 要求焦點回報時，焦點有變就送 `ESC[I`／`ESC[O`（Codex CLI 等程式只在沒有焦點時才發通知，
    ///   不告訴它的話，它以為你一直在看，永遠不會通知）；
    /// - 沒有焦點時收到鈴聲（程式的通知）：分頁上顯示鈴鐺，回到這個終端機就清掉。
    ///
    /// 回傳這一幀有沒有收到鈴聲。
    pub fn sync_focus(&mut self, focused: bool) -> bool {
        let Some(term) = self.term.as_ref() else {
            return false;
        };
        let rang = term.take_bell();
        // Windows 上 PowerShell／cmd 的主控台（ConPTY）會把 `ESC[I`／`ESC[O` 轉成主控台的焦點事件，不經過 `?1004h`：
        // Codex CLI 在 Windows 上就是讀這種事件（它在 Windows 上還主動關掉 `?1004`），所以不能等程式要求才回報。
        // 轉換後程式的輸入裡不會多出任何字元，不要焦點事件的程式也不受影響。其他 shell（WSL、Git Bash…）仍然等程式要求。
        let always =
            cfg!(windows) && terminal::shell_kind(&self.shell) != terminal::ShellKind::Posix;
        if always || term.mode().contains(TermMode::FOCUS_IN_OUT) {
            if focused != self.app_thinks_focused {
                term.write(terminal::focus_report(focused));
                self.app_thinks_focused = focused;
            }
        } else {
            self.app_thinks_focused = true; // 程式關掉回報之後再打開，它又從「有焦點」開始
        }
        if focused {
            self.attention = false;
        } else if rang {
            self.attention = true;
        }
        rang
    }

    pub fn number(&self) -> usize {
        self.number
    }

    /// 這個終端機要執行的 shell（空字串是系統預設）。
    pub fn shell(&self) -> &str {
        &self.shell
    }

    /// 分頁上的名稱：終端機的名稱放在最前面（使用者取的名字，沒有就是預設的「終端機 2」，兩個終端機在同一個資料夾也分得出來），
    /// 後面接有什麼明確的資訊可用：裡面的程式（Claude Code 這類）設了標題就用標題（「終端機 2 · ✳ Claude Code」），
    /// 否則 shell 有回報目前資料夾就用資料夾名稱（「伺服器 · feditor」）；兩者都沒有就只有名稱。
    pub fn title(&self) -> String {
        let name = self
            .custom_name
            .clone()
            .unwrap_or_else(|| self.default_title());
        // 管理員終端機：名稱後面標明，分頁上除了盾牌與顏色，文字也說清楚
        let name = if self.elevated {
            format!("{name}{}", t("（管理員）"))
        } else {
            name
        };
        let detail = self
            .term
            .as_ref()
            .and_then(Terminal::program_title)
            // 我們直接執行的程式：名稱比它所在的資料夾有用
            .or_else(|| self.command.as_ref().and(self.adopted.clone()))
            .or_else(|| self.cwd().map(|dir| folder_label(&dir)))
            .or_else(|| self.adopted.clone().filter(|name| !name.is_empty()));
        match detail {
            Some(detail) => format!("{name} · {detail}"),
            None => name,
        }
    }

    /// 分頁上的名稱。沒有焦點時收到通知的標記不放在文字裡（● 會和檔案的「未儲存」混淆），
    /// 由分頁自己畫鈴鐺圖示（見 [`TerminalPane::has_attention`]）。
    pub fn tab_title(&self) -> String {
        self.title()
    }

    /// 有沒有還沒看的通知（沒有焦點時收到鈴聲或通知）：分頁上畫鈴鐺，回到這個終端機就清掉。
    pub fn has_attention(&self) -> bool {
        self.attention
    }

    /// 裡面的程式是不是忙碌中：分頁尾端畫呼吸燈。
    pub fn is_busy(&self) -> bool {
        self.term.as_ref().is_some_and(Terminal::is_busy)
    }

    /// shell 目前所在的資料夾（shell 還沒回報過就是 `None`）。
    pub fn cwd(&self) -> Option<std::path::PathBuf> {
        self.term.as_ref().and_then(Terminal::cwd)
    }

    /// 要記進工作階段的資料夾：目前所在的；shell 不回報（或還沒開起來）就是開它時的起始資料夾。
    pub fn session_dir(&self) -> Option<std::path::PathBuf> {
        self.cwd().or_else(|| self.dir.clone())
    }

    /// 使用者自己取的名字（沒有就是 `None`）。
    pub fn custom_name(&self) -> Option<&str> {
        self.custom_name.as_deref()
    }

    /// 沒有自訂名字時的名稱：「終端機 2」。
    pub fn default_title(&self) -> String {
        tf!("終端機 {n}", n = self.number)
    }

    /// 自己取名；前後空白去掉，空的就改回預設名稱。
    pub fn set_custom_name(&mut self, name: &str) {
        let name = name.trim();
        self.custom_name = (!name.is_empty()).then(|| name.to_owned());
    }

    /// shell 已經結束。
    pub fn exited(&self) -> bool {
        self.term.as_ref().is_some_and(Terminal::exited)
    }

    /// shell 底下有沒有正在執行的程式（shell 本身不算）。
    /// 系統交過來的如果不是 shell（例如雙按 `python.exe`），程式本身就是「正在執行的程式」。
    pub fn has_running_program(&self) -> bool {
        self.term.as_ref().is_some_and(|term| {
            let itself = !term.exited()
                && self
                    .adopted
                    .as_ref()
                    .is_some_and(|name| !terminal::is_shell(name));
            itself || term.has_running_program()
        })
    }

    /// 下一個畫面把鍵盤焦點給這個終端機。
    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// 開搜尋列（已經開著就把鍵盤焦點拉回搜尋框）。
    pub fn open_search(&mut self) {
        self.search.get_or_insert_with(Search::default).focus_input = true;
    }

    pub(crate) fn has_focus(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.has_focus(widget_id(self.uid)))
    }
}

/// 資料夾在分頁上顯示的名字：最後一層的名稱；磁碟機根目錄（沒有名稱）就顯示整個路徑。
fn folder_label(dir: &std::path::Path) -> String {
    dir.file_name().map_or_else(
        || dir.to_string_lossy().into_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn widget_id(uid: u64) -> egui::Id {
    egui::Id::unique(("terminal_widget", uid))
}

/// `--from` 的前綴：`[from 寄件人 #編號 to 收件者 #編號] `，放在 `items` 最前面。`from` 是 `None` 就原樣不動。
/// 帶上收件者：對方（尤其是從背景常駐程序執行指令、環境變數 `FEDITOR_TERMINAL` 不可靠的 Codex）從
/// 「to」就知道自己真正是哪個終端機，回覆時用 `--as` 指定。固定用英文 from／to，不隨介面語言變：收的一方常是程式。
pub(crate) fn with_from_prefix(
    items: &[crate::cli::SendItem],
    from: Option<&(String, u64)>,
    to_name: &str,
    to_uid: u64,
) -> Vec<crate::cli::SendItem> {
    let mut items = items.to_vec();
    if let Some((name, uid)) = from {
        let prefix = format!("[from {name} #{uid} to {to_name} #{to_uid}] ");
        match items.first_mut() {
            Some(crate::cli::SendItem::Text(text)) => text.insert_str(0, &prefix),
            _ => items.insert(0, crate::cli::SendItem::Text(prefix)),
        }
    }
    items
}

/// 區網來的內容前面加上來源的標示：`[from 機器A@192.168.1.5 #3 to 審查 #5] `（`#3` 是寄件端的終端機編號，寄件端用了 `--from` 才有，
/// 也只有用了 `--from` 才會加前綴）。名稱是配對時認定的、位址是連線的來源
/// （都是這個 FEditor 填的，寄件端不能自己指定），所以收的人（常常是 AI 助理）看得出這段文字是從網路上哪台機器來的、
/// 要回到哪裡。
pub(crate) fn with_remote_prefix(
    items: &[crate::cli::SendItem],
    remote: &str,
    to_name: &str,
    to_uid: u64,
) -> Vec<crate::cli::SendItem> {
    let mut items = items.to_vec();
    let prefix = format!("[from {remote} to {to_name} #{to_uid}] ");
    match items.first_mut() {
        Some(crate::cli::SendItem::Text(text)) => text.insert_str(0, &prefix),
        _ => items.insert(0, crate::cli::SendItem::Text(prefix)),
    }
    items
}

/// `feditor terminal list` 的回覆：每行一個終端機，`#編號⇥名稱⇥資料夾`，依編號排序（資料夾不知道就空著）。
pub(crate) fn format_terminal_list(
    mut entries: Vec<(u64, String, Option<std::path::PathBuf>)>,
) -> String {
    entries.sort_by_key(|(uid, _, _)| *uid);
    entries
        .into_iter()
        .map(|(uid, name, dir)| {
            let dir = dir
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("#{uid}\t{name}\t{dir}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 目前沒人用的最小正整數（編號跟著關掉的終端機回收）。
fn lowest_free_number(used: impl IntoIterator<Item = usize>) -> usize {
    let used: std::collections::HashSet<usize> = used.into_iter().collect();
    (1..).find(|n| !used.contains(n)).expect("正整數用不完")
}

/// 在 `order` 裡，`current` 的下一個；`current` 是 `None`（焦點不在任何終端機）就是第一個。
/// 回傳 `None` 表示繞完一圈、該回到原來的地方。
fn next_in_cycle<T: PartialEq + Copy>(order: &[T], current: Option<T>) -> Option<T> {
    match current {
        None => order.first().copied(),
        Some(c) => order
            .iter()
            .position(|x| *x == c)
            .and_then(|i| order.get(i + 1).copied()),
    }
}

impl App {
    /// 所有終端機分頁：（窗格, 分頁編號），依畫面順序（窗格由左到右、由上到下，窗格內由左到右）。
    pub(crate) fn terminal_tabs(&self) -> Vec<(PaneId, usize)> {
        let mut out = Vec::new();
        for id in self.layout.root.leaves() {
            let live = (id == self.layout.focus).then_some(&self.doc);
            if let Some(set) = self.set_ref(id) {
                out.extend(set.terminal_tabs(live).into_iter().map(|i| (id, i)));
            }
        }
        out
    }

    /// `pos` 所在的窗格，以及它目前顯示的分頁是不是終端機。不在任何窗格內就是 `None`。
    pub(crate) fn drop_target_at(&self, pos: egui::Pos2) -> Option<(PaneId, egui::Rect, bool)> {
        let (id, rect) = self
            .pane_rects
            .iter()
            .find(|(_, r)| r.contains(pos))
            .map(|(id, r)| (*id, *r))?;
        let is_terminal = if id == self.layout.focus {
            self.doc.terminal.is_some()
        } else {
            self.layout
                .others
                .get(&id)
                .is_some_and(|set| set.active_doc().terminal.is_some())
        };
        Some((id, rect, is_terminal))
    }

    /// 拖進視窗的檔案放在 `pos`：那裡是終端機窗格（作用中的分頁是終端機）就把路徑貼進去並給它焦點，回傳 `true`；
    /// 否則回傳 `false`，由呼叫端照一般方式開檔。
    pub(crate) fn drop_into_terminal(&mut self, pos: egui::Pos2, payload: DropPayload) -> bool {
        let Some(id) = self
            .pane_rects
            .iter()
            .find(|(_, r)| r.contains(pos))
            .map(|(id, _)| *id)
        else {
            return false;
        };
        let pane = if id == self.layout.focus {
            self.doc.terminal.as_deref_mut()
        } else {
            self.layout
                .others
                .get_mut(&id)
                .and_then(|set| set.active_slot_mut().0.terminal.as_deref_mut())
        };
        let Some(pane) = pane else { return false };
        let Some(term) = pane.term.as_ref() else {
            return false;
        };
        let text = match payload {
            DropPayload::Paths(paths) => {
                terminal::dropped_paths_text(terminal::shell_kind(&pane.shell), paths)
            }
            DropPayload::Text(text) => text.to_owned(),
        };
        term.write(terminal::paste_bytes(&text, term.mode()));
        term.term.lock().scroll_display(Scroll::Bottom);
        self.focus_pane(id);
        if let Some(pane) = self.doc.terminal.as_deref_mut() {
            pane.request_focus();
        }
        true
    }

    /// 別的程式拖過來的文字放在 `pos`：終端機就貼進去；否則讓那個窗格的編輯區取得焦點，
    /// 下一個畫面把文字插在放開的位置。
    #[cfg(windows)]
    pub(crate) fn drop_text_at(&mut self, ctx: &egui::Context, pos: egui::Pos2, text: &str) {
        if self.drop_into_terminal(pos, DropPayload::Text(text)) {
            return;
        }
        let Some(id) = self
            .pane_rects
            .iter()
            .find(|(_, r)| r.contains(pos))
            .map(|(id, _)| *id)
        else {
            return;
        };
        self.focus_pane(id);
        if self.doc.terminal.is_none() && id == self.layout.focus {
            self.editor.incoming_drop = Some((text.to_owned(), pos, ctx.cumulative_pass_nr()));
        }
    }

    /// 所有終端機（含背景分頁、別的窗格）。作用中的分頁是終端機時，它排在最前面。
    pub(crate) fn all_terminals_mut(&mut self) -> Vec<&mut TerminalPane> {
        let mut out: Vec<&mut TerminalPane> = Vec::new();
        out.extend(self.doc.terminal.as_deref_mut());
        out.extend(self.tabs.terminals_mut());
        for set in self.layout.others.values_mut() {
            out.extend(set.terminals_mut());
        }
        out
    }

    /// `feditor terminal send`：把 `items`（文字與按鍵）送進名稱是 `name` 的終端機；`name` 是 `None` 時用目前的終端機，
    /// 只有一個終端機時就是它。名稱比對分頁標籤最前面那段（自己取的名字，或預設的「終端機 2」，不分大小寫），
    /// 預設名稱也可以只寫編號。找不到或有好幾個符合時回傳錯誤訊息（附上現有的名稱）。不改變焦點與顯示的分頁。
    pub(crate) fn send_to_terminal(
        &mut self,
        name: Option<&str>,
        items: &[crate::cli::SendItem],
        paste: bool,
    ) -> Result<(), String> {
        self.send_to_terminal_delayed(name, items, paste, None)
    }

    /// 同 [`Self::send_to_terminal`]，`delay` 是貼上和後面的按鍵之間要等多久（`--delay`），`None` 是依文字長度自動決定。
    pub(crate) fn send_to_terminal_delayed(
        &mut self,
        name: Option<&str>,
        items: &[crate::cli::SendItem],
        paste: bool,
        delay: Option<std::time::Duration>,
    ) -> Result<(), String> {
        self.send_to_terminal_from(name, items, None, paste, delay)
    }

    /// 同 [`Self::send_to_terminal_delayed`]，`from` 是（寄件人名稱, 編號）：有的話在內容最前面加上
    /// `[from 寄件人 #編號 to 收件者 #編號] `（見 [`with_from_prefix`]）。
    pub(crate) fn send_to_terminal_from(
        &mut self,
        name: Option<&str>,
        items: &[crate::cli::SendItem],
        from: Option<&(String, u64)>,
        paste: bool,
        delay: Option<std::time::Duration>,
    ) -> Result<(), String> {
        let active_is_terminal = self.doc.terminal.is_some();
        let mut terminals = self.all_terminals_mut();
        let names: Vec<String> = terminals.iter().map(|t| t.name()).collect();
        let list = || {
            if names.is_empty() {
                "目前沒有終端機".to_owned()
            } else {
                format!("現有的終端機：{}", names.join("、"))
            }
        };
        let index = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(wanted) => {
                let number: Option<usize> = wanted.parse().ok();
                let matches: Vec<usize> = (0..terminals.len())
                    .filter(|&i| {
                        names[i].eq_ignore_ascii_case(wanted)
                            || terminals[i].title().eq_ignore_ascii_case(wanted)
                            || (number == Some(terminals[i].number())
                                && terminals[i].custom_name().is_none())
                    })
                    .collect();
                match matches.as_slice() {
                    [one] => *one,
                    [] => return Err(format!("找不到終端機「{wanted}」。{}", list())),
                    _ => {
                        return Err(format!(
                            "有好幾個終端機叫「{wanted}」，沒辦法決定要送給哪一個。{}",
                            list()
                        ));
                    }
                }
            }
            None if terminals.len() == 1 => 0,
            // 作用中的分頁是終端機：它排在最前面
            None if active_is_terminal => 0,
            None => return Err(format!("沒有指定終端機（用 -t 名稱）。{}", list())),
        };
        let target = &mut terminals[index];
        let items = with_from_prefix(items, from, &target.name(), target.uid());
        target.send_input_delayed(&items, paste, delay)
    }

    /// 識別編號為 `uid` 的終端機在哪個窗格的第幾個分頁（已經關掉了就是 `None`）。
    fn find_terminal_by_uid(&self, uid: u64) -> Option<(PaneId, usize)> {
        for id in self.layout.root.leaves() {
            let live = (id == self.layout.focus).then_some(&self.doc);
            if let Some((i, _)) = self
                .set_ref(id)
                .and_then(|s| s.terminal_uids(live).into_iter().find(|(_, u)| *u == uid))
            {
                return Some((id, i));
            }
        }
        None
    }

    /// 在終端機執行 `program args… file extra_args`（`extra_args` 是使用者寫的命令列參數，原樣交給 shell）：用上次「執行」用的那個終端機（還在的話），沒有就開一個新的。
    /// 重用時先送 Ctrl+C 中斷上次還沒跑完的程式、再切到檔案所在的資料夾。
    pub(crate) fn run_in_terminal(
        &mut self,
        program: &str,
        args: &[String],
        file: &std::path::Path,
        extra_args: &str,
    ) {
        let (program, args, file_text, extra) = (
            program.to_owned(),
            args.to_vec(),
            file.to_string_lossy().into_owned(),
            extra_args.to_owned(),
        );
        self.run_line_in_terminal(file.parent(), false, move |kind| {
            kind.run_line(&program, &args, &file_text, &extra)
        });
    }

    /// 在終端機執行專案命令（`cargo run`、`uv run 檔案`…）：資料夾是命令自己的（通常是設定檔所在的資料夾），
    /// 和檔案所在的資料夾不同時先切過去。
    pub(crate) fn run_project_command(
        &mut self,
        command: &crate::project_cmd::ProjectCommand,
        file: &std::path::Path,
        extra_args: &str,
    ) {
        let (command, extra) = (command.clone(), extra_args.to_owned());
        let cwd = command.cwd.clone();
        let cd_always = file.parent() != Some(cwd.as_path());
        self.run_line_in_terminal(Some(&cwd), cd_always, move |kind| {
            kind.command_line(
                &command.program.to_string_lossy(),
                &command.args,
                None,
                command.extra_sep,
                &extra,
            )
        });
    }

    /// 開（或沿用上次「執行」用的）終端機、送出 `make_line` 算出的命令列。沿用時先中斷上次還沒跑完的程式並切到 `cwd`；
    /// 新開的終端機從目前檔案所在的資料夾開始，`cd_always` 為真時（命令要在別的資料夾執行）也先切過去。
    fn run_line_in_terminal(
        &mut self,
        cwd: Option<&std::path::Path>,
        cd_always: bool,
        make_line: impl FnOnce(crate::terminal::ShellKind) -> String,
    ) {
        let reused = self
            .run_terminal
            .and_then(|uid| self.find_terminal_by_uid(uid));
        match reused {
            Some((pane, idx)) => self.show_terminal_tab(pane, idx),
            None => {
                self.new_terminal();
                if self.doc.terminal.is_none() {
                    // 新終端機沒有變成作用中的分頁：找最後一個終端機
                    if let Some((pane, idx)) = self.terminal_tabs().last().copied() {
                        self.show_terminal_tab(pane, idx);
                    }
                }
                self.pending_editor_focus = true;
            }
        }
        let Some(terminal) = self.doc.terminal.as_mut() else {
            self.push(LogKind::Warn, t("開不了終端機，沒辦法執行"));
            return;
        };
        let kind = crate::terminal::shell_kind(terminal.shell());
        let mut text = String::new();
        if reused.is_some() {
            text.push('\u{3}');
        }
        if (reused.is_some() || cd_always)
            && let Some(dir) = cwd
        {
            text.push_str(&kind.cd_line(&dir.to_string_lossy()));
            text.push('\r');
        }
        text.push_str(&make_line(kind));
        text.push('\r');
        terminal.queue_input(&text);
        self.run_terminal = Some(terminal.uid());
    }

    /// 新增一個終端機：在有焦點的窗格下方切出新窗格放它；那裡放不下就依序試其他窗格（大的先）。
    /// 全都放不下才提示。
    pub(crate) fn new_terminal(&mut self) {
        self.new_terminal_with(None);
    }

    /// 新增一個終端機，指定要執行的 shell（程式加參數）；`None` 用設定裡的預設終端機。
    pub(crate) fn new_terminal_with(&mut self, shell: Option<String>) {
        let _ = self.open_terminal(shell, None, None);
    }

    /// 新增一個終端機：`shell` 同 [`App::new_terminal_with`]；`dir` 指定起始資料夾（`None` 沿用目前的）；
    /// `name` 是自訂名稱。成功回傳它的識別編號；放不下時除了提示，也把原因傳回去。
    pub(crate) fn open_terminal(
        &mut self,
        shell: Option<String>,
        dir_override: Option<std::path::PathBuf>,
        name: Option<&str>,
    ) -> Result<u64, String> {
        self.open_terminal_as(shell, dir_override, name, false)
    }

    /// 新增一個以系統管理員身分執行 shell 的終端機（按住 Ctrl 點「新增終端機」）。
    /// 只有 Windows 支援；其他系統照一般終端機開，免得 Ctrl+點擊什麼都沒發生。
    pub(crate) fn new_terminal_elevated(&mut self, shell: Option<String>) {
        let _ = self.open_terminal_as(shell, None, None, cfg!(windows));
    }

    /// 新終端機要從哪個窗格往下分割：優先目前的窗格，太小就挑其他最大的；都放不下是 `None`。
    fn terminal_split_target(&self) -> Option<PaneId> {
        let rect_of = |app: &App, id: PaneId| {
            app.pane_rects
                .iter()
                .find(|(p, _)| *p == id)
                .map(|(_, r)| *r)
        };
        let focus = self.layout.focus;
        let mut others: Vec<PaneId> = self
            .layout
            .root
            .leaves()
            .into_iter()
            .filter(|id| *id != focus && !self.is_preview(*id))
            .collect();
        others.sort_by(|a, b| {
            let area = |id: &PaneId| rect_of(self, *id).map_or(0.0, |r| r.width() * r.height());
            area(b).total_cmp(&area(a))
        });
        let mut candidates = vec![focus];
        candidates.extend(others);
        // 還沒畫過（沒有範圍資料）時照樣允許，之後畫面會依最小窗格大小調整
        candidates.into_iter().find(|id| {
            rect_of(self, *id).is_none_or(|r| crate::panes::can_split(r, PaneSide::Bottom))
        })
    }

    /// 新終端機的編號：目前沒人用的最小正整數。
    fn free_terminal_number(&self) -> usize {
        let mut numbers = Vec::new();
        for id in self.layout.root.leaves() {
            let live = (id == self.layout.focus).then_some(&self.doc);
            if let Some(set) = self.set_ref(id) {
                numbers.extend(set.terminal_numbers(live));
            }
        }
        lowest_free_number(numbers)
    }

    /// 系統把一個主控台程式交給預設終端機：開成終端機分頁。已經有終端機的窗格就加在那裡，
    /// 不像「新增終端機」每次都分割，因為一次可能來好幾個；窗格放不下時加在目前的窗格，不能把程式丟掉。
    #[cfg(windows)]
    pub(crate) fn adopt_program(&mut self, ctx: &egui::Context, handoff: crate::handoff::Handoff) {
        let program = handoff.program();
        // 還不知道窗格多大：先用一般主控台的大小，第一次畫的時候就會調整
        let size = GridSize {
            cols: 120,
            lines: 30,
        };
        let number = self.free_terminal_number();
        match Terminal::adopt(ctx, size, (8, 16), handoff) {
            Ok(term) => self.add_terminal_tab(TerminalPane::adopt(number, term, program)),
            Err(e) => self.push(LogKind::Error, tf!("無法開啟 shell：{e}", e = e)),
        }
    }

    /// 顯示一個已經開好的終端機並把焦點給它（放在哪裡見 [`App::adopt_program`]）。
    fn add_terminal_tab(&mut self, pane: TerminalPane) {
        let doc = Document::from_terminal(pane);
        let has_terminal = |id: &PaneId| {
            let live = (*id == self.layout.focus).then_some(&self.doc);
            self.set_ref(*id)
                .is_some_and(|set| !set.terminal_tabs(live).is_empty())
        };
        let mut panes = vec![self.layout.focus];
        panes.extend(self.layout.root.leaves());
        panes.retain(|id| !self.is_preview(*id));
        let existing = panes.iter().copied().find(has_terminal);
        let split = existing.is_none().then(|| self.terminal_split_target()).flatten();
        if let Some(target) = split {
            self.open_tab_in_new_pane(
                target,
                PaneSide::Bottom,
                Tab {
                    doc,
                    editor: EditorState::default(),
                },
            );
            return;
        }
        if let Some(id) = existing.or(panes.first().copied()) {
            self.focus_pane(id);
        }
        self.tabs.push(&mut self.doc, &mut self.editor, doc);
        self.tab_changed();
    }

    /// `feditor --open-terminal`、`feditor -e 程式`：開一個終端機分頁，放在哪裡和系統交過來的程式一樣。
    pub(crate) fn run_from_command_line(&mut self, run: crate::cli::RunArgs) {
        let number = self.free_terminal_number();
        let pane = if run.command.is_empty() {
            TerminalPane::new(run.cwd, number, self.settings.terminal_shell.clone())
        } else {
            TerminalPane::for_command(run.cwd, number, &run.command)
        };
        self.add_terminal_tab(pane);
    }

    /// 執行一個檔案（macOS：FEditor 是預設終端機時，在 Finder 雙按 `.command` 或執行檔）：開新終端機，
    /// 從家目錄執行它，和系統的終端機一樣。
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(crate) fn run_file_in_terminal(&mut self, path: &std::path::Path) {
        let shell = self.settings.terminal_shell.clone();
        let line = terminal::shell_kind(&shell).command_line(
            &path.to_string_lossy(),
            &[],
            None,
            false,
            "",
        );
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        if let Ok(uid) = self.open_terminal(Some(shell), home, None)
            && let Some(terminal) = self
                .all_terminals_mut()
                .into_iter()
                .find(|t| t.uid() == uid)
        {
            terminal.queue_input(&format!("{line}\r"));
        }
    }

    /// 連到 `ssh://` 網址的主機：開新終端機，從家目錄執行 `ssh`。在 shell 裡執行，不直接執行 `ssh`：
    /// 連不上時看得到原因（直接執行的話程式一結束分頁就關了），也用得到使用者在 shell 設定裡的環境變數。
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(crate) fn connect_ssh(&mut self, target: &crate::ssh_url::Target) {
        let shell = self.settings.terminal_shell.clone();
        let line = terminal::shell_kind(&shell).command_line("ssh", &target.args(), None, false, "");
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let mut pane = TerminalPane::new(home, self.free_terminal_number(), shell);
        pane.queue_input(&format!("{line}\r"));
        self.add_terminal_tab(pane);
    }

    /// [`App::open_terminal`]，另外指定 shell 要不要以系統管理員身分執行（第一次畫面開 shell 時才彈出 UAC）。
    fn open_terminal_as(
        &mut self,
        shell: Option<String>,
        dir_override: Option<std::path::PathBuf>,
        name: Option<&str>,
        elevated: bool,
    ) -> Result<u64, String> {
        let Some(target) = self.terminal_split_target() else {
            self.push(LogKind::Warn, t("窗格太小，放不下終端機"));
            return Err(t("窗格太小，放不下終端機").to_owned());
        };
        let number = self.free_terminal_number();
        // 輸入焦點在終端機（有焦點的窗格正顯示終端機）時，新的終端機沿用它目前的資料夾；否則用目前檔案所在的資料夾
        let dir = self
            .doc
            .terminal
            .as_ref()
            .and_then(|t| t.session_dir())
            .filter(|d| d.is_dir())
            .or_else(|| {
                self.doc
                    .path
                    .as_ref()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            });
        let shell = shell.unwrap_or_else(|| self.settings.terminal_shell.clone());
        let dir = dir_override
            .or(dir)
            .or_else(|| std::env::current_dir().ok());
        let mut doc = Document::new_terminal(number, dir, shell);
        let uid = doc.terminal.as_deref_mut().map_or(0, |t| {
            if let Some(name) = name {
                t.set_custom_name(name);
            }
            if elevated {
                t.set_elevated();
            }
            t.uid()
        });
        self.open_tab_in_new_pane(
            target,
            PaneSide::Bottom,
            Tab {
                doc,
                editor: EditorState::default(),
            },
        );
        Ok(uid)
    }

    /// `feditor terminal send|new|name|list` 的處理：需要的話先開新終端機，再把內容送進去（送給誰見 [`App::send_to_terminal`]）。
    /// 成功回傳要告訴對方的資訊（開了新終端機就是它的名稱，否則空字串）。
    /// 開新終端機不把視窗叫到前面，輸入焦點也回到原來的窗格；送出者（`--from`）找不到時整個要求都不執行。
    /// 區網上另一台機器送來的要求（`lan.rs`）：可以看到、也送得進這台所有的終端機（區網訊息的總開關開著就是使用者允許了），
    /// 寄件端用了 `--from` 時，內容前面加上來源的標示；沒用就原樣送進去。是否加前綴只由寄件端決定，接收端沒有開關。
    /// 不走本機那條路（不開新終端機、不改焦點，`--from` 的編號是寄件端那台的，不去查這台的終端機）。
    fn handle_remote_send(
        &mut self,
        request: &crate::single_instance::SendRequest,
    ) -> Result<String, String> {
        // 只有寄件端用了 `--from`（帶著它的終端機編號）才加前綴，沒用就和本機互傳一樣原樣送進去

        let mut remote = request.remote.as_deref().unwrap_or("?").to_owned();
        if let Some(uid) = request.from_uid {
            remote = format!("{remote} #{uid}");
        }
        let label = request.from_uid.is_some();
        let mut allowed: Vec<&mut TerminalPane> = self.all_terminals_mut();
        if request.list {
            let entries: Vec<_> = allowed
                .iter()
                .map(|t| (t.uid(), t.name(), t.session_dir()))
                .collect();
            return Ok(format_terminal_list(entries));
        }
        if request.lookup {
            let id = request.terminal_id.ok_or("沒有指定終端機的編號")?;
            return allowed
                .iter()
                .find(|t| t.uid() == id)
                .map(|t| t.name())
                .ok_or_else(|| format!("找不到編號 #{id} 的終端機（可能已經關掉）"));
        }
        if allowed.is_empty() {
            return Err("這台機器目前沒有終端機".to_owned());
        }
        let names: Vec<String> = allowed.iter().map(|t| t.name()).collect();
        let list = format!("現有的終端機：{}", names.join("、"));
        let index = if let Some(id) = request.terminal_id {
            allowed
                .iter()
                .position(|t| t.uid() == id)
                .ok_or_else(|| format!("找不到編號 #{id} 的終端機（可能已經關掉）。{list}"))?
        } else {
            match request.terminal.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(wanted) => {
                    let number: Option<usize> = wanted.parse().ok();
                    let matches: Vec<usize> = (0..allowed.len())
                        .filter(|&i| {
                            names[i].eq_ignore_ascii_case(wanted)
                                || allowed[i].title().eq_ignore_ascii_case(wanted)
                                || (number == Some(allowed[i].number())
                                    && allowed[i].custom_name().is_none())
                        })
                        .collect();
                    match matches.as_slice() {
                        [one] => *one,
                        [] => return Err(format!("找不到終端機「{wanted}」。{list}")),
                        _ => {
                            return Err(format!(
                                "有好幾個終端機叫「{wanted}」，沒辦法決定要送給哪一個。{list}"
                            ));
                        }
                    }
                }
                None if allowed.len() == 1 => 0,
                None => return Err(format!("沒有指定終端機（用 -t 名稱）。{list}")),
            }
        };
        let target = &mut allowed[index];
        let items = if label {
            with_remote_prefix(&request.items, &remote, &target.name(), target.uid())
        } else {
            request.items.clone()
        };
        let delay = request.delay_ms.map(std::time::Duration::from_millis);
        target
            .send_input_delayed(&items, request.paste, delay)
            .map(|()| String::new())
    }

    pub(crate) fn handle_send(
        &mut self,
        request: &crate::single_instance::SendRequest,
    ) -> Result<String, String> {
        // 區網來的一律走專用的路（`feditor` 本機行程才走下面完整的那條）
        if request.remote.is_some() {
            return self.handle_remote_send(request);
        }
        // `terminal list`：列出現有的終端機，不送任何東西
        if request.list {
            let entries: Vec<_> = self
                .all_terminals_mut()
                .into_iter()
                .map(|t| (t.uid(), t.name(), t.session_dir()))
                .collect();
            return Ok(format_terminal_list(entries));
        }
        // `terminal name`：用編號反查名稱，不送任何東西
        if request.lookup {
            let id = request.terminal_id.ok_or("沒有指定終端機的編號")?;
            return self
                .all_terminals_mut()
                .into_iter()
                .find(|t| t.uid() == id)
                .map(|t| t.name())
                .ok_or_else(|| {
                    format!("找不到編號 #{id} 的終端機（可能已經關掉，或是在另一個 FEditor 視窗）")
                });
        }
        let items = request.items.clone();
        let from = match request.from_uid {
            Some(uid) => Some(
                self.all_terminals_mut()
                    .into_iter()
                    .find(|t| t.uid() == uid)
                    .map(|t| t.name())
                    .ok_or_else(|| {
                        "找不到送出者所在的終端機（它可能已經關掉，或是在另一個 FEditor 視窗）"
                            .to_owned()
                    })?,
            ),
            None => None,
        };
        // 前綴要等知道收件者是誰才組得出來（`[from A #3 to B #5] `），所以交給各個送出的分支
        let from = from.map(|name| (name, request.from_uid.unwrap_or(0)));
        // 沒指定 --delay 就是 None：依貼上的文字長度自動決定（見 terminal::paste_delay）
        let delay = request.delay_ms.map(std::time::Duration::from_millis);
        let Some(new) = &request.new_terminal else {
            // `-t #編號`：直接用識別編號找，優先於名稱
            if let Some(id) = request.terminal_id {
                let mut terminals = self.all_terminals_mut();
                let names: Vec<String> = terminals.iter().map(|t| t.name()).collect();
                return match terminals.iter_mut().find(|t| t.uid() == id) {
                    Some(terminal) => {
                        let items = with_from_prefix(&items, from.as_ref(), &terminal.name(), id);
                        terminal
                            .send_input_delayed(&items, request.paste, delay)
                            .map(|()| String::new())
                    }
                    None if names.is_empty() => {
                        Err(format!("找不到編號 #{id} 的終端機。目前沒有終端機"))
                    }
                    None => Err(format!(
                        "找不到編號 #{id} 的終端機（可能已經關掉，或是在另一個 FEditor 視窗）。現有的終端機：{}",
                        names.join("、")
                    )),
                };
            }
            return self
                .send_to_terminal_from(
                    request.terminal.as_deref(),
                    &items,
                    from.as_ref(),
                    request.paste,
                    delay,
                )
                .map(|()| String::new());
        };
        // 已經有同名的終端機：之後 `-t 名稱` 會分不清，不開
        let wanted = new.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        if let Some(wanted) = wanted
            && self
                .all_terminals_mut()
                .iter()
                .any(|t| t.name().eq_ignore_ascii_case(wanted))
        {
            return Err(format!("已經有叫「{wanted}」的終端機"));
        }
        let dir = new.cwd.clone().filter(|d| d.is_dir());
        if let Some(cwd) = &new.cwd
            && dir.is_none()
        {
            return Err(format!("資料夾不存在：{}", cwd.display()));
        }
        let previous = self.layout.focus;
        let uid = self.open_terminal(new.shell.clone(), dir, wanted)?;
        // 新終端機開在新窗格並取得焦點；送出者在別的終端機時，不能把他的輸入焦點搶走
        self.focus_pane(previous);
        let focus_returned = self.layout.focus == previous;
        let terminal = self
            .all_terminals_mut()
            .into_iter()
            .find(|t| t.uid() == uid)
            .ok_or_else(|| "開不了終端機".to_owned())?;
        // 新終端機一誕生就帶著「要鍵盤焦點」的旗標；焦點已經還給送出者時要清掉，
        // 否則它會把 egui 的鍵盤焦點搶走，而輸入焦點窗格卻是另一個，結果誰都打不了字
        if focus_returned {
            terminal.want_focus = false;
        }
        let name = terminal.name();
        if !items.is_empty() {
            let items = with_from_prefix(&items, from.as_ref(), &name, uid);
            terminal.send_input_delayed(&items, request.paste, delay)?;
        }
        Ok(name)
    }

    /// 切到第 `idx` 個分頁（在窗格 `pane`）並把鍵盤焦點給它。
    fn show_terminal_tab(&mut self, pane: PaneId, idx: usize) {
        self.focus_pane(pane);
        self.switch_tab(idx);
        self.pending_editor_focus = true; // 作用中的是終端機，所以焦點會給終端機
    }

    /// 繞完終端機之後，回到按 Ctrl+` 之前所在的分頁。
    fn return_from_terminals(&mut self) {
        let Some((pane, idx)) = self.terminal_return.take() else {
            return;
        };
        if !self.layout.root.contains(pane) || self.is_preview(pane) {
            return;
        }
        self.focus_pane(pane);
        if idx < self.tabs.len() {
            self.switch_tab(idx);
        }
        self.pending_editor_focus = true;
    }

    /// 快捷鍵：沒有終端機就開一個；有的話焦點依序在各個終端機（畫面順序）之間循環，
    /// 繞完一圈回到原來的分頁。
    pub(crate) fn focus_terminal_shortcut(&mut self, ctx: &egui::Context) {
        let tabs = self.terminal_tabs();
        if tabs.is_empty() {
            self.new_terminal();
            return;
        }
        let here = self
            .doc
            .terminal
            .as_ref()
            .filter(|t| t.has_focus(ctx))
            .map(|_| (self.layout.focus, self.tabs.active()));
        match next_in_cycle(&tabs, here) {
            Some((pane, idx)) => {
                if here.is_none() {
                    self.terminal_return = Some((self.layout.focus, self.tabs.active()));
                }
                self.show_terminal_tab(pane, idx);
            }
            None => self.return_from_terminals(),
        }
    }

    /// 每個畫面呼叫一次：把每個終端機有沒有焦點告訴裡面的程式（見 [`TerminalPane::sync_focus`]）。
    /// 「有焦點」是指視窗在前景，而且鍵盤焦點在這個終端機上；別的窗格、背景分頁的終端機都算沒有。
    /// 收到通知（鈴聲）而視窗不在前景時，閃一下工作列。
    pub(crate) fn sync_terminal_focus(&mut self, ctx: &egui::Context) {
        let window_focused = ctx.input(|i| i.focused);
        let mut rang = false;
        if let Some(terminal) = self.doc.terminal.as_mut() {
            let focused = window_focused && terminal.has_focus(ctx);
            rang |= terminal.sync_focus(focused);
        }
        for terminal in self.tabs.terminals_mut() {
            rang |= terminal.sync_focus(false);
        }
        for set in self.layout.others.values_mut() {
            for terminal in set.terminals_mut() {
                rang |= terminal.sync_focus(false);
            }
        }
        if rang && !window_focused {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
    }

    /// shell 結束了（使用者輸入 exit）：關掉那個分頁（一個畫面處理一個）。
    pub(crate) fn reap_terminals(&mut self, ctx: &egui::Context) {
        let mut done = None;
        for id in self.layout.root.leaves() {
            let live = (id == self.layout.focus).then_some(&self.doc);
            if let Some(i) = self
                .set_ref(id)
                .and_then(|s| s.exited_terminal_tabs(live).first().copied())
            {
                done = Some((id, i));
                break;
            }
        }
        if let Some((pane, i)) = done {
            self.handle(
                crate::Action::PaneTab(pane, crate::pane_ops::TabCmd::Close(i)),
                ctx,
            );
        }
    }

    /// 作用中的分頁是終端機而且有鍵盤焦點時，把這一幀的按鍵等輸入事件從 egui 取走，送給 shell。
    /// 要在其他快捷鍵處理之前呼叫。
    pub(crate) fn terminal_input(&mut self, ctx: &egui::Context) {
        // 游標在搜尋框裡：Ctrl+F 回到搜尋框（不要變成編輯區的尋找）
        if let Some(pane) = self.doc.terminal.as_mut() {
            if pane.search.is_some()
                && ctx.memory(|m| m.has_focus(search_input_id(pane.uid)))
                && ctx.input_mut(|i| i.consume_shortcut(&crate::FIND))
            {
                pane.open_search();
            }
        }
        let ctrl_w_closes = self.settings.terminal_ctrl_w_closes;
        let Some(pane) = self.doc.terminal.as_mut().filter(|t| t.has_focus(ctx)) else {
            return;
        };
        let Some(term) = pane.term.as_ref() else {
            return;
        };
        let accesskit_target = widget_id(pane.uid).accesskit_id();
        let mut taken: Vec<egui::Event> = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let mine = match e {
                    // 外部工具（輔助功能，例如語音輸入）要求在游標處插入文字
                    egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::ReplaceSelectedText,
                        target_node,
                        ..
                    }) => *target_node == accesskit_target,
                    // 開關終端機的快捷鍵留給全域處理
                    egui::Event::Key { key, modifiers, .. }
                        if *key == TOGGLE_TERMINAL.logical_key && modifiers.command =>
                    {
                        false
                    }
                    // Ctrl+Tab、Ctrl+Shift+Tab 是切換分頁，也留給全域處理（終端機沒有對應的字元，送進去只會變成一般的 Tab）
                    egui::Event::Key {
                        key: egui::Key::Tab,
                        modifiers,
                        ..
                    } if modifiers.ctrl || modifiers.command => false,
                    // Ctrl+W 關閉分頁（設定可關掉；Shift、Alt 一起按的不算，照舊給 shell）
                    egui::Event::Key {
                        key: egui::Key::W,
                        modifiers,
                        ..
                    } if ctrl_w_closes
                        && modifiers.command
                        && !modifiers.shift
                        && !modifiers.alt =>
                    {
                        false
                    }
                    // 字級縮放（Cmd／Ctrl 加 ＋、＝、－、0）留給全域處理，調的是終端機自己的字級
                    egui::Event::Key {
                        key:
                            egui::Key::Plus | egui::Key::Equals | egui::Key::Minus | egui::Key::Num0,
                        modifiers,
                        ..
                    } if modifiers.command && !modifiers.alt => false,
                    egui::Event::Key { .. }
                    | egui::Event::Text(_)
                    | egui::Event::Copy
                    | egui::Event::Cut
                    | egui::Event::Paste(_)
                    | egui::Event::Ime(_) => true,
                    _ => false,
                };
                if mine {
                    taken.push(e.clone());
                }
                !mine
            });
        });
        let mut preedit: Option<Option<crate::editor::model::Preedit>> = None;
        let mut state = pane.preedit.clone();
        let mut open_search = false;
        let alt = ctx.input(|i| i.modifiers.alt && !i.modifiers.ctrl);
        let mode = term.mode();
        let mut out: Vec<u8> = Vec::new();
        let had_text = taken.iter().any(|e| matches!(e, egui::Event::Text(_)));
        for event in taken {
            match event {
                egui::Event::Text(text) => {
                    if text.chars().all(|c| !c.is_control()) {
                        if alt {
                            out.extend(terminal::alt_text(&text));
                        } else {
                            out.extend(text.as_bytes());
                        }
                    }
                }
                egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                    data: Some(egui::accesskit::ActionData::Value(text)),
                    ..
                }) => {
                    // 當成打字：換行等控制字元不送，免得語音輸入的文字直接執行指令
                    let text: String = text.chars().filter(|c| !c.is_control()).collect();
                    out.extend(text.as_bytes());
                }
                egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                    out.extend(text.as_bytes());
                    state = None;
                    preedit = Some(None);
                }
                egui::Event::Ime(egui::ImeEvent::Preedit {
                    text,
                    active_range_chars,
                }) => {
                    state = if text.is_empty() {
                        None
                    } else {
                        // 和編輯區一樣推算組字內的游標：左右鍵在組字文字內移動它
                        let active = match (active_range_chars, &state) {
                            (None, Some(prev)) if prev.active.is_some() => Some(0..0),
                            (active, _) => active,
                        };
                        let cursor =
                            crate::editor::model::infer_cursor(state.as_ref(), &text, &active);
                        Some(crate::editor::model::Preedit {
                            text,
                            active,
                            cursor,
                        })
                    };
                    preedit = Some(state.clone());
                }
                // Ctrl+F：和編輯區一樣開搜尋列。全螢幕程式（vim、less 這類）在執行時，Ctrl+F 還是交給程式
                egui::Event::Key {
                    key: egui::Key::F,
                    pressed: true,
                    modifiers,
                    ..
                } if (modifiers.ctrl || modifiers.command)
                    && !modifiers.shift
                    && !modifiers.alt
                    && !mode.contains(TermMode::ALT_SCREEN) =>
                {
                    open_search = true;
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    // `command` 在 Windows／Linux 是 Ctrl、在 macOS 是 Cmd。macOS 的 Ctrl+C／X／V 不是剪貼簿快捷鍵
                    // （Cmd 才是，也只有 Cmd 會產生 Copy／Cut／Paste 事件），要照一般控制字元送進去：
                    // Claude Code 靠 Ctrl+V（0x16）讀剪貼簿裡的圖片
                    let clipboard_key = modifiers.command
                        && matches!(key, egui::Key::C | egui::Key::X | egui::Key::V);
                    let alt_gr = modifiers.ctrl && modifiers.alt;
                    if !clipboard_key && !alt_gr {
                        if let Some(bytes) = terminal::encode_key(key, modifiers, mode) {
                            out.extend(bytes);
                        } else if let Some(bytes) =
                            terminal::alt_letter_fallback(key, modifiers).filter(|_| !had_text)
                        {
                            // 中文輸入法開著時 Alt+字母（例如 Claude Code 貼圖的 Alt+V）被輸入法吃掉，
                            // 只有按鍵事件、沒有文字事件；沒有文字事件跟著時由這裡補送
                            out.extend(bytes);
                        }
                    }
                }
                egui::Event::Copy => {
                    let selected = term
                        .term
                        .lock()
                        .selection_to_string()
                        .filter(|s| !s.is_empty());
                    match selected {
                        Some(s) => ctx.copy_text(s),
                        None => out.push(0x03), // 沒有選取：就是 Ctrl+C，中斷執行中的程式
                    }
                }
                egui::Event::Cut => out.push(0x18),
                egui::Event::Paste(text) => out.extend(terminal::paste_bytes(&text, mode)),
                _ => {}
            }
        }
        if !out.is_empty() {
            term.term.lock().scroll_display(Scroll::Bottom);
            term.write(out);
            pane.cursor_epoch = ctx.input(|i| i.time);
        }
        if let Some(p) = preedit {
            pane.preedit = p;
        }
        if open_search {
            pane.open_search();
        }
    }
}

/// 游標亮著、或熄著，各持續多久（秒）。
const CURSOR_BLINK_SECS: f64 = 0.53;

/// 捲出畫面的歷史裡有沒有任何看得到的字（由舊往新找，找到就停，所以大量輸出時很快）。
fn history_has_text(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
) -> bool {
    let history = grid.history_size() as i32;
    (-history..0).any(|line| {
        (0..grid.columns()).any(|col| {
            !grid[Line(line)][Column(col)].c.is_whitespace()
                && grid[Line(line)][Column(col)].c != '\0'
        })
    })
}

/// 管理員終端機開 shell 的一步，每一幀呼叫直到開好或失敗：還沒送出要求就送出（會彈出 UAC），
/// 已經送出就看有沒有結果。等待期間 `pane.elevation` 有值，畫面顯示說明。
#[cfg(windows)]
fn step_elevated(
    pane: &mut TerminalPane,
    ctx: &egui::Context,
    size: GridSize,
    cell: (u16, u16),
    env: std::collections::HashMap<String, String>,
) {
    use crate::elevated_proto::{Size, Spawn};
    if let Some((request, req_size, req_cell)) = &pane.elevation {
        let Some(outcome) = request.poll() else {
            return;
        };
        let (req_size, req_cell) = (*req_size, *req_cell);
        pane.elevation = None;
        match outcome {
            Ok((remote, pid)) => {
                match Terminal::spawn_elevated(ctx, req_size, req_cell, remote, pid) {
                    Ok(t) => {
                        if !pane.pending_input.is_empty() {
                            t.write(std::mem::take(&mut pane.pending_input));
                        }
                        pane.term = Some(t);
                    }
                    Err(e) => pane.error = Some(tf!("無法開啟 shell：{e}", e = e)),
                }
            }
            Err(e) => pane.error = Some(e),
        }
        return;
    }
    let (shell, env) = terminal::prepare_shell(&pane.shell, env);
    // helper 的 PATH 不一定和這裡一樣，所以盡量先找出程式的完整路徑
    let program = if std::path::Path::new(&shell.program).is_absolute() {
        shell.program.clone()
    } else {
        terminal::program_path(&format!("\"{}\"", shell.program))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| shell.program.clone())
    };
    let spawn = Spawn {
        program,
        args: shell.args,
        cwd: pane
            .dir
            .clone()
            .filter(|d| d.is_dir())
            .map(|d| d.to_string_lossy().into_owned()),
        env: env.into_iter().collect(),
        size: Size {
            cols: size.cols as u16,
            lines: size.lines as u16,
            cell_width: cell.0,
            cell_height: cell.1,
        },
    };
    pane.elevation = Some((crate::elevate::Request::start(ctx, spawn), size, cell));
}

#[cfg(not(windows))]
fn step_elevated(
    pane: &mut TerminalPane,
    _ctx: &egui::Context,
    _size: GridSize,
    _cell: (u16, u16),
    _env: std::collections::HashMap<String, String>,
) {
    pane.error = Some(t("只有 Windows 支援以系統管理員身分開啟終端機").to_owned());
}

/// 畫終端機的畫面（分頁列下面那一塊）；第一次畫的時候才開 shell。
pub(crate) fn draw_body(
    ui: &mut egui::Ui,
    pane: &mut TerminalPane,
    body: egui::Rect,
    opts: &TerminalOptions,
) -> Option<crate::Action> {
    let ctx = ui.ctx().clone();
    let dark = ui.visuals().dark_mode;
    let bg = ui.visuals().extreme_bg_color;
    ui.painter()
        .rect_filled(body, egui::CornerRadius::same(4), bg);
    // 管理員終端機：整個畫面外圍一圈強調色的粗框（和分頁上的盾牌、顏色一起，讓人不可能沒注意到）
    if pane.elevated {
        ui.painter().rect_stroke(
            body,
            egui::CornerRadius::same(4),
            egui::Stroke::new(3.0, admin_accent(dark)),
            egui::StrokeKind::Inside,
        );
    }
    let content = body.shrink(6.0);
    ui.set_clip_rect(content.intersect(ui.clip_rect()));
    // 一格的大小：用終端機自己的字級與字型（設定裡調整）
    let font = crate::fonts::terminal_font(&ctx, opts.font_size);
    let (cw, ch) = ctx.fonts_mut(|f| {
        (
            f.glyph_width(&font, '0').max(1.0),
            f.row_height(&font).max(1.0),
        )
    });
    let size = GridSize {
        cols: ((content.width() / cw).floor() as usize).max(2),
        lines: ((content.height() / ch).floor() as usize).max(1),
    };

    if pane.term.is_none() && pane.error.is_none() {
        // FEDITOR_TERMINAL：讓裡面的程式用 `feditor terminal send --from` 認出自己是哪個終端機（用編號，改名也不會失效）；
        // FEDITOR_INSTANCE：裡面的 `feditor` 指令要找的就是這個 FEditor（同一台機器開了不同名稱的 FEditor 時才分得清）
        let mut env = std::collections::HashMap::from([
            (crate::cli::FROM_ENV.to_owned(), pane.uid.to_string()),
            (
                "FEDITOR_INSTANCE".to_owned(),
                crate::single_instance::instance(),
            ),
        ]);
        // PATH：把 feditor 指令所在的資料夾放到最前面，裡面不必另外設定就能輸入 `feditor terminal ...`；
        // PATH 裡已經有同一個資料夾（例如使用者勾了「加入 feditor 指令」）就把既有的移到最前面，不重複
        if let Some(path) = crate::cli_command::terminal_bin_dir().and_then(|dir| {
            crate::cli_command::terminal_path(std::env::var_os("PATH").as_deref(), &dir)
        }) {
            env.insert("PATH".to_owned(), path.to_string_lossy().into_owned());
        }
        if pane.elevated {
            step_elevated(pane, &ctx, size, (cw as u16, ch as u16), env);
        } else {
            let (cell, dir) = ((cw as u16, ch as u16), pane.dir.clone());
            let spawned = match pane.command.clone() {
                Some(command) => Terminal::spawn_command(&ctx, size, cell, dir, command, env),
                None => Terminal::spawn_with_env(&ctx, size, cell, dir, &pane.shell, env),
            };
            match spawned {
                Ok(t) => {
                    if !pane.pending_input.is_empty() {
                        t.write(std::mem::take(&mut pane.pending_input));
                    }
                    pane.term = Some(t);
                }
                Err(e) => {
                    pane.error = Some(match &pane.command {
                        Some(command) => tf!("無法執行 {}：{}", command.program, e),
                        None => tf!("無法開啟 shell：{e}", e = e),
                    })
                }
            }
        }
    }
    if let Some(e) = &pane.error {
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            ui.label(egui::RichText::new(e).color(ui.visuals().error_fg_color));
        });
        return None;
    }
    // 還在等使用者按 UAC：先顯示說明（shell 要等 helper 連上才有）
    if pane.elevation.is_some() {
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            ui.label(
                egui::RichText::new(t(
                    "正在等待系統管理員權限：請在彈出的使用者帳戶控制（UAC）視窗按「是」",
                ))
                .color(admin_accent(dark)),
            );
        });
        return None;
    }
    let preedit = pane
        .preedit
        .clone()
        .unwrap_or(crate::editor::model::Preedit {
            text: String::new(),
            active: None,
            cursor: 0,
        });
    let Some(term) = pane.term.as_mut() else {
        return None;
    };
    term.resize(size, (cw as u16, ch as u16));

    // 互動：點一下取得焦點、拖曳選取、滾輪捲動
    let wid = widget_id(pane.uid);
    let resp = ui.interact(content, wid, egui::Sense::click_and_drag());
    // 向輔助功能回報「這是文字輸入框」，語音輸入等外部工具才認得出這裡能輸入
    resp.widget_info(|| egui::WidgetInfo::text_edit(true, "", "", ""));
    ctx.accesskit_node_builder(wid, |builder| {
        builder.set_role(egui::accesskit::Role::MultilineTextInput);
        builder.add_action(egui::accesskit::Action::ReplaceSelectedText);
    });
    if resp.hovered() && ctx.input(|i| i.pointer.primary_pressed()) {
        pane.want_focus = true;
    }
    if std::mem::take(&mut pane.want_focus) {
        ctx.memory_mut(|m| m.request_focus(wid));
    }
    let focused = ctx.memory(|m| m.has_focus(wid));
    if focused {
        // Tab、方向鍵、Esc 都是給 shell 的，不要讓 egui 拿去切換焦點
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                wid,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
    }
    let mode = term.mode();
    // 程式要求滑鼠回報（vim、htop 這類）時，滑鼠事件送給程式；按住 Shift 則照一般終端機的做法，仍然可以選取文字
    // 例外：按住 Ctrl 且滑鼠正指著連結時，點擊歸 FEditor（開網址），不送給程式。Claude Code、Codex 這類介面常開著滑鼠回報，
    // 不這樣的話 Ctrl＋點擊永遠到不了連結
    let shift = ctx.input(|i| i.modifiers.shift);
    let ctrl_over_link = !shift
        && mode.intersects(TermMode::MOUSE_MODE)
        && ctx.input(|i| i.modifiers.ctrl || i.modifiers.command)
        && ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|p| content.contains(*p))
            .is_some_and(|pos| {
                let g = term.term.lock();
                let grid = g.grid();
                let col = (((pos.x - content.min.x) / cw).floor().max(0.0) as usize).min(size.cols - 1);
                let row = (((pos.y - content.min.y) / ch).floor().max(0.0) as i32)
                    .min(size.lines as i32 - 1);
                link_at_cell(grid, row - grid.display_offset() as i32, col)
            });
    let report = mouse_goes_to_program(
        mode.intersects(TermMode::MOUSE_MODE),
        shift,
        ctrl_over_link,
    );
    // 拖曳選取時，滑鼠移到畫面上緣之上或下緣之下：自動往那個方向捲動（離邊緣越遠捲越快），選取區跟著延伸。
    // 滑鼠不動也要持續捲，所以要一直要求重畫；一放開滑鼠就停
    if !report
        && resp.dragged_by(egui::PointerButton::Primary)
        && !mode.contains(TermMode::ALT_SCREEN)
    {
        if let Some(pos) = resp.interact_pointer_pos() {
            let beyond = if pos.y < content.min.y {
                content.min.y - pos.y
            } else if pos.y > content.max.y {
                content.max.y - pos.y
            } else {
                0.0
            };
            if beyond != 0.0 {
                let rows_per_second = (8.0 + beyond.abs() / ch * 8.0).min(60.0);
                pane.drag_scroll_acc +=
                    rows_per_second * ctx.input(|i| i.stable_dt).min(0.1) * beyond.signum();
                let lines = pane.drag_scroll_acc.trunc() as i32;
                if lines != 0 {
                    pane.drag_scroll_acc -= lines as f32;
                    term.term.lock().scroll_display(Scroll::Delta(lines));
                }
                ctx.request_repaint();
            } else {
                pane.drag_scroll_acc = 0.0;
            }
        }
    } else {
        pane.drag_scroll_acc = 0.0;
    }
    let display_offset = term.term.lock().grid().display_offset() as i32;
    let point_at = |pos: egui::Pos2| -> (Point, Side) {
        let x = (pos.x - content.min.x) / cw;
        let col = (x.floor().max(0.0) as usize).min(size.cols - 1);
        let row =
            (((pos.y - content.min.y) / ch).floor().max(0.0) as i32).min(size.lines as i32 - 1);
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (Point::new(Line(row - display_offset), Column(col)), side)
    };
    if let Some(pos) = resp.interact_pointer_pos().filter(|_| !report) {
        if resp.drag_started_by(egui::PointerButton::Primary) {
            // egui 要等滑鼠移動超過一小段距離才算「開始拖曳」，那時的位置已經離按下去的地方有幾個像素，
            // 起點要用按下去的位置，不然最前面那個字（滑鼠指著的）會選不到
            let origin = ctx.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let (p, side) = point_at(origin);
            let mut selection = Selection::new(SelectionType::Simple, p, side);
            let (now, now_side) = point_at(pos);
            selection.update(now, now_side);
            term.term.lock().selection = Some(selection);
        } else if resp.dragged_by(egui::PointerButton::Primary) {
            let (p, side) = point_at(pos);
            if let Some(sel) = term.term.lock().selection.as_mut() {
                sel.update(p, side);
            }
        }
    }
    if resp.clicked() && !report {
        term.term.lock().selection = None;
    }
    if resp.hovered() && !report {
        let dy = ctx.input(|i| i.smooth_scroll_delta.y);
        pane.scroll_acc += dy / ch;
        let lines = pane.scroll_acc.trunc() as i32;
        if lines != 0 {
            pane.scroll_acc -= lines as f32;
            if mode.contains(TermMode::ALT_SCREEN) {
                // vim、less 這類全螢幕程式：滾輪改成方向鍵
                let key: &[u8] = if lines > 0 { b"\x1b[A" } else { b"\x1b[B" };
                for _ in 0..lines.abs() * 3 {
                    term.write(key.to_vec());
                }
            } else {
                term.term.lock().scroll_display(Scroll::Delta(lines));
            }
        }
    }

    // 滑鼠回報：按下、放開、拖曳（依程式要求的模式）與滾輪，換算成格子座標送給程式
    if report {
        let (events, mods, hover) =
            ctx.input(|i| (i.events.clone(), i.modifiers, i.pointer.hover_pos()));
        let cell_at = |pos: egui::Pos2| {
            let col = ((pos.x - content.min.x) / cw).floor().max(0.0) as usize;
            let row = ((pos.y - content.min.y) / ch).floor().max(0.0) as usize;
            (col.min(size.cols - 1), row.min(size.lines - 1))
        };
        let mut out: Vec<u8> = Vec::new();
        for e in events {
            match e {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let code = match button {
                        egui::PointerButton::Primary => 0,
                        egui::PointerButton::Middle => 1,
                        egui::PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    if pressed {
                        if !content.contains(pos) {
                            continue;
                        }
                        pane.mouse_button = Some(code);
                    } else if pane.mouse_button == Some(code) {
                        pane.mouse_button = None;
                    } else {
                        continue;
                    }
                    let (col, row) = cell_at(pos);
                    pane.last_mouse_cell = Some((col, row));
                    if let Some(bytes) =
                        terminal::encode_mouse(code, col, row, !pressed, modifiers, false, mode)
                    {
                        out.extend(bytes);
                    }
                }
                egui::Event::PointerMoved(pos) => {
                    let wants = mode.contains(TermMode::MOUSE_MOTION)
                        || (mode.contains(TermMode::MOUSE_DRAG) && pane.mouse_button.is_some());
                    if !wants || !(content.contains(pos) || pane.mouse_button.is_some()) {
                        continue;
                    }
                    let cell = cell_at(pos);
                    if pane.last_mouse_cell == Some(cell) {
                        continue;
                    }
                    pane.last_mouse_cell = Some(cell);
                    if let Some(bytes) = terminal::encode_mouse(
                        pane.mouse_button.unwrap_or(3),
                        cell.0,
                        cell.1,
                        false,
                        mods,
                        true,
                        mode,
                    ) {
                        out.extend(bytes);
                    }
                }
                _ => {}
            }
        }
        if resp.hovered() {
            pane.scroll_acc += ctx.input(|i| i.smooth_scroll_delta.y) / ch;
            let lines = pane.scroll_acc.trunc() as i32;
            if lines != 0 {
                pane.scroll_acc -= lines as f32;
                let (col, row) = hover.map_or((0, 0), cell_at);
                for _ in 0..lines.abs().min(10) {
                    if let Some(bytes) = terminal::encode_mouse(
                        if lines > 0 { 64 } else { 65 },
                        col,
                        row,
                        false,
                        mods,
                        false,
                        mode,
                    ) {
                        out.extend(bytes);
                    }
                }
            }
        }
        if !out.is_empty() {
            term.write(out);
        }
    } else {
        pane.mouse_button = None;
    }

    // 右鍵功能表：程式沒有要求滑鼠回報時（或按住 Shift，這時 `report` 也是假的）才開；
    // 程式要求滑鼠回報時，右鍵屬於程式（vim、htop、Claude Code 這類）
    let mut action: Option<crate::Action> = None;
    let mut menu_search = false;
    if !report {
        if resp.secondary_clicked() {
            pane.want_focus = true;
        }
        let cwd = term.cwd();
        resp.context_menu(|ui| {
            let selected = term.term.lock().selection_to_string().filter(|s| !s.is_empty());
            let has_selection = selected.is_some();
            let key = |k: egui::Key| {
                ui.ctx()
                    .format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, k))
            };
            let (copy_key, paste_key, find_key) = (key(egui::Key::C), key(egui::Key::V), key(egui::Key::F));
            ui.set_min_width(200.0);
            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new(t("複製")).shortcut_text(copy_key),
                )
                .clicked()
            {
                if let Some(text) = &selected {
                    ctx.copy_text(text.clone());
                }
                ui.close();
            }
            if ui
                .add(egui::Button::new(t("貼上")).shortcut_text(paste_key))
                .clicked()
            {
                // 剪貼簿內容由 eframe 讀好、下一個畫面以貼上事件送來；終端機要先拿回鍵盤焦點才收得到
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                pane.want_focus = true;
                ui.close();
            }
            if ui.button(t("全選")).clicked() {
                let mut g = term.term.lock();
                let (top, bottom, last) = (g.topmost_line(), g.bottommost_line(), g.last_column());
                let mut sel = Selection::new(SelectionType::Simple, Point::new(top, Column(0)), Side::Left);
                sel.update(Point::new(bottom, last), Side::Right);
                g.selection = Some(sel);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new(t("搜尋")).shortcut_text(find_key))
                .clicked()
            {
                menu_search = true;
                ui.close();
            }
            if ui.button(t("清除捲動歷史")).clicked() {
                let mut g = term.term.lock();
                g.grid_mut().clear_history();
                g.selection = None;
                ui.close();
            }
            if let Some(text) = &selected {
                ui.separator();
                if let Some(path) = path_from_selection(text, cwd.as_deref()) {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    if ui.button(tf!("在編輯器開啟「{}」", name)).clicked() {
                        action = Some(crate::Action::OpenLocalFile(path));
                        ui.close();
                    }
                }
                if ui.button(t("把選取的文字開在新分頁")).clicked() {
                    action = Some(crate::Action::OpenTextInTab(text.clone()));
                    ui.close();
                }
            }
        });
    }
    // 搜尋：搜尋字串改了、或過了一小段時間就重新掃描整個終端機（含歷史）；要跳到目前這一筆時把畫面捲過去
    if let Some(search) = pane.search.as_mut() {
        let changed = search.query != search.scanned_query;
        if changed
            || search
                .scanned_at
                .is_none_or(|t| t.elapsed() >= SEARCH_RESCAN)
        {
            search.matches = scan_matches(term.term.lock().grid(), &search.query);
            search.scanned_query = search.query.clone();
            search.scanned_at = Some(std::time::Instant::now());
            search.current = match (changed, search.current) {
                // 新的搜尋字串：從最新（最下面）的一筆開始
                (true, _) => search.matches.len().checked_sub(1),
                (false, Some(c)) => {
                    (!search.matches.is_empty()).then(|| c.min(search.matches.len() - 1))
                }
                (false, None) => None,
            };
            search.jump |= changed;
        }
        if std::mem::take(&mut search.jump) {
            if let Some(seg) = search
                .current
                .and_then(|c| search.matches.get(c))
                .and_then(|m| m.first())
            {
                term.term
                    .lock()
                    .scroll_to_point(Point::new(Line(seg.line), Column(seg.start_col)));
            }
        }
        ctx.request_repaint_after(SEARCH_RESCAN);
    }
    // 畫面上看得到的符合項目：列號 → （起欄, 迄欄, 是不是目前這一筆）
    let display_offset = term.term.lock().grid().display_offset() as i32;
    let mut highlights: std::collections::HashMap<i32, Vec<(usize, usize, bool)>> =
        std::collections::HashMap::new();
    if let Some(search) = pane.search.as_ref() {
        let (first, last) = (-display_offset, -display_offset + size.lines as i32 - 1);
        for (i, segs) in search.matches.iter().enumerate() {
            for s in segs.iter().filter(|s| s.line >= first && s.line <= last) {
                highlights.entry(s.line).or_default().push((
                    s.start_col,
                    s.end_col,
                    search.current == Some(i),
                ));
            }
        }
    }
    // 網址：按住 Ctrl 把滑鼠移到網址上，整段網址加底線、游標變成手指，按一下就用預設瀏覽器開啟。
    // （程式要求滑鼠回報時，滑鼠事件歸程式；按住 Shift 取消回報之後，Ctrl＋Shift＋點擊一樣可以開網址）
    let mut link_cells: std::collections::HashSet<(i32, usize)> = std::collections::HashSet::new();
    let ctrl_held = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
    if ctrl_held && !report {
        if let Some(pos) = ctx
            .input(|i| i.pointer.hover_pos())
            .filter(|p| content.contains(*p))
        {
            let (p, _) = point_at(pos);
            let (line, col) = (p.line.0, p.column.0);
            // 程式用 OSC 8 標出來的連結（文字和網址可以不一樣）優先：整段同一個連結的格子加底線，
            // 網址放在提示裡，點之前看得到真正會開哪裡
            let osc8 = {
                let g = term.term.lock();
                let grid = g.grid();
                let inside = line >= -(grid.history_size() as i32)
                    && line < grid.screen_lines() as i32
                    && col < grid.columns();
                let link = if inside {
                    grid[Line(line)][Column(col)].hyperlink()
                } else {
                    None
                };
                link.filter(|h| terminal_text::openable_link(h.uri()))
                    .map(|h| {
                        let first = -display_offset;
                        for row in first..first + size.lines as i32 {
                            for c in 0..grid.columns() {
                                if grid[Line(row)][Column(c)].hyperlink().as_ref() == Some(&h) {
                                    link_cells.insert((row, c));
                                }
                            }
                        }
                        h.uri().to_owned()
                    })
            };
            if let Some(uri) = osc8 {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                let resp = resp.clone().on_hover_text(uri.clone());
                if resp.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(uri));
                }
            }
            let glyphs = logical_containing(term.term.lock().grid(), line);
            let hovered = glyphs
                .iter()
                .position(|g| g.line == line && col >= g.col && col < g.col + g.width());
            if !link_cells.is_empty() {
                // 已經是 OSC 8 連結，不再找文字裡的網址
            } else if let Some((start, end, url)) =
                hovered.and_then(|i| terminal_text::url_at(&glyphs, i))
            {
                for g in &glyphs[start..end] {
                    for k in 0..g.width() {
                        link_cells.insert((g.line, g.col + k));
                    }
                }
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
            }
        }
    }

    // 捲軸：用 egui 的 ScrollArea 畫（和編輯區同一套樣式：平常不顯示，滑鼠靠近才浮現、移到上面會加寬），
    // 內容是「歷史加畫面」那麼高的空白，位置和終端機的捲動位置互相同步。滑鼠滾輪、拖曳內容仍由上面處理，
    // 這個 ScrollArea 只負責那條捲軸。有歷史輸出、而且不是 vim 這類全螢幕程式才有
    let (history, current_offset, has_history_text) = {
        let g = term.term.lock();
        (
            g.grid().history_size(),
            g.grid().display_offset(),
            history_has_text(g.grid()),
        )
    };
    // 歷史裡要真的有字才出現：shell 剛開的時候常會先捲出幾列空白，那不算「有更多輸出可以看」
    if history > 0 && has_history_text && !mode.contains(TermMode::ALT_SCREEN) {
        // 往下捲的距離 = 離最舊的輸出有幾列
        let want_y = (history - current_offset) as f32 * ch;
        let total_h = (history + size.lines) as f32 * ch;
        let out = ui
            .scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("terminal_scroll", pane.uid))
                    .auto_shrink([false, false])
                    .scroll_source(egui::scroll_area::ScrollSource {
                        scroll_bar: true,
                        drag: egui::scroll_area::DragScroll::Never,
                        mouse_wheel: false,
                    })
                    .vertical_scroll_offset(want_y)
                    .show(ui, |ui| {
                        ui.allocate_exact_size(
                            egui::vec2(content.width(), total_h),
                            egui::Sense::hover(),
                        );
                    })
            })
            .inner;
        // 使用者拖了捲軸：換算回終端機要往上捲幾列。
        // 只在真的拖曳捲軸時才照 ScrollArea 的位置走：輸出不斷增加時，ScrollArea 的範圍落後一個畫面，
        // 位置會被夾在舊的範圍裡，如果每一幀都照它換算，畫面就會被往上拉、停不在最底下
        let (pressed, down, pos) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
            )
        });
        let bar =
            egui::Rect::from_min_max(egui::pos2(content.max.x - 14.0, content.min.y), content.max);
        if pressed
            && pos.is_some_and(|p| bar.contains(p) && !crate::pane_ops::pointer_on_overlay(&ctx, p))
        {
            pane.scrollbar_drag = true;
        }
        if !down {
            pane.scrollbar_drag = false;
        }
        if pane.scrollbar_drag {
            let wanted = history as i32 - (out.state.clamped_offset().y / ch).round() as i32;
            let delta = wanted.clamp(0, history as i32) - current_offset as i32;
            if delta != 0 {
                term.term.lock().scroll_display(Scroll::Delta(delta));
            }
        }
    }

    // 畫格子
    let painter = ui.painter_at(content);
    let palette = Palette::new(
        ui.visuals().text_color(),
        ui.visuals().extreme_bg_color,
        crate::theme::terminal_colors(&ctx, dark),
        opts.min_contrast,
    );
    let accent = ui.visuals().selection.bg_fill;
    term.set_theme_colors(palette.theme());
    let guard = term.term.lock();
    let rc = guard.renderable_content();
    let offset = rc.display_offset as i32;
    // 格子邊界對齊實體像素：相鄰格子共用同一條邊，底色和方塊字元之間才不會出現細縫
    let ppp = ctx.pixels_per_point();
    let snap = move |v: f32| (v * ppp).round() / ppp;
    let cell_rect = |col: usize, row: i32, cells: f32| {
        let x0 = snap(content.min.x + col as f32 * cw);
        let x1 = snap(content.min.x + (col as f32 + cells) * cw);
        let y0 = snap(content.min.y + row as f32 * ch);
        let y1 = snap(content.min.y + (row as f32 + 1.0) * ch);
        egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    };
    for cell in rc.display_iter {
        let flags = cell.cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let row = cell.point.line.0 + offset;
        if row < 0 || row >= size.lines as i32 {
            continue;
        }
        let col = cell.point.column.0;
        let cells = if flags.contains(Flags::WIDE_CHAR) {
            2.0
        } else {
            1.0
        };
        let (mut fg, mut bgc) = (cell.cell.fg, cell.cell.bg);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bgc);
        }
        let selected = rc.selection.is_some_and(|s| s.contains(cell.point));
        let r = cell_rect(col, row, cells);
        // 這一格實際的底色：選取、程式指定的底色，或窗格自己的底色
        let cell_bg = if selected {
            accent
        } else {
            palette.background(bgc).unwrap_or(palette.default_bg)
        };
        if selected {
            painter.rect_filled(r, 0.0, accent);
        } else if let Some(c) = palette.background(bgc) {
            painter.rect_filled(r, 0.0, c);
        }
        if let Some(spans) = highlights.get(&cell.point.line.0) {
            for &(start, end, current) in spans {
                if col >= start && col < end {
                    let warn = ui.visuals().warn_fg_color;
                    painter.rect_filled(
                        r,
                        0.0,
                        warn.gamma_multiply(if current { 0.6 } else { 0.28 }),
                    );
                }
            }
        }
        let ch_ = cell.cell.c;
        if ch_ != ' ' && ch_ != '\0' && !flags.contains(Flags::HIDDEN) {
            let mut color = palette.foreground(fg, flags.contains(Flags::BOLD));
            if !is_graphic_glyph(ch_) {
                color = palette.readable(color, cell_bg);
            }
            if flags.contains(Flags::DIM) {
                color = color.gamma_multiply(0.6);
            }
            if let Some((parts, alpha)) = block_element(ch_) {
                // 方塊元素（U+2580–259F）不走字型，直接填滿對齊像素的矩形，Claude Code 的吉祥物才不會有縫
                let color = color.gamma_multiply(alpha);
                for (x0, y0, x1, y1) in parts {
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(
                            snap(r.min.x + r.width() * x0),
                            snap(r.min.y + r.height() * y0),
                        ),
                        egui::pos2(
                            snap(r.min.x + r.width() * x1),
                            snap(r.min.y + r.height() * y1),
                        ),
                    );
                    painter.rect_filled(rect, 0.0, color);
                }
            } else {
                // 等寬字型沒有斜體與粗體字形：斜體用 egui 的合成斜體（把字形斜切），粗體把同一個字往右偏一個實體像素
                // 再畫一次（合成粗體）；格寬都不變
                let galley = if flags.contains(Flags::ITALIC) {
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        ch_.to_string(),
                        font.clone(),
                        color,
                    );
                    job.sections[0].format.italics = true;
                    painter.layout_job(job)
                } else {
                    painter.layout_no_wrap(ch_.to_string(), font.clone(), color)
                };
                painter.galley(r.min, galley.clone(), color);
                if flags.contains(Flags::BOLD) {
                    painter.galley(r.min + egui::vec2(1.0 / ppp, 0.0), galley, color);
                }
            }
        }
        if flags.intersects(Flags::ALL_UNDERLINES) {
            // 程式用 SGR 58 指定的底線顏色優先，沒指定就用文字的顏色
            let color = cell.cell.underline_color().map_or_else(
                || palette.foreground(fg, false),
                |c| palette.foreground(c, false),
            );
            painter.extend(underline_shapes(r, flags, color));
        }
        if flags.contains(Flags::STRIKEOUT) {
            let y = r.center().y;
            painter.line_segment(
                [egui::pos2(r.min.x, y), egui::pos2(r.max.x, y)],
                egui::Stroke::new(1.0, palette.foreground(fg, false)),
            );
        }
        if link_cells.contains(&(cell.point.line.0, col)) {
            let y = r.max.y - 1.0;
            painter.line_segment(
                [egui::pos2(r.min.x, y), egui::pos2(r.max.x, y)],
                egui::Stroke::new(1.5, ui.visuals().hyperlink_color),
            );
        }
    }
    // 游標
    let cur = rc.cursor;
    let cur_row = cur.point.line.0 + offset;
    if rc.mode.contains(TermMode::SHOW_CURSOR) && cur_row >= 0 && cur_row < size.lines as i32 {
        let r = cell_rect(cur.point.column.0, cur_row, 1.0);
        let color = ui.visuals().text_color();
        // 有焦點時游標閃爍（和一般終端機一樣）；打字、送出按鍵的那一刻起先保持亮著，才看得到游標在哪
        let blink_on = {
            let elapsed = (ctx.input(|i| i.time) - pane.cursor_epoch).max(0.0);
            ((elapsed / CURSOR_BLINK_SECS) as u64) % 2 == 0
        };
        // 視窗不是作業系統的前景視窗時，不管 egui 記得的焦點在哪，都畫成空心、不閃爍
        let focused = focused && ctx.input(|i| i.focused);
        if focused {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(CURSOR_BLINK_SECS));
        }
        if focused && !blink_on {
            // 熄滅的半個週期：什麼都不畫
        } else if focused {
            match cur.shape {
                alacritty_terminal::vte::ansi::CursorShape::Beam => {
                    painter.rect_filled(
                        egui::Rect::from_min_size(r.min, egui::vec2(2.0, ch)),
                        0.0,
                        color,
                    );
                }
                alacritty_terminal::vte::ansi::CursorShape::Underline => {
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(r.min.x, r.max.y - 2.0),
                            egui::vec2(cw, 2.0),
                        ),
                        0.0,
                        color,
                    );
                }
                _ => {
                    painter.rect_filled(r, 0.0, color.gamma_multiply(0.55));
                }
            }
        } else {
            painter.rect_stroke(
                r,
                0.0,
                egui::Stroke::new(1.0, color),
                egui::StrokeKind::Inside,
            );
        }
    }
    // 輸入法：告訴系統候選字視窗要放在游標旁，組字中的字畫在游標位置（底線、蓋住底下的格子）
    if focused {
        // 程式重繪畫面時會先隱藏游標、跳到畫面底下去畫、再跳回輸入的位置才顯示（Claude Code 每個畫格都這樣）；
        // 隱藏的時候游標停的是重繪到一半的位置，組字的字與候選視窗不能跟著它跳
        let now = ctx.input(|i| i.time);
        let visible = rc.mode.contains(TermMode::SHOW_CURSOR);
        let ((ime_line, ime_col), keep) = ime_anchor(
            pane.ime_anchor,
            (cur.point.line.0, cur.point.column.0),
            visible,
            now,
        );
        pane.ime_anchor = keep;
        let start_col = ime_col.min(size.cols - 1);
        let start_row = (ime_line + offset).clamp(0, size.lines as i32 - 1);
        let mut at = cell_rect(start_col, start_row, 1.0);
        if !preedit.text.is_empty() {
            let text_color = ui.visuals().text_color();
            // 組字的字照格子排：寬字佔兩格，超過右邊界就換到下一列；排不下時整段往上靠，讓最後一列留在畫面內
            let mut rows: Vec<(usize, String)> = vec![(start_col, String::new())];
            let mut col = start_col;
            // 插入點在哪一列、該列第幾個字之前（左右鍵會移動它）
            let mut caret: Option<(usize, usize)> = None;
            for (idx, c) in preedit.text.chars().enumerate() {
                let w = if ctx.fonts_mut(|f| f.glyph_width(&font, c)) > cw * 1.5 {
                    2
                } else {
                    1
                };
                if col + w > size.cols && col > 0 {
                    rows.push((0, String::new()));
                    col = 0;
                }
                if idx == preedit.cursor {
                    caret = Some((rows.len() - 1, rows.last().unwrap().1.chars().count()));
                }
                rows.last_mut().unwrap().1.push(c);
                col += w;
            }
            let caret = caret.unwrap_or((rows.len() - 1, rows.last().unwrap().1.chars().count()));
            let shift = (start_row + rows.len() as i32 - size.lines as i32).max(0);
            let stroke = egui::Stroke::new(1.0, text_color);
            for (i, (from, line)) in rows.iter().enumerate() {
                let row = start_row + i as i32 - shift;
                let galley = painter.layout_no_wrap(line.clone(), font.clone(), text_color);
                let origin = cell_rect(*from, row, 1.0).min;
                let box_ =
                    egui::Rect::from_min_size(origin, egui::vec2(galley.size().x.max(cw), ch));
                painter.rect_filled(box_, 0.0, ui.visuals().extreme_bg_color);
                painter.galley(origin, galley.clone(), text_color);
                let y = box_.max.y - 1.0;
                painter.line_segment(
                    [
                        egui::pos2(box_.min.x, y),
                        egui::pos2(box_.min.x + galley.size().x, y),
                    ],
                    stroke,
                );
                if i == caret.0 {
                    // 組字中的插入點：畫在輸入法目前的位置，候選視窗也跟著它走
                    let before: String = line.chars().take(caret.1).collect();
                    let x = box_.min.x
                        + painter
                            .layout_no_wrap(before, font.clone(), text_color)
                            .size()
                            .x;
                    at = egui::Rect::from_min_size(egui::pos2(x, origin.y), egui::vec2(cw, ch));
                    painter.rect_filled(
                        egui::Rect::from_min_size(egui::pos2(x, origin.y), egui::vec2(2.0, ch)),
                        0.0,
                        text_color,
                    );
                }
            }
        }
        ui.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Terminal,
                rect: content,
                cursor_rect: at,
                should_interrupt_composition: false,
            });
        });
    }
    // 搜尋列
    let uid = pane.uid;
    let mut close_search = false;
    if let Some(search) = pane.search.as_mut() {
        let bar = egui::Rect::from_min_size(
            egui::pos2(content.max.x - 360.0, content.min.y + 2.0),
            egui::vec2(356.0, 30.0),
        );
        let bar = bar.intersect(content.expand(-2.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let input = ui.add(
                            egui::TextEdit::singleline(&mut search.query)
                                .id(search_input_id(uid))
                                .desired_width(150.0)
                                .hint_text(t("在終端機中搜尋")),
                        );
                        if std::mem::take(&mut search.focus_input) {
                            input.request_focus();
                        }
                        let count = match (search.current, search.matches.len()) {
                            (_, 0) if search.query.is_empty() => String::new(),
                            (_, 0) => t("沒有符合").to_owned(),
                            (Some(c), n) => format!("{}/{}", c + 1, n),
                            (None, n) => format!("0/{n}"),
                        };
                        ui.label(egui::RichText::new(count).weak());
                        if crate::icons::small_button(
                            ui,
                            crate::Icon::ChevronUp,
                            t("較早的符合項目（Enter）"),
                            true,
                        )
                        .clicked()
                        {
                            search.step(true);
                        }
                        if crate::icons::small_button(
                            ui,
                            crate::Icon::ChevronDown,
                            t("較新的符合項目（Shift+Enter）"),
                            true,
                        )
                        .clicked()
                        {
                            search.step(false);
                        }
                        if crate::icons::small_button(
                            ui,
                            crate::Icon::Close,
                            t("關閉搜尋（Esc）"),
                            true,
                        )
                        .clicked()
                        {
                            close_search = true;
                        }
                        // Enter 找下一筆（Shift+Enter 反方向），Esc 關閉；輸入框按 Enter 或 Esc 會失去焦點，要再要回來
                        if input.lost_focus() {
                            let (enter, esc, shift) = ui.input(|i| {
                                (
                                    i.key_pressed(egui::Key::Enter),
                                    i.key_pressed(egui::Key::Escape),
                                    i.modifiers.shift,
                                )
                            });
                            if esc {
                                close_search = true;
                            } else if enter {
                                search.step(!shift);
                                input.request_focus();
                            }
                        }
                    });
                });
        });
    }
    if close_search {
        pane.search = None;
        pane.want_focus = true;
    }
    if menu_search {
        // 同 `TerminalPane::open_search`（`term` 還借著 `pane`，不能呼叫整個 pane 的方法）
        pane.search.get_or_insert_with(Search::default).focus_input = true;
    }
    action
}

/// 選取的文字如果是一個存在的檔案或資料夾路徑就回傳它：相對路徑相對於終端機目前的資料夾，
/// 可以帶引號，也認得編譯器輸出常見的 `路徑:行` 與 `路徑:行:欄` 後綴（只開檔案，不跳到那一行）。
fn path_from_selection(text: &str, cwd: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let text = text.trim().trim_matches(['"', '\'', '`']).trim();
    if text.is_empty() || text.contains('\n') || text.len() > 1024 {
        return None;
    }
    let mut candidate = text;
    for _ in 0..3 {
        let path = std::path::Path::new(candidate);
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd?.join(path)
        };
        if full.exists() {
            return Some(full);
        }
        // 拿掉結尾的「:數字」再試（最多兩個：行與欄）
        match candidate.rsplit_once(':') {
            Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => {
                candidate = head;
            }
            _ => return None,
        }
    }
    None
}
/// WCAG 相對亮度。
fn luminance(c: Color32) -> f32 {
    let channel = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// WCAG 對比度（1～21）。
fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// 方塊、表格線、點字、Powerline 符號這類「圖形字元」：程式常刻意讓前景色和底色接近來拼出圖案
///（進度條、狀態列的三角形接縫），調整它們的顏色會破壞圖案，所以不做對比度保護。
fn is_graphic_glyph(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x2800..=0x28FF | 0xE0B0..=0xE0BF)
}

/// 方塊元素（U+2580–259F）要填滿的範圍，以格子為 1 的比例（x0, y0, x1, y1），以及透明度（陰影字元 ░▒▓ 用）。
fn block_element(c: char) -> Option<(Vec<(f32, f32, f32, f32)>, f32)> {
    let n = c as u32;
    let rects = match n {
        0x2580 => vec![(0.0, 0.0, 1.0, 0.5)],
        0x2581..=0x2588 => vec![(0.0, 1.0 - (n - 0x2580) as f32 / 8.0, 1.0, 1.0)],
        0x2589..=0x258F => vec![(0.0, 0.0, (0x2590 - n) as f32 / 8.0, 1.0)],
        0x2590 => vec![(0.5, 0.0, 1.0, 1.0)],
        0x2591..=0x2593 => return Some((vec![(0.0, 0.0, 1.0, 1.0)], (n - 0x2590) as f32 * 0.25)),
        0x2594 => vec![(0.0, 0.0, 1.0, 0.125)],
        0x2595 => vec![(0.875, 0.0, 1.0, 1.0)],
        0x2596..=0x259F => {
            // 四個象限：左上、右上、左下、右下
            let mask: [bool; 4] = match n {
                0x2596 => [false, false, true, false],
                0x2597 => [false, false, false, true],
                0x2598 => [true, false, false, false],
                0x2599 => [true, false, true, true],
                0x259A => [true, false, false, true],
                0x259B => [true, true, true, false],
                0x259C => [true, true, false, true],
                0x259D => [false, true, false, false],
                0x259E => [false, true, true, false],
                _ => [false, true, true, true],
            };
            let quads = [
                (0.0, 0.0, 0.5, 0.5),
                (0.5, 0.0, 1.0, 0.5),
                (0.0, 0.5, 0.5, 1.0),
                (0.5, 0.5, 1.0, 1.0),
            ];
            quads
                .iter()
                .zip(mask)
                .filter(|(_, on)| *on)
                .map(|(q, _)| *q)
                .collect()
        }
        _ => return None,
    };
    Some((rects, 1.0))
}

/// 一格的底線：單線、雙線、波浪、點線、虛線（SGR 4、4:2、4:3、4:4、4:5；`vte` 把 SGR 21 當成取消粗體，不是雙底線）。`rect` 是這一格（或寬字元的兩格）。
/// 波浪線每格剛好一個週期，起點與終點都在中線上，相鄰的格子接起來是連續的波。
fn underline_shapes(rect: egui::Rect, flags: Flags, color: Color32) -> Vec<egui::Shape> {
    use egui::{Shape, Stroke, pos2};
    let stroke = Stroke::new(1.0, color);
    let y = rect.max.y - 1.0;
    let flat = [pos2(rect.min.x, y), pos2(rect.max.x, y)];
    if flags.contains(Flags::UNDERCURL) {
        let steps = (rect.width().ceil() as usize).max(4);
        let mid = rect.max.y - 2.0;
        let amplitude = (rect.height() / 12.0).clamp(0.8, 1.6);
        let wave = (0..=steps)
            .map(|i| {
                let t = i as f32 / steps as f32;
                pos2(
                    rect.min.x + rect.width() * t,
                    mid + amplitude * (t * std::f32::consts::TAU).sin(),
                )
            })
            .collect();
        vec![Shape::line(wave, stroke)]
    } else if flags.contains(Flags::DOUBLE_UNDERLINE) {
        vec![
            Shape::line_segment(flat, stroke),
            Shape::line_segment(
                [pos2(rect.min.x, y - 2.0), pos2(rect.max.x, y - 2.0)],
                stroke,
            ),
        ]
    } else if flags.contains(Flags::DOTTED_UNDERLINE) {
        Shape::dotted_line(&flat, color, 2.0, 0.5)
    } else if flags.contains(Flags::DASHED_UNDERLINE) {
        Shape::dashed_line(&flat, stroke, 3.0, 2.0)
    } else {
        vec![Shape::line_segment(flat, stroke)]
    }
}

/// 終端機的顏色：16 色來自配色方案，256 色的其餘部分（色立方與灰階）是標準色，真彩色原樣畫。
struct Palette {
    default_fg: Color32,
    /// 預設背景（窗格的底色）。反相的格子，前景要用它。
    default_bg: Color32,
    /// ANSI 0–15，來自目前的配色方案（見 scheme::Scheme::terminal_colors）。
    ansi: [Color32; 16],
    /// 文字和底色的最低對比度；1 以下表示不調整。
    min_contrast: f32,
}

impl Palette {
    fn new(
        default_fg: Color32,
        default_bg: Color32,
        ansi: [Color32; 16],
        min_contrast: f32,
    ) -> Self {
        Self {
            default_fg,
            default_bg,
            ansi,
            min_contrast,
        }
    }

    fn ansi(&self, i: usize) -> Color32 {
        self.ansi[i]
    }

    /// 這份配色，給程式問顏色（OSC 4／10／11／12）時回答用。
    fn theme(&self) -> terminal::ThemeColors {
        let rgb = |c: Color32| alacritty_terminal::vte::ansi::Rgb {
            r: c.r(),
            g: c.g(),
            b: c.b(),
        };
        terminal::ThemeColors {
            fg: rgb(self.default_fg),
            bg: rgb(self.default_bg),
            cursor: rgb(self.default_fg),
            ansi: self.ansi.map(rgb),
        }
    }

    /// 最低對比度保護：前景和它所在的底色對比不到 [`MIN_CONTRAST`] 時，把前景往能拉開差距的方向（底色亮就往黑、
    /// 底色暗就往白）一步步調整，直到夠為止；調不到（例如前景和底色一樣）就直接用黑或白。
    /// 對比夠的顏色原封不動，所以多數輸出不受影響。
    fn readable(&self, fg: Color32, bg: Color32) -> Color32 {
        if self.min_contrast <= 1.0 || contrast(fg, bg) >= self.min_contrast {
            return fg;
        }
        let target = if luminance(bg) > 0.5 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
            let c = Color32::from_rgb(
                mix(fg.r(), target.r()),
                mix(fg.g(), target.g()),
                mix(fg.b(), target.b()),
            );
            if contrast(c, bg) >= self.min_contrast {
                return c;
            }
        }
        target
    }
    fn indexed(&self, i: usize) -> Color32 {
        match i {
            0..=15 => self.ansi(i),
            16..=231 => {
                let n = i - 16;
                let level = |v: usize| [0u8, 95, 135, 175, 215, 255][v];
                Color32::from_rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
            }
            _ => {
                let v = (8 + 10 * (i.min(255) - 232)) as u8;
                Color32::from_gray(v)
            }
        }
    }

    /// 前景色。粗體的 8 色用亮色版本（和多數終端機一樣）。
    fn foreground(&self, c: Color, bold: bool) -> Color32 {
        match c {
            Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
            Color::Indexed(i) => self.indexed(if bold && i < 8 {
                i as usize + 8
            } else {
                i as usize
            }),
            Color::Named(n) => match n {
                NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => {
                    self.default_fg
                }
                NamedColor::DimForeground => self.default_fg.gamma_multiply(0.6),
                NamedColor::Background => self.default_bg,
                other => {
                    let i = other as usize;
                    match i {
                        0..=7 => self.ansi(if bold { i + 8 } else { i }),
                        8..=15 => self.ansi(i),
                        // DimBlack…DimWhite（259～266）：對應的暗色
                        259..=266 => self.ansi(i - 259).gamma_multiply(0.6),
                        _ => self.default_fg,
                    }
                }
            },
        }
    }

    /// 背景色；預設背景回傳 `None`（用窗格自己的底色，不另外畫）。
    fn background(&self, c: Color) -> Option<Color32> {
        match c {
            Color::Spec(rgb) => Some(Color32::from_rgb(rgb.r, rgb.g, rgb.b)),
            Color::Indexed(i) => Some(self.indexed(i as usize)),
            Color::Named(NamedColor::Background) => None,
            Color::Named(n) => {
                let i = n as usize;
                match i {
                    0..=15 => Some(self.ansi(i)),
                    259..=266 => Some(self.ansi(i - 259).gamma_multiply(0.6)),
                    // 前景色當背景（反相之後的預設前景）
                    _ => Some(self.default_fg),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_selected_path_opens_only_when_it_exists_and_ignores_quotes_and_line_suffixes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.rs");
        std::fs::write(&file, "fn main() {}").unwrap();
        let cwd = Some(dir.path());
        assert_eq!(path_from_selection("main.rs", cwd), Some(file.clone()));
        assert_eq!(path_from_selection("  \"main.rs\"  ", cwd), Some(file.clone()), "引號與空白");
        assert_eq!(path_from_selection("main.rs:12", cwd), Some(file.clone()), "路徑:行");
        assert_eq!(path_from_selection("main.rs:12:5", cwd), Some(file.clone()), "路徑:行:欄");
        assert_eq!(path_from_selection(file.to_str().unwrap(), None), Some(file.clone()), "絕對路徑不需要 cwd");
        assert_eq!(path_from_selection("missing.rs", cwd), None);
        assert_eq!(path_from_selection("main.rs", None), None, "相對路徑沒有 cwd 就不知道在哪");
        assert_eq!(path_from_selection("two\nlines", cwd), None);
        assert_eq!(path_from_selection("   ", cwd), None);
    }
    use super::*;
    use crate::settings::DEFAULT_TERMINAL_MIN_CONTRAST as MIN_CONTRAST;
    use alacritty_terminal::vte::ansi::Rgb;

    #[test]
    fn the_from_prefix_names_both_sender_and_receiver() {
        use crate::cli::SendItem::{Key, Text};
        let from = ("Dev".to_owned(), 3);
        // 第一項是文字：前綴接在它前面
        assert_eq!(
            with_from_prefix(&[Text("hi".into()), Key("Enter".into())], Some(&from), "Review", 5),
            vec![Text("[from Dev #3 to Review #5] hi".into()), Key("Enter".into())]
        );
        // 第一項不是文字（例如 -e 排在前面）：前綴自成一項放最前面
        assert_eq!(
            with_from_prefix(&[Key("Enter".into())], Some(&from), "Review", 5),
            vec![Text("[from Dev #3 to Review #5] ".into()), Key("Enter".into())]
        );
        // 沒有 --from：原樣
        assert_eq!(
            with_from_prefix(&[Text("hi".into())], None, "Review", 5),
            vec![Text("hi".into())]
        );
    }

    #[test]
    fn ime_stays_at_the_last_shown_cursor_while_the_app_redraws_with_the_cursor_hidden() {
        // 游標顯示：就是游標，並記下來
        let (at, kept) = ime_anchor(None, (24, 8), true, 10.0);
        assert_eq!(at, (24, 8));
        // 重繪到一半：游標藏起來、停在畫面底下 → 沿用剛才輸入框裡的位置，不能跳到左下角
        let (at, kept) = ime_anchor(kept, (28, 0), false, 10.02);
        assert_eq!(at, (24, 8));
        let (at, kept) = ime_anchor(kept, (26, 3), false, 10.04);
        assert_eq!(at, (24, 8));
        // 重繪完游標回到輸入框（輸入了一個字，右移一格）
        let (at, kept) = ime_anchor(kept, (24, 9), true, 10.06);
        assert_eq!(at, (24, 9));
        // 一直藏著（程式自己畫游標）超過一秒：用游標目前的位置，不沿用過期的
        let (at, _) = ime_anchor(kept, (3, 5), false, 11.5);
        assert_eq!(at, (3, 5));
        // 從來沒顯示過：用游標目前的位置
        assert_eq!(ime_anchor(None, (3, 5), false, 0.0).0, (3, 5));
    }

    #[test]
    fn palette_maps_named_indexed_and_true_colors() {
        let p = Palette::new(
            Color32::WHITE,
            Color32::BLACK,
            crate::scheme::default_for(true).terminal_colors(),
            MIN_CONTRAST,
        );
        assert_eq!(
            p.foreground(Color::Spec(Rgb { r: 1, g: 2, b: 3 }), false),
            Color32::from_rgb(1, 2, 3)
        );
        assert_eq!(
            p.foreground(Color::Named(NamedColor::Foreground), false),
            Color32::WHITE
        );
        assert_eq!(
            p.foreground(Color::Named(NamedColor::Background), false),
            Color32::BLACK,
            "反相後的前景是窗格底色"
        );
        assert_eq!(
            p.foreground(Color::Named(NamedColor::Red), false),
            p.ansi(1)
        );
        assert_eq!(
            p.foreground(Color::Named(NamedColor::Red), true),
            p.ansi(9),
            "粗體用亮色"
        );
        assert_eq!(p.foreground(Color::Indexed(2), false), p.ansi(2));
        // 6×6×6 色立方與灰階
        assert_eq!(p.indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(p.indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(p.indexed(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(p.indexed(232), Color32::from_gray(8));
        assert_eq!(p.indexed(255), Color32::from_gray(238));
        // 最低對比度可以關掉（1 以下）：低對比的文字就原樣畫
        let off = Palette::new(
            Color32::WHITE,
            Color32::BLACK,
            crate::scheme::default_for(true).terminal_colors(),
            1.0,
        );
        let dim = Color32::from_rgb(0x20, 0x20, 0x20);
        assert_eq!(off.readable(dim, Color32::BLACK), dim);
        // 預設背景不畫
        assert_eq!(p.background(Color::Named(NamedColor::Background)), None);
        assert!(p.background(Color::Named(NamedColor::Blue)).is_some());
    }

    #[test]
    fn sgr_sequences_reach_the_grid_as_colors_the_palette_can_draw() {
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let size = GridSize { cols: 20, lines: 3 };
        let mut term = alacritty_terminal::Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, b"\x1b[31mR\x1b[0m\x1b[44;97mB\x1b[0m\x1b[38;2;255;128;0mT\x1b[0m\x1b[38;5;196mI\x1b[0m\x1b[1;32mG\x1b[0mN");
        let p = Palette::new(
            Color32::BLACK,
            Color32::WHITE,
            crate::scheme::default_for(false).terminal_colors(),
            MIN_CONTRAST,
        );
        let cell = |c: usize| term.grid()[Line(0)][Column(c)].clone();
        let (r, b, t, i, g, n) = (cell(0), cell(1), cell(2), cell(3), cell(4), cell(5));
        assert_ne!(p.foreground(r.fg, false), Color32::BLACK, "紅字 {:?}", r.fg);
        assert!(p.background(b.bg).is_some(), "藍底 {:?}", b.bg);
        assert_eq!(p.foreground(b.fg, false), p.ansi(15), "亮白字 {:?}", b.fg);
        assert_eq!(
            p.foreground(t.fg, false),
            Color32::from_rgb(255, 128, 0),
            "真彩色 {:?}",
            t.fg
        );
        assert_eq!(
            p.foreground(i.fg, false),
            Color32::from_rgb(255, 0, 0),
            "256 色 {:?}",
            i.fg
        );
        assert_ne!(
            p.foreground(g.fg, g.flags.contains(Flags::BOLD)),
            Color32::BLACK,
            "粗體綠 {:?}",
            g.fg
        );
        assert_eq!(
            p.foreground(n.fg, false),
            Color32::BLACK,
            "沒設顏色的字用預設前景"
        );
    }

    #[test]
    fn italic_underline_styles_and_underline_color_reach_the_grid() {
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::{Color, Processor, Rgb, StdSyncHandler};
        let size = GridSize { cols: 20, lines: 3 };
        let mut term = alacritty_terminal::Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        // 斜體、單線、雙線（4:2）、波浪（4:3）、點線（4:4）、虛線（4:5），最後是帶底線顏色（58;2;r;g;b）的波浪
        parser.advance(&mut term, b"\x1b[3mI\x1b[0m\x1b[4mU\x1b[0m\x1b[4:2mD\x1b[0m\x1b[4:3mC\x1b[0m\x1b[4:4mO\x1b[0m\x1b[4:5mH\x1b[0m\x1b[4:3;58;2;255;0;0mR\x1b[0m");
        let flags = |c: usize| term.grid()[Line(0)][Column(c)].flags;
        assert!(flags(0).contains(Flags::ITALIC));
        assert!(flags(1).contains(Flags::UNDERLINE));
        assert!(flags(2).contains(Flags::DOUBLE_UNDERLINE));
        assert!(flags(3).contains(Flags::UNDERCURL));
        assert!(flags(4).contains(Flags::DOTTED_UNDERLINE));
        assert!(flags(5).contains(Flags::DASHED_UNDERLINE));
        assert_eq!(
            term.grid()[Line(0)][Column(6)].underline_color(),
            Some(Color::Spec(Rgb { r: 255, g: 0, b: 0 }))
        );
        assert_eq!(term.grid()[Line(0)][Column(3)].underline_color(), None);
    }

    #[test]
    fn each_underline_style_draws_its_own_shapes_inside_the_cell() {
        let r = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(9.0, 18.0));
        let shapes = |flags: Flags| underline_shapes(r, flags, Color32::RED);
        assert_eq!(shapes(Flags::UNDERLINE).len(), 1);
        assert_eq!(shapes(Flags::DOUBLE_UNDERLINE).len(), 2);
        assert!(shapes(Flags::DOTTED_UNDERLINE).len() > 1, "點線是一串點");
        assert!(shapes(Flags::DASHED_UNDERLINE).len() > 1, "虛線是好幾段");
        // 波浪線：一條折線，兩端在同一高度（相鄰格子才接得起來），中間有起伏，而且都在格子裡
        let curl = shapes(Flags::UNDERCURL);
        assert_eq!(curl.len(), 1);
        let egui::Shape::Path(line) = &curl[0] else {
            panic!("波浪線應該是一條折線")
        };
        let (first, last) = (line.points[0], *line.points.last().unwrap());
        assert!((first.y - last.y).abs() < 1e-3, "{first:?} {last:?}");
        assert!(
            line.points.iter().any(|p| (p.y - first.y).abs() > 0.5),
            "要有起伏"
        );
        assert!(
            line.points.iter().all(|p| r.expand(0.01).contains(*p)),
            "不能畫出格子"
        );
        // 單線的位置沒變：最下面一列像素
        let egui::Shape::LineSegment { points, .. } = &shapes(Flags::UNDERLINE)[0] else {
            panic!()
        };
        assert_eq!(points[0].y, r.max.y - 1.0);
    }

    #[test]
    fn low_contrast_text_is_pushed_toward_readable_and_good_text_is_untouched() {
        let dark_bg = Color32::from_rgb(0x1e, 0x1e, 0x1e);
        let light_bg = Color32::from_rgb(0xfa, 0xfa, 0xfa);
        let dark = Palette::new(
            Color32::WHITE,
            dark_bg,
            crate::scheme::default_for(true).terminal_colors(),
            MIN_CONTRAST,
        );
        let light = Palette::new(
            Color32::BLACK,
            light_bg,
            crate::scheme::default_for(false).terminal_colors(),
            MIN_CONTRAST,
        );
        // 對比夠的原封不動
        let fine = Color32::from_rgb(0xdd, 0xdd, 0xdd);
        assert_eq!(dark.readable(fine, dark_bg), fine);
        // 深色底上的深灰字：變亮到夠為止
        let dim = Color32::from_rgb(0x30, 0x30, 0x30);
        let fixed = dark.readable(dim, dark_bg);
        assert!(
            contrast(fixed, dark_bg) >= MIN_CONTRAST && luminance(fixed) > luminance(dim),
            "{fixed:?}"
        );
        // 淺色底上的淺黃字：變暗，而且盡量保留色相（不是直接變黑）
        let yellow = Color32::from_rgb(0xf5, 0xf5, 0x43);
        let fixed = light.readable(yellow, light_bg);
        assert!(
            contrast(fixed, light_bg) >= MIN_CONTRAST && luminance(fixed) < luminance(yellow),
            "{fixed:?}"
        );
        assert!(
            fixed.r() > fixed.b() && fixed.g() > fixed.b(),
            "黃色調暗之後還是偏黃 {fixed:?}"
        );
        // 前景和底色一模一樣：往對比的方向拉到剛好夠（淡灰），不會是整片消失
        assert!(contrast(dark.readable(dark_bg, dark_bg), dark_bg) >= MIN_CONTRAST);
        assert!(contrast(light.readable(light_bg, light_bg), light_bg) >= MIN_CONTRAST);
    }

    #[test]
    fn focus_reports_are_the_standard_sequences() {
        assert_eq!(terminal::focus_report(true), b"\x1b[I");
        assert_eq!(terminal::focus_report(false), b"\x1b[O");
    }

    /// 真的開 PowerShell：程式要求焦點回報（`?1004h`）並響鈴（Codex CLI 的通知方式）。
    /// 沒有焦點：記下通知、告訴程式失去焦點；回到這個終端機：清掉通知、告訴程式取得焦點。
    #[test]
    fn a_bell_while_unfocused_marks_the_tab_and_focus_changes_are_reported_to_the_program() {
        if !cfg!(windows)
            || !crate::terminal::shells_for(
                true,
                &|k| std::env::var(k).ok(),
                &|e| {
                    std::env::var_os("PATH")
                        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(e).is_file()))
                },
                &|_| false,
                "",
            )
            .iter()
            .any(|s| s.command.starts_with("pwsh"))
        {
            return;
        }
        let ctx = egui::Context::default();
        let shell = "pwsh -NoLogo -NoProfile";
        let mut pane = TerminalPane::new(None, 1, shell.to_owned());
        pane.term = Some(
            Terminal::spawn(
                &ctx,
                GridSize {
                    cols: 80,
                    lines: 24,
                },
                (8, 16),
                None,
                shell,
            )
            .expect("開不了 pwsh"),
        );
        // 沒有鈴聲：就算沒有焦點也不記通知。Windows 的 PowerShell 不用等程式要求，焦點一變就回報
        assert!(!pane.sync_focus(false));
        assert!(!pane.has_attention());
        assert_eq!(
            pane.app_thinks_focused,
            !cfg!(windows),
            "Windows 上 PowerShell 無條件回報焦點"
        );
        pane.sync_focus(true);
        // 程式要求焦點回報，然後響鈴
        let wait = |what: &str, done: &mut dyn FnMut() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while std::time::Instant::now() < deadline && !done() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(done(), "{what}");
        };
        let term_mode = |pane: &TerminalPane| pane.term.as_ref().unwrap().mode();
        pane.term
            .as_ref()
            .unwrap()
            .write(b"[Console]::Write([char]27 + '[?1004h' + [char]7)\r\n".to_vec());
        wait("程式要求焦點回報", &mut || {
            term_mode(&pane).contains(TermMode::FOCUS_IN_OUT)
        });
        // 鈴聲緊接在要求之後，等它到
        let mut rang = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !rang && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
            rang = pane.sync_focus(false);
        }
        assert!(rang, "沒有焦點時收到鈴聲");
        assert!(pane.has_attention(), "分頁標籤要標出來");
        assert!(
            !pane.tab_title().contains('●'),
            "● 是檔案的未儲存標記，通知改畫鈴鐺"
        );
        assert!(!pane.app_thinks_focused, "程式要被告知失去焦點");
        // 回到這個終端機：清掉通知，告訴程式取得焦點
        assert!(!pane.sync_focus(true));
        assert!(!pane.has_attention());
        assert!(pane.app_thinks_focused);
    }

    /// 真的開 PowerShell：程式送 OSC 9（通知）和 OSC 9;9（目前資料夾），這些 alacritty_terminal 不處理，
    /// 要靠 pty_tap 從原始輸出撈出來。`-Command` 自己有指定時我們不加回報資料夾的啟動指令，所以資料夾只可能來自 OSC。
    #[test]
    fn osc_notifications_and_folder_reports_survive_a_real_conpty() {
        if !cfg!(windows) || !crate::terminal::exists_in_path("pwsh.exe") {
            return;
        }
        let ctx = egui::Context::default();
        let shell = "pwsh -NoLogo -NoProfile -NoExit -Command \"[Console]::Write([char]27 + ']9;9;C:/Windows' + [char]7 + [char]27 + ']9;build done' + [char]7)\"";
        let term = Terminal::spawn(
            &ctx,
            GridSize {
                cols: 80,
                lines: 24,
            },
            (8, 16),
            None,
            shell,
        )
        .expect("開不了 pwsh");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let (mut rang, mut cwd) = (false, None);
        while std::time::Instant::now() < deadline && !(rang && cwd.is_some()) {
            std::thread::sleep(std::time::Duration::from_millis(50));
            rang |= term.take_bell();
            cwd = term.cwd();
        }
        assert!(rang, "OSC 9 通知要當成鈴聲（ConPTY 有沒有把它放行？）");
        assert_eq!(
            cwd.as_deref(),
            Some(std::path::Path::new("C:/Windows")),
            "OSC 9;9 回報的資料夾"
        );
    }

    /// 真的開 PowerShell，從 egui 的按鍵事件一路送進去：終端機有焦點時按 Esc，要送 ESC 給 shell，
    /// 而且焦點不能被 egui 拿去（PSReadLine 的 Esc 是清掉整行輸入）。
    #[test]
    fn escape_reaches_a_real_shell_and_keeps_the_terminal_focused() {
        if !cfg!(windows) || !crate::terminal::exists_in_path("pwsh.exe") {
            return;
        }
        let mut app = crate::App::new(None, crate::settings::Settings::default());
        let shell = "pwsh -NoLogo -NoProfile";
        let pane = TerminalPane::new(None, 1, shell.to_owned());
        let id = widget_id(pane.uid);
        app.doc.terminal = Some(Box::new(pane));
        let ctx = egui::Context::default();
        let clock = std::cell::Cell::new(0.0);
        let frame = |app: &mut crate::App, events: Vec<egui::Event>| {
            clock.set(clock.get() + 0.016);
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 400.0),
            ));
            raw.events = events;
            raw.time = Some(clock.get());
            raw.focused = true; // 真的使用時視窗有焦點
            let mut output = ctx.run_ui(raw, |ui| {
                app.terminal_input(ctx_of(ui));
                let body = ui.max_rect();
                let opts = TerminalOptions::from_settings(&crate::settings::Settings::default());
                if let Some(t) = app.doc.terminal.as_mut() {
                    draw_body(ui, t, body, &opts);
                }
            });
            output.textures_delta.clear();
        };
        fn ctx_of(ui: &egui::Ui) -> &egui::Context {
            ui.ctx()
        }
        let screen = |app: &crate::App| -> String {
            let term = app.doc.terminal.as_ref().unwrap().term.as_ref().unwrap();
            let g = term.term.lock();
            let grid = g.grid();
            (0..grid.screen_lines() as i32)
                .map(|l| {
                    (0..grid.columns())
                        .map(|c| grid[Line(l)][Column(c)].c)
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let wait = |app: &mut crate::App,
                    what: &str,
                    events: &dyn Fn() -> Vec<egui::Event>,
                    done: &dyn Fn(&crate::App) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut first = true;
            while std::time::Instant::now() < deadline && !done(app) {
                frame(
                    app,
                    if std::mem::take(&mut first) {
                        events()
                    } else {
                        vec![]
                    },
                );
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(done(app), "{what}\n{}", screen(app));
        };
        let key = |k: egui::Key| {
            vec![egui::Event::Key {
                key: k,
                physical_key: Some(k),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        frame(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        wait(&mut app, "第一個提示字元", &Vec::new, &|a| {
            screen(a).contains("PS ") || screen(a).contains("➜")
        });
        wait(
            &mut app,
            "打進去的字",
            &|| vec![egui::Event::Text("abcxyz".into())],
            &|a| screen(a).contains("abcxyz"),
        );
        wait(
            &mut app,
            "按 Esc 之後整行被清掉",
            &|| key(egui::Key::Escape),
            &|a| !screen(a).contains("abcxyz"),
        );
        assert!(
            ctx.memory(|m| m.has_focus(id)),
            "按了 Esc，終端機還要有焦點"
        );
        // 按完 Esc 之後 Backspace 還要有用（曾經出現過 Esc 之後 Backspace 沒反應、要按方向鍵才恢復）
        wait(
            &mut app,
            "Esc 之後打的字",
            &|| vec![egui::Event::Text("hello".into())],
            &|a| screen(a).contains("hello"),
        );
        wait(
            &mut app,
            "Esc 之後 Backspace 有用",
            &|| key(egui::Key::Backspace),
            &|a| screen(a).contains("hell") && !screen(a).contains("hello"),
        );
        assert!(
            ctx.memory(|m| m.has_focus(id)),
            "Backspace 之後終端機還要有焦點"
        );
        // 再按 Esc 把剩下的字清掉，後面要在乾淨的命令列上執行 Node
        wait(
            &mut app,
            "再按 Esc 清掉殘留的字",
            &|| key(egui::Key::Escape),
            &|a| !screen(a).contains("hell"),
        );
        // 像 Claude Code 那樣的 raw 模式程式（Node）：收到的位元組要是單獨一個 ESC
        if crate::terminal::exists_in_path("node.exe") {
            let script = "node -e \"process.stdin.setRawMode(true);console.log('RAWREADY');process.stdin.on('data',d=>console.log('GOT:'+JSON.stringify(d.toString())))\"\r\n";
            wait(
                &mut app,
                "Node 準備好",
                &|| {
                    vec![
                        egui::Event::Text(script.trim_end().into()),
                        egui::Event::Key {
                            key: egui::Key::Enter,
                            physical_key: Some(egui::Key::Enter),
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]
                },
                &|a| screen(a).contains("RAWREADY\n"),
            );
            wait(
                &mut app,
                "Node 收到一般字元",
                &|| vec![egui::Event::Text("q".into())],
                &|a| screen(a).contains("GOT:\"q\""),
            );
            wait(
                &mut app,
                "Node 收到 ESC",
                &|| key(egui::Key::Escape),
                &|a| screen(a).contains("u001b"),
            );
            assert!(screen(&app).contains(r#"GOT:"\u001b""#), "{}", screen(&app));
        }
    }

    /// Ctrl+Tab、Ctrl+Shift+Tab 在終端機裡也要能切換分頁：按鍵事件不能被終端機收走（收走會變成送給 shell 的一般 Tab）。
    #[test]
    fn ctrl_tab_is_left_for_switching_tabs_while_a_terminal_has_the_focus() {
        if !cfg!(windows) || !crate::terminal::exists_in_path("pwsh.exe") {
            return;
        }
        let mut app = crate::App::new(None, crate::settings::Settings::default());
        let pane = TerminalPane::new(None, 1, "pwsh -NoLogo -NoProfile".to_owned());
        let id = widget_id(pane.uid);
        app.doc.terminal = Some(Box::new(pane));
        let ctx = egui::Context::default();
        let opts = TerminalOptions::from_settings(&crate::settings::Settings::default());
        // 這一幀裡，終端機處理完輸入之後，還留在輸入裡的按鍵事件數
        let left_over = |app: &mut crate::App, events: Vec<egui::Event>| -> (usize, usize) {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 400.0),
            ));
            raw.events = events;
            raw.focused = true;
            let mut left = (0, 0);
            let mut output = ctx.run_ui(raw, |ui| {
                app.terminal_input(ui.ctx());
                left = ui.input(|i| {
                    let tabs = i
                        .events
                        .iter()
                        .filter(|e| {
                            matches!(
                                e,
                                egui::Event::Key {
                                    key: egui::Key::Tab,
                                    ..
                                }
                            )
                        })
                        .count();
                    // 第二個數字：A 以外沒被取走的 A；W 另外算在 tabs 裡（都是「留給全域處理」的按鍵）
                    let others = i
                        .events
                        .iter()
                        .filter(|e| {
                            matches!(
                                e,
                                egui::Event::Key {
                                    key: egui::Key::A,
                                    ..
                                }
                            )
                        })
                        .count();
                    let w = i
                        .events
                        .iter()
                        .filter(|e| {
                            matches!(
                                e,
                                egui::Event::Key {
                                    key: egui::Key::W,
                                    ..
                                }
                            )
                        })
                        .count();
                    (tabs + w, others)
                });
                let body = ui.max_rect();
                if let Some(t) = app.doc.terminal.as_mut() {
                    draw_body(ui, t, body, &opts);
                }
            });
            output.textures_delta.clear();
            left
        };
        left_over(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline
            && app
                .doc
                .terminal
                .as_ref()
                .and_then(|t| t.term.as_ref())
                .is_none()
        {
            left_over(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let key = |key: egui::Key, modifiers: egui::Modifiers| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        };
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let ctrl_shift = egui::Modifiers {
            shift: true,
            ..ctrl
        };
        assert_eq!(
            left_over(&mut app, vec![key(egui::Key::Tab, ctrl)]).0,
            1,
            "Ctrl+Tab 要留給切換分頁"
        );
        assert_eq!(
            left_over(&mut app, vec![key(egui::Key::Tab, ctrl_shift)]).0,
            1,
            "Ctrl+Shift+Tab 要留給切換分頁"
        );
        assert_eq!(
            left_over(&mut app, vec![key(egui::Key::W, ctrl)]).0,
            1,
            "Ctrl+W 預設留給關閉分頁"
        );
        assert_eq!(
            left_over(&mut app, vec![key(egui::Key::W, ctrl_shift)]).0,
            0,
            "Ctrl+Shift+W 還是給 shell"
        );
        app.settings.terminal_ctrl_w_closes = false;
        assert_eq!(
            left_over(&mut app, vec![key(egui::Key::W, ctrl)]).0,
            0,
            "設定關掉之後 Ctrl+W 給 shell"
        );
        // 一般的 Tab（shell 的自動完成）和別的按鍵照舊交給終端機
        assert_eq!(
            left_over(&mut app, vec![key(egui::Key::Tab, egui::Modifiers::NONE)]).0,
            0,
            "單按 Tab 還是給 shell"
        );
        assert_eq!(
            left_over(&mut app, vec![key(egui::Key::A, egui::Modifiers::NONE)]).1,
            0,
            "一般按鍵還是給 shell"
        );
    }

    /// 用滑鼠從某個字拖曳選取：選取要從按下去的那個字開始，不能因為 egui 要等滑鼠移動一小段才算拖曳而少掉最前面的字。
    #[test]
    fn dragging_from_a_character_selects_that_character_too() {
        if !cfg!(windows) || !crate::terminal::exists_in_path("pwsh.exe") {
            return;
        }
        let mut app = crate::App::new(None, crate::settings::Settings::default());
        let pane = TerminalPane::new(None, 1, "pwsh -NoLogo -NoProfile".to_owned());
        let id = widget_id(pane.uid);
        app.doc.terminal = Some(Box::new(pane));
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0));
        let opts = TerminalOptions::from_settings(&crate::settings::Settings::default());
        let mut time = 0.0;
        let mut frame = |app: &mut crate::App, events: Vec<egui::Event>| {
            time += 0.016;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            raw.events = events;
            raw.time = Some(time);
            raw.focused = true;
            let mut output = ctx.run_ui(raw, |ui| {
                app.terminal_input(ui.ctx());
                let body = ui.max_rect();
                if let Some(t) = app.doc.terminal.as_mut() {
                    draw_body(ui, t, body, &opts);
                }
            });
            output.textures_delta.clear();
        };
        let rows = |app: &crate::App| -> Vec<String> {
            let term = app.doc.terminal.as_ref().unwrap().term.as_ref().unwrap();
            let g = term.term.lock();
            (0..g.grid().screen_lines() as i32)
                .map(|l| {
                    (0..g.grid().columns())
                        .map(|c| g.grid()[Line(l)][Column(c)].c)
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect()
        };
        frame(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline && !rows(&app).iter().any(|r| r.contains("PS "))
        {
            frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut app,
            vec![egui::Event::Text("'ABCDEFGHIJ'".into()), enter],
        );
        let mut row = None;
        while std::time::Instant::now() < deadline && row.is_none() {
            frame(&mut app, vec![]);
            row = rows(&app).iter().position(|r| r == "ABCDEFGHIJ");
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let row = row.expect("輸出沒有出現") as f32;
        // 和 draw_body 一樣的格子大小與位置
        let content = screen.shrink(6.0);
        let font = crate::fonts::terminal_font(&ctx, opts.font_size);
        let (cw, ch) = ctx.fonts_mut(|f| {
            (
                f.glyph_width(&font, '0').max(1.0),
                f.row_height(&font).max(1.0),
            )
        });
        let at = |col: f32| egui::pos2(content.min.x + col * cw, content.min.y + (row + 0.5) * ch);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let start = at(3.25); // D 的左半邊
        frame(&mut app, vec![egui::Event::PointerMoved(start)]);
        frame(&mut app, vec![button(start, true)]);
        // 一段一段往右拖，每一步一個畫面（真的用滑鼠的樣子）
        for step in 1..=20 {
            let x = 3.25 + (6.75 - 3.25) * step as f32 / 20.0;
            frame(&mut app, vec![egui::Event::PointerMoved(at(x))]);
        }
        frame(&mut app, vec![button(at(6.75), false)]); // 停在 G 的右半邊
        let selected = app
            .doc
            .terminal
            .as_ref()
            .unwrap()
            .term
            .as_ref()
            .unwrap()
            .term
            .lock()
            .selection_to_string();
        assert_eq!(
            selected.as_deref(),
            Some("DEFG"),
            "從按下去的 D 到滑鼠停的 G，一個字都不能少"
        );
    }

    /// 拖曳選取時滑鼠移到畫面外：要自動往那個方向捲動，選取區跟著延伸；放開滑鼠就不再捲。
    #[test]
    fn dragging_a_selection_past_the_edge_scrolls_the_view() {
        if !cfg!(windows) || !crate::terminal::exists_in_path("pwsh.exe") {
            return;
        }
        let mut app = crate::App::new(None, crate::settings::Settings::default());
        let pane = TerminalPane::new(None, 1, "pwsh -NoLogo -NoProfile".to_owned());
        let id = widget_id(pane.uid);
        app.doc.terminal = Some(Box::new(pane));
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0));
        let opts = TerminalOptions::from_settings(&crate::settings::Settings::default());
        let mut time = 0.0;
        let mut frame = |app: &mut crate::App, events: Vec<egui::Event>| {
            time += 0.016;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            raw.events = events;
            raw.time = Some(time);
            raw.focused = true;
            let mut output = ctx.run_ui(raw, |ui| {
                app.terminal_input(ui.ctx());
                let body = ui.max_rect();
                if let Some(t) = app.doc.terminal.as_mut() {
                    draw_body(ui, t, body, &opts);
                }
            });
            output.textures_delta.clear();
        };
        let offset = |app: &crate::App| {
            app.doc
                .terminal
                .as_ref()
                .unwrap()
                .term
                .as_ref()
                .unwrap()
                .term
                .lock()
                .grid()
                .display_offset()
        };
        let history = |app: &crate::App| {
            app.doc
                .terminal
                .as_ref()
                .unwrap()
                .term
                .as_ref()
                .unwrap()
                .term
                .lock()
                .grid()
                .history_size()
        };
        frame(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        // 等 shell 起來（和別的測試一樣用畫面上出現提示字元判斷），再送一個印很多行的命令
        let prompt_shown = |app: &crate::App| {
            let term = app.doc.terminal.as_ref().unwrap().term.as_ref().unwrap();
            let g = term.term.lock();
            (0..g.grid().screen_lines() as i32).any(|l| {
                (0..g.grid().columns())
                    .map(|c| g.grid()[Line(l)][Column(c)].c)
                    .collect::<String>()
                    .contains("PS ")
            })
        };
        while std::time::Instant::now() < deadline && !prompt_shown(&app) {
            frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        frame(&mut app, vec![egui::Event::Text("1..200".into()), enter]);
        // 等輸出印完（歷史夠長，才捲得動）；機器忙的時候印得慢
        while std::time::Instant::now() < deadline && history(&app) < 170 {
            frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert!(
            history(&app) >= 170,
            "要先有捲出畫面的歷史，現在只有 {}",
            history(&app)
        );
        // 輸出印完了才開始量：捲到歷史裡時，新輸出會讓畫面位置跟著變
        for _ in 0..20 {
            frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert_eq!(offset(&app), 0, "一開始在最底下");
        let content = screen.shrink(6.0);
        let inside = egui::pos2(content.center().x, content.max.y - 20.0);
        let above = egui::pos2(content.center().x, content.min.y - 40.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, vec![egui::Event::PointerMoved(inside)]);
        frame(&mut app, vec![button(inside, true)]);
        for step in 1..=5 {
            let y = inside.y + (above.y - inside.y) * step as f32 / 5.0;
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(egui::pos2(inside.x, y))],
            );
        }
        let before = offset(&app);
        // 滑鼠停在畫面外不動：畫面應該持續往上捲
        for _ in 0..30 {
            frame(&mut app, vec![]);
        }
        let after = offset(&app);
        assert!(
            after > before && after > 3,
            "滑鼠在畫面上緣之外，要自動往歷史捲：{before} → {after}"
        );
        frame(&mut app, vec![button(above, false)]);
        let stopped = offset(&app);
        for _ in 0..10 {
            frame(&mut app, vec![]);
        }
        assert_eq!(offset(&app), stopped, "放開滑鼠就不再捲");
    }

    /// 大量輸出（比畫面長很多）時，畫面要一直跟著最底下，不能被捲軸拉到中間。
    #[test]
    fn a_flood_of_output_keeps_the_view_at_the_bottom() {
        if !cfg!(windows) || !crate::terminal::exists_in_path("pwsh.exe") {
            return;
        }
        let mut app = crate::App::new(None, crate::settings::Settings::default());
        let pane = TerminalPane::new(None, 1, "pwsh -NoLogo -NoProfile".to_owned());
        let id = widget_id(pane.uid);
        app.doc.terminal = Some(Box::new(pane));
        let ctx = egui::Context::default();
        let frame = |app: &mut crate::App, events: Vec<egui::Event>| {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 400.0),
            ));
            raw.events = events;
            let mut output = ctx.run_ui(raw, |ui| {
                app.terminal_input(ui.ctx());
                let body = ui.max_rect();
                let opts = TerminalOptions::from_settings(&crate::settings::Settings::default());
                if let Some(t) = app.doc.terminal.as_mut() {
                    draw_body(ui, t, body, &opts);
                }
            });
            output.textures_delta.clear();
        };
        let state = |app: &crate::App| {
            let term = app.doc.terminal.as_ref().unwrap().term.as_ref().unwrap();
            let g = term.term.lock();
            let text: String = (0..g.grid().screen_lines() as i32)
                .map(|l| {
                    (0..g.grid().columns())
                        .map(|c| g.grid()[Line(l)][Column(c)].c)
                        .collect::<String>()
                })
                .collect();
            (g.grid().display_offset(), g.grid().history_size(), text)
        };
        frame(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline && !state(&app).2.contains("PS ") {
            frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let text = egui::Event::Text("1..400 | ForEach-Object { \"line $_\" }".into());
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, vec![text, enter]);
        let mut finished = false;
        while std::time::Instant::now() < deadline && !finished {
            frame(&mut app, vec![]);
            let (offset, _, screen) = state(&app);
            assert_eq!(offset, 0, "輸出途中畫面不能離開最底下");
            finished = screen.contains("line 400");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(finished, "輸出沒有跑完");
        frame(&mut app, vec![]);
        let (offset, history, _) = state(&app);
        assert!(history > 300, "要真的有大量歷史：{history}");
        assert_eq!(offset, 0);
    }

    #[test]
    fn blank_scrolled_off_lines_do_not_count_as_history_worth_a_scrollbar() {
        let blank = term_with(10, 3, "\r\n\r\n\r\n\r\n\r\n");
        assert!(blank.grid().history_size() > 0);
        assert!(!history_has_text(blank.grid()));
        let text = term_with(10, 3, "a\r\nb\r\nc\r\nd\r\ne");
        assert!(history_has_text(text.grid()));
        assert!(!history_has_text(term_with(10, 3, "a").grid()), "沒有歷史");
    }

    #[test]
    fn graphic_glyphs_are_exempt_from_the_contrast_guard() {
        for c in ['█', '▀', '─', '│', '┌', '⣿', '\u{e0b0}', '\u{e0b2}'] {
            assert!(is_graphic_glyph(c), "{c}");
        }
        for c in ['a', '中', '>', ' ', '→'] {
            assert!(!is_graphic_glyph(c), "{c}");
        }
    }

    #[test]
    fn the_terminal_list_is_one_line_per_terminal_sorted_by_id() {
        let list = format_terminal_list(vec![
            (
                9,
                "伺服器".to_owned(),
                Some(std::path::PathBuf::from("/a/b")),
            ),
            (3, "終端機 2".to_owned(), None),
        ]);
        assert_eq!(list, "#3\t終端機 2\t\n#9\t伺服器\t/a/b");
        assert_eq!(format_terminal_list(Vec::new()), "", "沒有終端機：空的");
    }

    #[test]
    fn programs_handed_over_by_the_system_share_one_pane_and_are_not_reopened_next_time() {
        let mut app = App::new(None, crate::settings::Settings::default());
        for name in ["python", "cmd"] {
            let mut pane = TerminalPane::new(None, app.free_terminal_number(), String::new());
            pane.adopted = Some(name.to_owned());
            app.add_terminal_tab(pane);
        }
        assert_eq!(app.layout.root.leaves().len(), 2, "只分割一次，第二個加在同一個窗格");
        assert_eq!(app.pane_tab_count(app.layout.focus), 2);
        let active = app.doc.terminal.as_ref().unwrap();
        assert!(active.title().ends_with("2 · cmd"), "{}", active.title());
        let live = Some((&app.doc, &app.editor));
        assert!(app.tabs.session_records(live).is_empty(), "重開時不能再執行一次");
    }

    #[test]
    fn programs_from_the_command_line_run_in_one_pane_and_only_plain_shells_are_remembered() {
        let mut app = App::new(None, crate::settings::Settings::default());
        let run = |command: &[&str]| crate::cli::RunArgs {
            cwd: Some(std::path::PathBuf::from("/somewhere")),
            command: command.iter().map(|w| (*w).to_owned()).collect(),
        };
        app.run_from_command_line(run(&["/usr/bin/vim", "a b"]));
        {
            let vim = app.doc.terminal.as_ref().unwrap();
            assert!(vim.title().ends_with(" · vim") && vim.skip_session());
            assert_eq!(vim.command.as_ref().unwrap().args, ["a b"], "參數原樣交給程式");
        }
        app.run_from_command_line(run(&["definitely-missing --flag"]));
        let line = app.doc.terminal.as_ref().unwrap();
        assert!(line.title().ends_with(" · definitely-missing"), "{}", line.title());
        app.run_from_command_line(run(&[]));
        let shell = app.doc.terminal.as_ref().unwrap();
        assert!(shell.command.is_none() && !shell.skip_session());
        assert_eq!(shell.session_dir().as_deref(), Some(std::path::Path::new("/somewhere")));
        assert_eq!(app.layout.root.leaves().len(), 2, "都加在同一個終端機窗格");
        assert_eq!(app.pane_tab_count(app.layout.focus), 3);
    }

    #[test]
    fn terminal_numbers_reuse_the_lowest_free_one_and_focus_cycles_through_editor_and_terminals() {
        assert_eq!(lowest_free_number([]), 1);
        assert_eq!(lowest_free_number([1, 2, 3]), 4);
        assert_eq!(lowest_free_number([1, 3]), 2, "關掉 2 之後，下一個又是 2");
        assert_eq!(lowest_free_number([2]), 1);
        let order = [7, 9, 4];
        assert_eq!(
            next_in_cycle(&order, None),
            Some(7),
            "從編輯區到第一個終端機"
        );
        assert_eq!(next_in_cycle(&order, Some(7)), Some(9));
        assert_eq!(next_in_cycle(&order, Some(9)), Some(4));
        assert_eq!(
            next_in_cycle(&order, Some(4)),
            None,
            "最後一個之後回到編輯區"
        );
        assert_eq!(next_in_cycle::<u32>(&[], None), None);
        assert_eq!(
            next_in_cycle(&order, Some(99)),
            None,
            "不在清單裡的當作繞完"
        );
    }

    /// 在寬 `cols`、高 `lines` 的終端機裡「顯示」一段輸出（`\r\n` 換行，太長的會折行）。
    fn term_with(
        cols: usize,
        lines: usize,
        output: &str,
    ) -> alacritty_terminal::Term<alacritty_terminal::event::VoidListener> {
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::term::Config;
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let size = GridSize { cols, lines };
        let mut term = alacritty_terminal::Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        parser.advance(&mut term, output.as_bytes());
        term
    }

    #[test]
    fn osc_8_links_reach_the_grid_and_only_web_and_mail_links_may_be_opened() {
        let term = term_with(
            30,
            2,
            "\x1b]8;;https://example.com/a\x07link\x1b]8;;\x07 plain",
        );
        let uri = |c: usize| {
            term.grid()[Line(0)][Column(c)]
                .hyperlink()
                .map(|h| h.uri().to_owned())
        };
        assert_eq!(uri(0).as_deref(), Some("https://example.com/a"));
        assert_eq!(uri(3).as_deref(), Some("https://example.com/a"));
        assert_eq!(uri(5), None, "連結結束之後的字不屬於連結");
        for ok in ["https://a.b", "HTTP://a.b", "mailto:x@y.z"] {
            assert!(terminal_text::openable_link(ok), "{ok}");
        }
        for bad in [
            "file:///C:/Windows/notepad.exe",
            "ms-msdt:/id",
            "javascript:alert(1)",
            "ftp://a.b",
            "",
            "é",
        ] {
            assert!(!terminal_text::openable_link(bad), "{bad}");
        }
    }

    /// 一般的 shell（沒有程式開滑鼠回報）：按住 Ctrl 點網址，要送出「用瀏覽器開啟」的指令。
    #[test]
    fn ctrl_click_on_a_url_in_a_plain_shell_asks_the_browser_to_open_it() {
        if !cfg!(windows) || !crate::terminal::exists_in_path("pwsh.exe") {
            return;
        }
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let mut app = crate::App::new(None, crate::settings::Settings::default());
        let pane = TerminalPane::new(None, 1, "pwsh -NoLogo -NoProfile".to_owned());
        let id = widget_id(pane.uid);
        app.doc.terminal = Some(Box::new(pane));
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0));
        let opts = TerminalOptions::from_settings(&crate::settings::Settings::default());
        let mut time = 0.0;
        let mut opened: Vec<String> = Vec::new();
        let mut frame = |app: &mut crate::App, events: Vec<egui::Event>, _ctrl: bool| {
            time += 0.016;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            raw.events = events;
            raw.time = Some(time);
            raw.focused = true;
            let mut output = ctx.run_ui(raw, |ui| {
                app.terminal_input(ui.ctx());
                let body = ui.max_rect();
                if let Some(t) = app.doc.terminal.as_mut() {
                    draw_body(ui, t, body, &opts);
                }
            });
            output.textures_delta.clear();
            for c in &output.platform_output.commands {
                if let egui::OutputCommand::OpenUrl(u) = c {
                    opened.push(u.url.clone());
                }
            }
        };
        frame(&mut app, vec![], false);
        ctx.memory_mut(|m| m.request_focus(id));
        // 畫面第 10 列放一個網址（用游標定位，shell 的提示字元在最上面，不會蓋到）
        let row = 9usize;
        let text = format!("\x1b[{};1Hsee https://github.com/codemee/repdf ok", row + 1);
        {
            let t = app.doc.terminal.as_ref().unwrap().term.as_ref().unwrap();
            let mut parser: Processor<StdSyncHandler> = Processor::new();
            parser.advance(&mut *t.term.lock(), text.as_bytes());
        }
        frame(&mut app, vec![], false);
        let content = screen.shrink(6.0);
        let font = crate::fonts::terminal_font(&ctx, opts.font_size);
        let (cw, ch) = ctx.fonts_mut(|f| {
            (
                f.glyph_width(&font, '0').max(1.0),
                f.row_height(&font).max(1.0),
            )
        });
        let pos = egui::pos2(content.min.x + 12.5 * cw, content.min.y + (row as f32 + 0.5) * ch);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::CTRL,
        };
        frame(
            &mut app,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::CTRL)],
            true,
        );
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], true);
        frame(&mut app, vec![button(true)], true);
        frame(&mut app, vec![button(false)], true);
        frame(&mut app, vec![], true);
        assert_eq!(
            opened,
            vec!["https://github.com/codemee/repdf".to_owned()],
            "按住 Ctrl 點網址要送出開啟網址的指令"
        );
    }

    /// Ctrl＋點擊連結：程式開了滑鼠回報（Claude Code、Codex 這類介面）時也要由 FEditor 處理；
    /// 滑鼠不在連結上就照舊送給程式。
    #[test]
    fn ctrl_click_on_a_link_belongs_to_feditor_even_when_the_program_reports_the_mouse() {
        let term = term_with(
            40,
            3,
            "\x1b]8;;https://example.com/a\x07repdf\x1b]8;;\x07 plain see https://github.com/x/y ok\r\n\
             \x1b]8;;file:///C:/Windows\x07local\x1b]8;;\x07",
        );
        let grid = term.grid();
        assert!(link_at_cell(grid, 0, 0), "OSC 8 連結的第一格");
        assert!(link_at_cell(grid, 0, 4), "OSC 8 連結的最後一格");
        assert!(!link_at_cell(grid, 0, 6), "連結後面的一般文字");
        assert!(link_at_cell(grid, 0, 22), "文字裡的網址");
        assert!(!link_at_cell(grid, 1, 2), "file: 不是能開的連結");
        assert!(!link_at_cell(grid, 2, 0), "空白列");
        assert!(!link_at_cell(grid, 0, 99), "超出欄數");
        assert!(!link_at_cell(grid, 50, 0), "超出列數");
        // 沒開滑鼠回報：本來就不送
        assert!(!mouse_goes_to_program(false, false, false));
        // 開了滑鼠回報：一般點擊送給程式
        assert!(mouse_goes_to_program(true, false, false));
        // Shift 取消回報；Ctrl 指著連結時歸 FEditor
        assert!(!mouse_goes_to_program(true, true, false));
        assert!(!mouse_goes_to_program(true, false, true));
    }

    #[test]
    fn block_elements_cover_the_expected_area() {
        let area = |c| {
            block_element(c).map(|(r, a)| {
                (
                    r.iter()
                        .map(|(x0, y0, x1, y1)| (x1 - x0) * (y1 - y0))
                        .sum::<f32>(),
                    a,
                )
            })
        };
        assert_eq!(area('█'), Some((1.0, 1.0)));
        assert_eq!(area('▐'), Some((0.5, 1.0)));
        assert_eq!(area('▛'), Some((0.75, 1.0)));
        assert_eq!(area('▀'), Some((0.5, 1.0)));
        assert_eq!(area('▒'), Some((1.0, 0.5)));
        assert_eq!(area('a'), None);
    }

    #[test]
    fn search_finds_matches_in_the_scrollback_and_across_wrapped_rows() {
        // 10 欄寬：第一行折成兩列，歷史（往上捲出去）裡也有符合的字
        let mut out = String::new();
        for i in 0..8 {
            out.push_str(&format!("line {i} Foo\r\n"));
        }
        out.push_str("hello wor");
        out.push_str("ld HELLO\r\n");
        let term = term_with(10, 5, &out);
        assert!(term.grid().history_size() > 0, "有些輸出已經捲進歷史");
        let found = scan_matches(term.grid(), "foo");
        assert_eq!(found.len(), 8, "歷史裡的也找得到，不分大小寫");
        let world = scan_matches(term.grid(), "world");
        assert_eq!(world.len(), 1);
        assert_eq!(world[0].len(), 2, "跨越折行：兩列各一段");
        assert_eq!(scan_matches(term.grid(), "hello").len(), 2);
        assert!(scan_matches(term.grid(), "").is_empty());
        assert!(scan_matches(term.grid(), "nothing like this").is_empty());
    }

    #[test]
    fn a_url_wrapped_over_two_rows_is_found_from_either_row() {
        let term = term_with(20, 4, "go https://example.com/a/very/long/path ok\r\n");
        let grid = term.grid();
        let top = grid.topmost_line().0;
        for line in [top, top + 1] {
            let glyphs = logical_containing(grid, line);
            let at = glyphs
                .iter()
                .position(|g| g.line == line && g.c != ' ')
                .expect("這一列有字");
            let url = terminal_text::url_at(&glyphs, at).map(|x| x.2);
            if line == top {
                // 第一列最前面的 "go" 不是網址的一部分，找網址中間的字
                let mid = glyphs
                    .iter()
                    .position(|g| g.c == 'x')
                    .expect("example 的 x");
                assert_eq!(
                    terminal_text::url_at(&glyphs, mid).map(|x| x.2).as_deref(),
                    Some("https://example.com/a/very/long/path")
                );
            } else {
                assert_eq!(
                    url.as_deref(),
                    Some("https://example.com/a/very/long/path"),
                    "第二列也屬於同一個網址"
                );
            }
        }
    }

    #[test]
    fn search_steps_wrap_around_in_both_directions_and_ask_for_a_jump() {
        let seg = |l: i32| {
            vec![Segment {
                line: l,
                start_col: 0,
                end_col: 1,
            }]
        };
        let mut s = Search {
            matches: vec![seg(0), seg(1), seg(2)],
            ..Search::default()
        };
        s.step(true); // 還沒選：往較早的從最後一筆開始
        assert_eq!((s.current, s.jump), (Some(2), true));
        s.jump = false;
        s.step(true);
        s.step(true);
        assert_eq!(s.current, Some(0));
        s.step(true);
        assert_eq!(s.current, Some(2), "最早的再往前，繞到最新的");
        s.step(false);
        assert_eq!(s.current, Some(0), "最新的再往後，繞回最早的");
        let mut empty = Search::default();
        empty.step(true);
        assert_eq!(
            (empty.current, empty.jump),
            (None, false),
            "沒有符合項目就什麼都不做"
        );
    }

    #[test]
    fn light_and_dark_palettes_differ() {
        let dark = Palette::new(
            Color32::WHITE,
            Color32::BLACK,
            crate::scheme::default_for(true).terminal_colors(),
            MIN_CONTRAST,
        );
        let light = Palette::new(
            Color32::BLACK,
            Color32::WHITE,
            crate::scheme::default_for(false).terminal_colors(),
            MIN_CONTRAST,
        );
        assert_ne!(dark.ansi(7), light.ansi(7));
    }
}
