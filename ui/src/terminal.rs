//! 終端機：在窗格裡跑系統的 shell。
//!
//! 偽終端機（Windows 的 ConPTY、Unix 的 pty）、跳脫序列的解析與畫面格子都交給 `alacritty_terminal`；
//! 這裡只負責開 shell、改變大小、把按鍵翻成要送給 shell 的位元組。畫面與輸入的處理在 `terminal_ui.rs`。
//! 與畫面無關的部分（挑 shell、按鍵編碼）可以單元測試。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::Rgb;
use eframe::egui;

use crate::pty_tap::{Osc, Tapped, report_to_path};

/// 終端機大小（格數）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: usize,
    pub lines: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// 背景執行緒收到的事件：標題、結束、要回寫給 shell 的資料。
#[derive(Default)]
struct Shared {
    exited: AtomicBool,
    sender: parking_lot_free::Mutex<Option<EventLoopSender>>,
    /// shell 最近一次回報的目前資料夾（見 [`parse_cwd_title`]）。
    cwd: parking_lot_free::Mutex<Option<PathBuf>>,
    /// 裡面執行的程式（Claude Code、vim…）用標題序列設的標題（見 [`clean_program_title`]）。
    program_title: parking_lot_free::Mutex<Option<String>>,
    /// 收到的鈴聲（BEL）次數，還沒被 [`Terminal::take_bell`] 取走的。Codex CLI 等程式用它當通知。
    bells: std::sync::atomic::AtomicUsize,
    /// 目前畫面用的配色，程式用 OSC 4／10／11／12 問顏色時照它回答；窗格每一幀更新（見 [`Terminal::set_theme_colors`]）。
    theme: parking_lot_free::Mutex<Option<ThemeColors>>,
    /// 目前的視窗大小（格數與每格的像素），程式用 `CSI 14 t` 問視窗的像素大小時照它回答（見 [`Terminal::resize`]）。
    window: parking_lot_free::Mutex<Option<WindowSize>>,
    /// 除錯記錄（`FEDITOR_PTY_DUMP`），平常是 `None`。
    log: parking_lot_free::Mutex<Option<Arc<crate::pty_tap::DumpLog>>>,
    /// 最近一次收到程式輸出的時間（[`now_ms`]；0 是還沒收過）。`feditor terminal send --paste` 用它判斷對方有沒有消化完。
    last_output_ms: std::sync::atomic::AtomicU64,
}

/// 這個行程啟動以來的毫秒數（單調時鐘），給 [`Shared::last_output_ms`] 用。
fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1
}

impl Shared {
    /// 有開除錯記錄時寫一行。
    fn note(&self, text: &str) {
        if let Some(log) = self.log.lock().as_ref() {
            log.note(text);
        }
    }

    /// [`pty_tap`] 在輸出裡撈到的東西（在讀取輸出的背景執行緒上呼叫）。
    fn on_osc(&self, osc: Osc, ctx: &egui::Context) {
        match osc {
            // 通知和鈴聲一樣處理：沒有焦點時分頁上顯示鈴鐺
            Osc::Notify => {
                self.bells.fetch_add(1, Ordering::Relaxed);
            }
            // 程式問「你是什麼終端機」（Claude Code 啟動時會問）：回名稱與版本
            Osc::XtVersion => {
                let reply = crate::pty_tap::xtversion_reply();
                self.note(&format!("reply to program: {reply:?}"));
                if let Some(tx) = self.sender.lock().as_ref() {
                    let _ = tx.send(Msg::Input(reply.into_bytes().into()));
                }
            }
            // Unix 上直接向作業系統問 shell 的資料夾，比 shell 自己說的準（ssh 到別台時它回報的是遠端的路徑），所以只在 Windows 用。
            // Windows 上 PowerShell 與 cmd 走標題序列；這裡補上 Git Bash、Nushell 這類會送 OSC 7 或 OSC 9;9 的 shell
            Osc::Cwd(raw) => {
                if cfg!(windows) {
                    let computer = std::env::var("COMPUTERNAME").ok();
                    if let Some(dir) = report_to_path(&raw, computer.as_deref())
                        .map(PathBuf::from)
                        .filter(|p| p.is_dir())
                    {
                        *self.cwd.lock() = Some(dir);
                    }
                }
            }
        }
        ctx.request_repaint();
    }
}

/// 終端機目前的配色：預設前景、背景、游標，以及 ANSI 0–15。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeColors {
    pub fg: Rgb,
    pub bg: Rgb,
    pub cursor: Rgb,
    pub ansi: [Rgb; 16],
}

impl ThemeColors {
    /// 顏色編號對應的顏色：0–15 是 ANSI，16–255 是標準的色立方與灰階，256／257／258 是預設前景、背景、游標。
    pub fn color(&self, index: usize) -> Rgb {
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let n = index - 16;
                let level = |v: usize| [0u8, 95, 135, 175, 215, 255][v];
                Rgb {
                    r: level(n / 36),
                    g: level(n / 6 % 6),
                    b: level(n % 6),
                }
            }
            232..=255 => {
                let v = (8 + 10 * (index - 232)) as u8;
                Rgb { r: v, g: v, b: v }
            }
            257 => self.bg,
            258 => self.cursor,
            _ => self.fg,
        }
    }
}

/// 告訴程式終端機取得（`ESC [ I`）或失去（`ESC [ O`）焦點。程式用 `ESC [ ? 1004 h` 要求時才送。
pub fn focus_report(focused: bool) -> &'static [u8] {
    if focused { b"\x1b[I" } else { b"\x1b[O" }
}

/// 分頁標籤上要不要顯示程式標題開頭的轉圈圈（設定「終端機標題顯示轉圈圈」）；所有終端機共用，設定載入或改變時更新。
static SHOW_TITLE_SPINNER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_show_title_spinner(show: bool) {
    SHOW_TITLE_SPINNER.store(show, Ordering::Relaxed);
}

/// 標題開頭是不是忙碌的轉圈圈（點字 `⠂ ⠐`，或 `◐ ◓ ◑ ◒`）：Claude Code、Codex 工作中會這樣動畫。
pub fn title_shows_busy(title: &str) -> bool {
    title.trim_start().chars().next().is_some_and(|c| {
        ('\u{2800}'..='\u{28FF}').contains(&c) || matches!(c, '◐' | '◓' | '◑' | '◒')
    })
}

/// 程式設的標題，整理成可以放在分頁標籤上的樣子；不該顯示的回傳 `None`：
/// - 空的；
/// - shell 自己的預設標題（執行檔的路徑，例如 `C:\Program Files\PowerShell\7\pwsh.exe`）；
/// - 開頭的點字轉圈圈（Claude Code、Codex 忙碌時 `⠂ ⠐` 那種動畫）：`keep_spinner` 為 `false` 時去掉
///   （標籤就不會一直在跳），為 `true` 時照樣顯示。
///
/// 太長的截短，免得分頁撐得太寬。
pub fn clean_program_title(title: &str, keep_spinner: bool) -> Option<String> {
    const MAX_CHARS: usize = 32;
    let is_spinner = |c: char| ('\u{2800}'..='\u{28FF}').contains(&c);
    let stripped = title.trim().trim_start_matches(is_spinner).trim();
    let lower = stripped.to_ascii_lowercase();
    let drive_path = stripped.len() > 2
        && stripped.as_bytes()[1] == b':'
        && stripped.as_bytes()[0].is_ascii_alphabetic()
        && matches!(stripped.as_bytes()[2], b'\\' | b'/');
    if stripped.is_empty() || lower.ends_with(".exe") || drive_path {
        return None;
    }
    let title = if keep_spinner { title.trim() } else { stripped };
    let mut chars = title.chars();
    let head: String = chars.by_ref().take(MAX_CHARS).collect();
    Some(if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    })
}

/// shell 用標題序列（OSC 2）回報目前資料夾時，標題的開頭。
/// 不用 OSC 9;9 是因為 `alacritty_terminal` 不會把不認得的序列交出來，標題事件則一定會。
const CWD_TITLE_PREFIX: &str = "feditor:cwd:";

/// 標題是 shell 回報的目前資料夾（`feditor:cwd:路徑`）就回傳路徑；一般標題回傳 `None`。
pub fn parse_cwd_title(title: &str) -> Option<PathBuf> {
    let path = title.strip_prefix(CWD_TITLE_PREFIX)?.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// PowerShell 啟動時執行的小程式（放在設定檔載入之後執行，所以不會被設定檔蓋掉）：
///
/// 1. 包住原本的 `prompt`（保留使用者的設定，例如 oh-my-posh），每次顯示提示字元就用標題序列回報目前資料夾。
///    原本的 `prompt` 一定是第一個敘述，才不會動到它讀的 `$?`。
/// 2. 定義 `codex` 函式：呼叫真正的 `codex` 時加上 `--no-daemon`，讓 Codex 用內嵌伺服器。
///    Codex 預設讓所有視窗共用一個背景 daemon，指令繼承的是 daemon 啟動那一刻的環境（可能是別的終端機的，
///    `FEDITOR_TERMINAL`、`FEDITOR_INSTANCE`、`PATH` 都會錯）；內嵌時繼承的就是這個終端機自己的環境，不必逐項注入。
///    細節見 `docs/codex-daemon-env.md`。
///    - 使用者自己已經帶了 `--no-daemon`、或用 `--remote` 連遠端（兩者互斥）就不再加。
///    - 使用者自己已經有叫 `codex` 的函式或別名就不動它。
const POWERSHELL_CWD_SCRIPT: &str = "\
$global:__feditor_prompt = $function:prompt
function global:prompt {
    $p = & $global:__feditor_prompt
    $loc = $ExecutionContext.SessionState.Path.CurrentLocation
    if ($loc.Provider.Name -eq 'FileSystem') {
        [Console]::Write(([char]27) + ']2;feditor:cwd:' + $loc.ProviderPath + ([char]7))
    }
    $p
}
if (-not (Get-Command codex -CommandType Function, Alias -ErrorAction SilentlyContinue)) {
    function global:codex {
        $real = Get-Command codex -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $real) {
            Write-Error 'codex: command not found'
            return
        }
        $extra = @()
        if (-not ($args | Where-Object { $_ -eq '--no-daemon' -or $_ -eq '--remote' -or $_ -like '--remote=*' })) {
            $extra += '--no-daemon'
        }
        & $real.Source @extra @args
    }
}
";

/// 標準 Base64（有補 `=`）。
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// PowerShell 自己有指定要執行的東西（`-Command`、`-File`、`-EncodedCommand`）時，不能再加上我們的。
fn has_command_arg(args: &[String]) -> bool {
    args.iter().any(|a| {
        let name = a.trim_start_matches(['-', '/']).to_ascii_lowercase();
        a.starts_with(['-', '/'])
            && [
                "c",
                "command",
                "f",
                "file",
                "e",
                "ec",
                "encodedcommand",
                "cwa",
                "commandwithargs",
            ]
            .contains(&name.as_str())
    })
}

/// 開 PowerShell 時要多加的參數（`-NoExit -EncodedCommand …`），讓它回報目前資料夾、並定義 `codex` 函式
/// （見 [`POWERSHELL_CWD_SCRIPT`]）；不需要加就是空的。
fn powershell_cwd_args(args: &[String]) -> Vec<String> {
    if has_command_arg(args) {
        return Vec::new();
    }
    let utf16: Vec<u8> = POWERSHELL_CWD_SCRIPT
        .replace('\n', "\r\n")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    vec![
        "-NoExit".to_owned(),
        "-EncodedCommand".to_owned(),
        base64(&utf16),
    ]
}

/// `std::sync::Mutex` 的薄包裝：不會因為別的執行緒 panic 而中毒。
mod parking_lot_free {
    #[derive(Default)]
    pub struct Mutex<T>(std::sync::Mutex<T>);
    impl<T> Mutex<T> {
        pub fn lock(&self) -> std::sync::MutexGuard<'_, T> {
            self.0.lock().unwrap_or_else(|e| e.into_inner())
        }
    }
}

#[derive(Clone)]
pub struct Listener {
    ctx: egui::Context,
    shared: Arc<Shared>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Exit | Event::ChildExit(_) => {
                self.shared.exited.store(true, Ordering::Relaxed);
            }
            // 程式問終端機的問題（游標位置、裝置屬性…），答案要寫回 shell
            Event::PtyWrite(text) => {
                self.shared.note(&format!("reply to program: {:?}", text));
                if let Some(tx) = self.shared.sender.lock().as_ref() {
                    let _ = tx.send(Msg::Input(text.into_bytes().into()));
                }
            }
            Event::Title(title) => {
                if let Some(dir) = parse_cwd_title(&title) {
                    // shell 回報目前資料夾（夾在標題裡）：它正在顯示提示字元，表示前景沒有程式了，程式設的標題作廢
                    *self.shared.cwd.lock() = Some(dir);
                    *self.shared.program_title.lock() = None;
                } else {
                    // 存原始的標題，讀的時候才依「顯示轉圈圈」的設定整理（設定改了馬上生效）
                    *self.shared.program_title.lock() = Some(title);
                }
            }
            Event::ResetTitle => *self.shared.program_title.lock() = None,
            // 讀到並處理了一批程式的輸出
            Event::Wakeup => self.shared.last_output_ms.store(now_ms(), Ordering::Relaxed),
            Event::Bell => {
                self.shared.bells.fetch_add(1, Ordering::Relaxed);
            }
            // 程式用 OSC 52 要求寫入剪貼簿（Claude Code、tmux、vim 在程式自己處理滑鼠選取後都這樣複製）。
            // 只接受寫入；讀取剪貼簿的要求（OSC 52 的 `?`）不回應，免得裡面的程式偷看使用者的剪貼簿。
            Event::ClipboardStore(_, text) => {
                self.ctx.copy_text(text);
            }
            // 程式問「前景／背景／游標／第 N 號顏色是什麼」（OSC 4／10／11／12 的 `?`）：vim、bat、Claude Code 等用它判斷深色或淺色。
            // 還沒畫過第一幀、不知道配色時不回答
            Event::ColorRequest(index, format) => {
                let theme = *self.shared.theme.lock();
                if let (Some(theme), Some(tx)) = (theme, self.shared.sender.lock().as_ref()) {
                    let _ = tx.send(Msg::Input(format(theme.color(index)).into_bytes().into()));
                }
            }
            // 程式問視窗的像素大小（`CSI 14 t`，顯示圖片的程式用它算每格多大）。字元數（`CSI 18 t`）`alacritty_terminal` 自己回答
            Event::TextAreaSizeRequest(format) => {
                let window = *self.shared.window.lock();
                if let (Some(window), Some(tx)) = (window, self.shared.sender.lock().as_ref()) {
                    let reply = format(window);
                    self.shared.note(&format!("reply to program: {reply:?}"));
                    let _ = tx.send(Msg::Input(reply.into_bytes().into()));
                }
            }
            _ => {}
        }
        self.ctx.request_repaint();
    }
}

pub struct Terminal {
    pub term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    shared: Arc<Shared>,
    size: GridSize,
    /// shell 的程序編號（Unix 上用來向作業系統問它目前的資料夾；兩個系統都用來查它有沒有在跑別的程式）。
    pid: u32,
}

/// shell（程序 `pid`）底下有沒有正在執行的程式：有子程序就算。Windows 掃程序快照，
/// 不算主控台的輔助程序（conhost、OpenConsole）；Unix 問 `pgrep -P`（沒有這個指令就當作沒有）。
#[cfg(windows)]
fn has_child_program(pid: u32) -> bool {
    any_foreign_child(&process_list(), pid)
}

/// 目前所有程序：（程序編號, 父程序編號, 小寫檔名）。掃一次作業系統的程序快照；失敗時是空的。
#[cfg(windows)]
pub(crate) fn process_list() -> Vec<(u32, u32, String)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    // SAFETY: 快照把關在這個函式裡，用完就關；`PROCESSENTRY32W` 是純 C 結構，全 0 合法，只需要先填 `dwSize`
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut procs: Vec<(u32, u32, String)> = Vec::new();
        let mut ok = Process32FirstW(snapshot, &mut entry) != 0;
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            procs.push((
                entry.th32ProcessID,
                entry.th32ParentProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase(),
            ));
            ok = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        procs
    }
}

/// 在程序清單裡找 `pid` 底下有沒有「真的程式」。主控台輔助程序不算；
/// 子程序若和 `pid` 同名，是 Scoop 之類的 shim 再啟動的真正 shell，改往它底下找。
#[cfg(any(windows, test))]
fn any_foreign_child(procs: &[(u32, u32, String)], pid: u32) -> bool {
    let Some(root_name) = procs.iter().find(|p| p.0 == pid).map(|p| p.2.as_str()) else {
        return false;
    };
    let mut current = pid;
    for _ in 0..8 {
        let mut next = None;
        for (child, parent, name) in procs {
            if *parent != current || name == "conhost.exe" || name == "openconsole.exe" {
                continue;
            }
            if name == root_name {
                next = Some(*child);
            } else {
                return true;
            }
        }
        match next {
            Some(c) => current = c,
            None => return false,
        }
    }
    false
}

#[cfg(unix)]
fn has_child_program(pid: u32) -> bool {
    std::process::Command::new("pgrep")
        .args(["-P", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// 程序 `pid` 目前的工作資料夾，向作業系統問（Linux 讀 `/proc`，macOS 用 `proc_pidinfo`）。
/// Unix 的 shell（bash、zsh、fish…）換資料夾就是真的 `chdir`，所以不用靠 shell 回報。
#[cfg(target_os = "linux")]
fn process_cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(target_os = "macos")]
fn process_cwd(pid: u32) -> Option<PathBuf> {
    use std::ffi::{CStr, c_void};
    // SAFETY: `proc_vnodepathinfo` 是純 C 結構，全 0 是合法的值；`proc_pidinfo` 最多寫入 `size` 個位元組到它裡面
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            &mut info as *mut _ as *mut c_void,
            size,
        )
    };
    if written != size {
        return None; // 程序已經不在了，或沒有權限
    }
    // SAFETY: 路徑緩衝區（連續 1024 個位元組）以 NUL 結尾，而且活得比這個借用久
    let path = unsafe { CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char) };
    let path = path.to_str().ok().filter(|p| !p.is_empty())?;
    Some(PathBuf::from(path))
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn process_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

/// cmd 的提示字元：在原本的提示字元（沒設就是預設的 `$P$G`）前面加一段標題序列來回報目前的資料夾
/// （`$E` 是 ESC，`$P` 是目前的路徑，`$E\` 結束序列）。
fn cmd_prompt(original: Option<&str>) -> String {
    format!(
        "$E]2;{CWD_TITLE_PREFIX}$P$E\\{}",
        original.filter(|p| !p.is_empty()).unwrap_or("$P$G")
    )
}

/// 要執行的 shell：程式與參數。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// 系統預設的 shell。Unix 用 `$SHELL`（沒有就 `/bin/sh`）；Windows 優先用 PowerShell 7（`pwsh`），
/// 其次 Windows PowerShell，最後才是 `%COMSPEC%`（cmd）。
pub fn default_shell(
    env: &dyn Fn(&str) -> Option<String>,
    exists_in_path: &dyn Fn(&str) -> bool,
) -> ShellCommand {
    if cfg!(windows) {
        for exe in ["pwsh.exe", "powershell.exe"] {
            if exists_in_path(exe) {
                return ShellCommand {
                    program: exe.to_owned(),
                    args: vec!["-NoLogo".to_owned()],
                };
            }
        }
        let cmd = env("COMSPEC")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "cmd.exe".to_owned());
        ShellCommand {
            program: cmd,
            args: Vec::new(),
        }
    } else {
        let sh = env("SHELL")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/sh".to_owned());
        ShellCommand {
            program: sh,
            args: Vec::new(),
        }
    }
}

/// 把「程式 參數…」這樣一行字拆成程式與參數；用雙引號包起來的部分（例如有空白的路徑）算一個詞。
pub fn split_command(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut started = false;
    for c in line.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                started = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(current);
    }
    words
}

/// 要執行的 shell：使用者在設定裡指定了（程式加參數）就用它，沒有就用系統預設的。
pub fn resolve_shell(
    custom: &str,
    env: &dyn Fn(&str) -> Option<String>,
    exists_in_path: &dyn Fn(&str) -> bool,
) -> ShellCommand {
    let mut words = split_command(custom).into_iter();
    match words.next() {
        Some(program) => ShellCommand {
            program,
            args: words.collect(),
        },
        None => default_shell(env, exists_in_path),
    }
}

/// `feditor -e` 後面的字（至少一個）→ 要執行的程式。整個命令寫成一個字串（`-e "vim a.txt"`，有些程式這樣呼叫
/// 終端機）時和 xterm 一樣：找不到叫這個名字的程式，就交給 shell 解析。`exists` 是有沒有這個程式。
pub fn program_command(words: &[String], exists: &dyn Fn(&str) -> bool) -> ShellCommand {
    if let [line] = words
        && line.trim().contains(char::is_whitespace)
        && !exists(line)
    {
        if cfg!(windows) {
            return resolve_shell(line, &|_| None, &|_| false);
        }
        return ShellCommand {
            program: "/bin/sh".to_owned(),
            args: vec!["-c".to_owned(), line.clone()],
        };
    }
    ShellCommand {
        program: words.first().cloned().unwrap_or_default(),
        args: words.iter().skip(1).cloned().collect(),
    }
}

/// 偵測到的一個 shell：顯示名稱，與「指令」（程式加參數，格式同設定裡的 `terminal_shell`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellOption {
    pub label: String,
    pub command: String,
}

/// 路徑有空白就用雙引號包起來，才能放進「程式 參數…」的指令裡。
fn quote_if_needed(path: &str) -> String {
    if path.contains(' ') {
        format!("\"{path}\"")
    } else {
        path.to_owned()
    }
}

/// `/etc/shells`：每行一個 shell 的絕對路徑，`#` 開頭的是註解。
pub fn parse_etc_shells(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with('/'))
        .map(str::to_owned)
        .collect()
}

/// 這台機器上可以用的 shell（依常用程度排序）。`windows` 決定找法：
/// Windows 找 PowerShell 7、Windows PowerShell、cmd、Git Bash、WSL、Nushell；
/// 其他系統用 `$SHELL` 加上 `/etc/shells`（內容放在 `etc_shells`）裡實際存在的 shell。
pub fn shells_for(
    windows: bool,
    env: &dyn Fn(&str) -> Option<String>,
    in_path: &dyn Fn(&str) -> bool,
    file_exists: &dyn Fn(&str) -> bool,
    etc_shells: &str,
) -> Vec<ShellOption> {
    let mut out: Vec<ShellOption> = Vec::new();
    let mut add = |label: &str, command: String| {
        if !out.iter().any(|o| o.command == command || o.label == label) {
            out.push(ShellOption {
                label: label.to_owned(),
                command,
            });
        }
    };
    if windows {
        if in_path("pwsh.exe") {
            add("PowerShell 7", "pwsh -NoLogo".to_owned());
        }
        if in_path("powershell.exe") {
            add("Windows PowerShell", "powershell -NoLogo".to_owned());
        }
        if in_path("cmd.exe") || env("COMSPEC").is_some_and(|c| !c.is_empty()) {
            add("Command Prompt (cmd)", "cmd".to_owned());
        }
        let var = |name: &str| env(name).filter(|v| !v.is_empty());
        let mut git_bash: Vec<String> = Vec::new();
        for (name, rest) in [
            ("ProgramFiles", "Git\\bin\\bash.exe"),
            ("ProgramFiles(x86)", "Git\\bin\\bash.exe"),
            ("LOCALAPPDATA", "Programs\\Git\\bin\\bash.exe"),
            ("USERPROFILE", "scoop\\apps\\git\\current\\bin\\bash.exe"),
        ] {
            if let Some(base) = var(name) {
                git_bash.push(format!("{}\\{rest}", base.trim_end_matches('\\')));
            }
        }
        if let Some(path) = git_bash.into_iter().find(|p| file_exists(p)) {
            add("Git Bash", format!("{} --login -i", quote_if_needed(&path)));
        }
        if in_path("wsl.exe") {
            add("WSL", "wsl".to_owned());
        }
        if in_path("nu.exe") {
            add("Nushell", "nu".to_owned());
        }
    } else {
        let mut paths: Vec<String> = env("SHELL").filter(|s| !s.is_empty()).into_iter().collect();
        for p in parse_etc_shells(etc_shells) {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
        for p in paths.into_iter().filter(|p| file_exists(p)) {
            let name = p.rsplit('/').next().unwrap_or(&p).to_owned();
            add(&name, quote_if_needed(&p));
        }
    }
    out
}

/// 偵測這台機器上可以用的 shell。
pub fn detect_shells() -> Vec<ShellOption> {
    let etc = if cfg!(windows) {
        String::new()
    } else {
        std::fs::read_to_string("/etc/shells").unwrap_or_default()
    };
    shells_for(
        cfg!(windows),
        &|k| std::env::var(k).ok(),
        &exists_in_path,
        &|p| std::path::Path::new(p).is_file(),
        &etc,
    )
}

/// shell 的種類：決定要送進去的指令怎麼加引號、怎麼換資料夾。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    /// bash、zsh、fish、sh…
    Posix,
    PowerShell,
    Cmd,
}

/// 這個程式是不是（給人打指令的）shell。
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn is_shell(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    matches!(
        name,
        "cmd" | "powershell" | "pwsh" | "bash" | "sh" | "zsh" | "fish" | "nu" | "wsl"
    )
}

impl ShellKind {
    /// 由 shell 的程式名稱（可以帶路徑與 `.exe`）判斷。
    pub fn of(program: &str) -> Self {
        let name = program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .to_ascii_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        if name.contains("pwsh") || name.contains("powershell") {
            ShellKind::PowerShell
        } else if name == "cmd" {
            ShellKind::Cmd
        } else {
            ShellKind::Posix
        }
    }

    fn quote(self, text: &str) -> String {
        match self {
            ShellKind::Cmd => format!("\"{text}\""),
            ShellKind::PowerShell => format!("'{}'", text.replace('\'', "''")),
            ShellKind::Posix => format!("'{}'", text.replace('\'', r"'\''")),
        }
    }

    /// 執行 `program args… file extra` 的一行指令（不含換行）。`extra` 是使用者寫的命令列參數，
    /// 原樣接在最後，交給 shell 自己解析（所以引號、變數、萬用字元都照那個 shell 的規則）。
    pub fn run_line(self, program: &str, args: &[String], file: &str, extra: &str) -> String {
        self.command_line(program, args, Some(file), false, extra)
    }

    /// 一般的命令列：`program args… [file] [-- ]extra`。`file` 是 `None` 時不接檔案（`cargo run`）；
    /// `extra_sep` 為真且有額外參數時，額外參數前面加 `--`（交給 `cargo run` 跑的程式本身）。
    pub fn command_line(
        self,
        program: &str,
        args: &[String],
        file: Option<&str>,
        extra_sep: bool,
        extra: &str,
    ) -> String {
        // 固定參數（`-3`、`/c`）只有英數字與 `-/._` 時不加引號：`cmd "/c"` 這樣寫 cmd 會看不懂
        let plain = |a: &str| {
            !a.is_empty()
                && a.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-/._".contains(c))
        };
        let mut words = vec![self.quote(program)];
        words.extend(
            args.iter()
                .map(|a| if plain(a) { a.clone() } else { self.quote(a) }),
        );
        if let Some(file) = file {
            words.push(self.quote(file));
        }
        let extra = extra.trim();
        if !extra.is_empty() {
            if extra_sep {
                words.push("--".to_owned());
            }
            words.push(extra.to_owned());
        }
        let line = words.join(" ");
        // PowerShell 的字串開頭的指令要加呼叫運算子 &
        if self == ShellKind::PowerShell {
            format!("& {line}")
        } else {
            line
        }
    }

    /// 切到資料夾 `dir` 的一行指令（不含換行）。
    pub fn cd_line(self, dir: &str) -> String {
        match self {
            ShellKind::Cmd => format!("cd /d {}", self.quote(dir)),
            ShellKind::PowerShell => format!("Set-Location -LiteralPath {}", self.quote(dir)),
            ShellKind::Posix => format!("cd {}", self.quote(dir)),
        }
    }
}

/// 這個終端機（`custom_shell` 是設定的 shell 指令，空字串是系統預設）用的是哪一種 shell。
pub fn shell_kind(custom_shell: &str) -> ShellKind {
    ShellKind::of(&resolve_shell(custom_shell, &|k| std::env::var(k).ok(), &exists_in_path).program)
}

/// 沒有指定 shell 時實際會用的（系統預設的）shell。
pub fn system_default_shell() -> ShellCommand {
    default_shell(&|k| std::env::var(k).ok(), &exists_in_path)
}

/// 這個選項是不是目前的預設：設定裡有指定就比對指令；沒指定就看它的程式是不是系統預設的 shell。
pub fn is_default_shell(option: &ShellOption, configured: &str, system: &ShellCommand) -> bool {
    let configured = split_command(configured);
    let option_words = split_command(&option.command);
    if configured.is_empty() {
        let stem = |s: &str| {
            std::path::Path::new(s)
                .file_stem()
                .map(|x| x.to_string_lossy().to_lowercase())
        };
        option_words
            .first()
            .is_some_and(|p| stem(p) == stem(&system.program))
    } else {
        option_words == configured
    }
}

/// 指令（程式加參數）裡那個程式的實際檔案路徑：寫了路徑就用它，只有程式名稱就在 PATH 裡找（也試加上 `.exe`）。
/// `path_var` 是 PATH 的內容，`is_file` 判斷檔案存不存在（測試時可以換掉）。
#[cfg(any(windows, test))]
pub fn program_path_in(
    command: &str,
    path_var: Option<&std::ffi::OsStr>,
    is_file: &dyn Fn(&std::path::Path) -> bool,
) -> Option<PathBuf> {
    let program = split_command(command).into_iter().next()?;
    let direct = std::path::Path::new(&program);
    if direct.is_absolute() || direct.components().count() > 1 {
        return is_file(direct).then(|| direct.to_path_buf());
    }
    std::env::split_paths(path_var?).find_map(|dir| {
        [program.clone(), format!("{program}.exe")]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|candidate| is_file(candidate))
    })
}

/// 指令裡那個程式的實際檔案路徑（用目前的 PATH 找）。
#[cfg(windows)]
pub fn program_path(command: &str) -> Option<PathBuf> {
    program_path_in(command, std::env::var_os("PATH").as_deref(), &|p| {
        p.is_file()
    })
}

/// 開 shell 要用的程式、參數與環境變數：一般終端機和管理員終端機共用，兩邊的 shell 才會一樣
/// （PowerShell 回報資料夾、cmd 的提示字元、`TERM` 等）。`extra_env` 是呼叫端要加的（例如 `FEDITOR_TERMINAL`）。
pub fn prepare_shell(
    custom_shell: &str,
    extra_env: HashMap<String, String>,
) -> (ShellCommand, HashMap<String, String>) {
    let shell = resolve_shell(custom_shell, &|k| std::env::var(k).ok(), &exists_in_path);
    prepare_command(shell, extra_env)
}

/// 同 [`prepare_shell`]，要執行的程式已經決定好了。
fn prepare_command(
    mut shell: ShellCommand,
    extra_env: HashMap<String, String>,
) -> (ShellCommand, HashMap<String, String>) {
    if ShellKind::of(&shell.program) == ShellKind::PowerShell {
        let extra = powershell_cwd_args(&shell.args);
        shell.args.extend(extra);
    }
    let mut env = HashMap::from([
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
    ]);
    if let Some((k, v)) = utf8_locale_fix(&|k| std::env::var(k).ok()) {
        env.insert(k.to_owned(), v.to_owned());
    }
    env.extend(extra_env);
    if cfg!(windows) && ShellKind::of(&shell.program) == ShellKind::Cmd {
        env.insert(
            "PROMPT".to_owned(),
            cmd_prompt(std::env::var("PROMPT").ok().as_deref()),
        );
    }
    (shell, env)
}

/// 從 Finder / Dock 啟動的 macOS app 沒有 `LANG`，shell 會落到 C locale，zsh 的行編輯器就把中文
/// 顯示成 `<0080>` 之類的亂碼。有效的 locale（`LC_ALL` > `LC_CTYPE` > `LANG`）不是 UTF-8 時，
/// 回傳要補上的環境變數。只處理 macOS 與 Linux；Windows 不需要。
pub(crate) fn utf8_locale_fix(get: &dyn Fn(&str) -> Option<String>) -> Option<(&'static str, &'static str)> {
    if cfg!(windows) {
        return None;
    }
    let utf8 = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
    for k in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Some(v) = get(k).filter(|v| !v.is_empty()) {
            let l = v.to_ascii_lowercase();
            if l.contains("utf-8") || l.contains("utf8") {
                return None;
            }
            return Some((if k == "LC_ALL" { "LC_ALL" } else { "LC_CTYPE" }, utf8));
        }
    }
    Some(("LANG", utf8))
}

pub(crate) fn exists_in_path(exe: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(exe).is_file()))
}

impl Terminal {
    /// 開一個 shell。`dir` 是起始資料夾；`cell` 是一格的大小（點），只用來告訴 shell 像素尺寸。
    pub fn spawn(
        ctx: &egui::Context,
        size: GridSize,
        cell: (u16, u16),
        dir: Option<PathBuf>,
        custom_shell: &str,
    ) -> std::io::Result<Self> {
        Self::spawn_with_env(ctx, size, cell, dir, custom_shell, HashMap::new())
    }

    /// 同 [`Terminal::spawn`]，另外給 shell 額外的環境變數（例如 `FEDITOR_TERMINAL`）。
    pub fn spawn_with_env(
        ctx: &egui::Context,
        size: GridSize,
        cell: (u16, u16),
        dir: Option<PathBuf>,
        custom_shell: &str,
        extra_env: HashMap<String, String>,
    ) -> std::io::Result<Self> {
        let (shell, env) = prepare_shell(custom_shell, extra_env);
        Self::spawn_prepared(ctx, size, cell, dir, shell, env, false)
    }

    /// 開一個終端機直接執行 `command`（見 [`program_command`]），參數原樣交給它。
    pub fn spawn_command(
        ctx: &egui::Context,
        size: GridSize,
        cell: (u16, u16),
        dir: Option<PathBuf>,
        command: ShellCommand,
        extra_env: HashMap<String, String>,
    ) -> std::io::Result<Self> {
        let (command, env) = prepare_command(command, extra_env);
        Self::spawn_prepared(ctx, size, cell, dir, command, env, true)
    }

    /// `escape_args`：Windows 上把每個參數各自加引號（設定裡的 shell 是使用者自己寫好的一行，不能再加）。
    fn spawn_prepared(
        ctx: &egui::Context,
        size: GridSize,
        cell: (u16, u16),
        dir: Option<PathBuf>,
        shell: ShellCommand,
        env: HashMap<String, String>,
        #[cfg_attr(not(windows), allow(unused_variables))] escape_args: bool,
    ) -> std::io::Result<Self> {
        crate::conpty::ensure_installed(); // Windows：第一次開終端機時才解開隨附的新版 ConPTY
        let options = tty::Options {
            shell: Some(tty::Shell::new(shell.program, shell.args)),
            working_directory: dir.filter(|d| d.is_dir()),
            drain_on_exit: true,
            env,
            #[cfg(target_os = "windows")]
            escape_args,
        };
        let window = window_size(size, cell);
        tty::setup_env();
        let pty = tty::new(&options, window, 0)?;
        #[cfg(unix)]
        let pid = pty.child().id();
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map_or(0, |p| p.get());
        Self::start(ctx, size, window, pty, pid)
    }

    /// 開一個終端機，shell 在 helper 那邊以系統管理員身分執行（見 [`crate::remote_pty`]）。
    /// `remote` 是已經連上 helper 的偽終端機，`pid` 是 helper 回報的 shell 程序編號。
    #[cfg(windows)]
    pub fn spawn_elevated(
        ctx: &egui::Context,
        size: GridSize,
        cell: (u16, u16),
        remote: crate::remote_pty::RemotePty,
        pid: u32,
    ) -> std::io::Result<Self> {
        Self::start(ctx, size, window_size(size, cell), remote, pid)
    }

    /// 接手系統交給預設終端機的主控台程式（見 [`crate::handoff`]）：程式已經在執行，只是把畫面接過來。
    #[cfg(windows)]
    pub fn adopt(
        ctx: &egui::Context,
        size: GridSize,
        cell: (u16, u16),
        handoff: crate::handoff::Handoff,
    ) -> std::io::Result<Self> {
        let pid = handoff.pid();
        let window = window_size(size, cell);
        let pty = crate::remote_pty::RemotePty::from_handoff(
            handoff,
            crate::elevated_proto::Size {
                cols: window.num_cols,
                lines: window.num_lines,
                cell_width: window.cell_width,
                cell_height: window.cell_height,
            },
        );
        Self::start(ctx, size, window, pty, pid)
    }

    /// `spawn_with_env`、`spawn_elevated` 與 `adopt` 共用的後半段：把偽終端機接上畫面格子與事件迴圈。
    fn start<P>(
        ctx: &egui::Context,
        size: GridSize,
        window: WindowSize,
        pty: P,
        pid: u32,
    ) -> std::io::Result<Self>
    where
        P: tty::EventedPty + alacritty_terminal::event::OnResize + Send + 'static,
        P::Reader: Send,
        P::Writer: Send,
    {
        let shared = Arc::new(Shared::default());
        *shared.window.lock() = Some(window);
        let listener = Listener {
            ctx: ctx.clone(),
            shared: shared.clone(),
        };
        // kitty 鍵盤協定預設是關的（關著就不回應程式的 `CSI ? u` 查詢）。Claude Code 靠它才分得出 Shift+Enter
        let config = Config {
            kitty_keyboard: true,
            ..Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        // 輸出先給 pty_tap 看一遍，撈出 OSC 7（目前資料夾）和通知（OSC 9／777／99），這些 alacritty_terminal 不處理
        let tap_shared = shared.clone();
        let tap_ctx = ctx.clone();
        let dump = crate::pty_tap::open_dump();
        if let Some((_, log)) = &dump {
            log.note(&format!("start {}x{}", size.cols, size.lines));
            *shared.log.lock() = Some(log.clone());
        }
        let read_shared = shared.clone();
        let pty = Tapped::new(Box::new(pty), move |osc| tap_shared.on_osc(osc, &tap_ctx))
            .with_on_read(move || {
                read_shared.last_output_ms.store(now_ms(), Ordering::Relaxed);
            })
            .with_dump(dump);
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let sender = event_loop.channel();
        *shared.sender.lock() = Some(sender.clone());
        event_loop.spawn();
        Ok(Self {
            term,
            sender,
            shared,
            size,
            pid,
        })
    }

    /// 視窗大小變了。格數沒變就什麼都不做。
    pub fn resize(&mut self, size: GridSize, cell: (u16, u16)) {
        if size.cols == 0 || size.lines == 0 {
            return;
        }
        // 格子的像素大小變了但格數沒變（字級微調）時，也要讓 `CSI 14 t` 的答案跟著變
        *self.shared.window.lock() = Some(window_size(size, cell));
        if size == self.size {
            return;
        }
        self.size = size;
        self.shared
            .note(&format!("resize {}x{}", size.cols, size.lines));
        let mut term = self.term.lock();
        // 縮放後文字會重排（程式也會重畫），原來選的格子已經不是那段文字，留著會停在錯的地方，所以清掉
        term.selection = None;
        term.resize(size);
        drop(term);
        let _ = self.sender.send(Msg::Resize(window_size(size, cell)));
    }

    /// 把資料送給 shell（當成使用者打的字）。
    pub fn write(&self, bytes: impl Into<std::borrow::Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        self.shared
            .note(&format!("input: {:?}", String::from_utf8_lossy(&bytes)));
        let _ = self.sender.send(Msg::Input(bytes));
    }

    /// 依序送出幾段資料：第一段馬上送，之後每一段都隔 `delay` 再送（在另一條執行緒等，不卡住畫面）。
    /// `delay` 是 `None`（沒指定 `--delay`）時，改成依前一段的長度等到對方消化完才送，見 [`wait_for_settle`]。
    pub fn write_chunks(&self, mut chunks: Vec<Vec<u8>>, delay: Option<std::time::Duration>) {
        if chunks.is_empty() {
            return;
        }
        let first = chunks.remove(0);
        self.write(first.clone());
        if chunks.is_empty() {
            return;
        }
        let sender = self.sender.clone();
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let mut previous = first;
            for chunk in chunks {
                match delay {
                    Some(delay) => std::thread::sleep(delay),
                    None => wait_for_settle(&shared, &previous),
                }
                // 延遲送出的這一段也要留下輸入記錄（FEDITOR_PTY_DUMP），不然查問題時看不到它
                shared.note(&format!("input (delayed): {:?}", String::from_utf8_lossy(&chunk)));
                let _ = sender.send(Msg::Input(chunk.clone().into()));
                previous = chunk;
            }
        });
    }

    /// 告訴終端機目前畫面用的配色，之後程式問顏色時照這個回答。
    pub fn set_theme_colors(&self, colors: ThemeColors) {
        *self.shared.theme.lock() = Some(colors);
    }

    /// 自從上次呼叫之後，有沒有收到鈴聲（BEL）；呼叫一次就清掉。
    pub fn take_bell(&self) -> bool {
        self.shared.bells.swap(0, Ordering::Relaxed) > 0
    }

    /// 裡面執行的程式設的標題（例如 Claude Code 的「✳ Claude Code」）；沒有程式設標題、或它已經結束就是 `None`。
    pub fn program_title(&self) -> Option<String> {
        let raw = self.shared.program_title.lock().clone()?;
        clean_program_title(&raw, SHOW_TITLE_SPINNER.load(Ordering::Relaxed))
    }

    /// 裡面的程式現在是不是忙碌中（標題開頭有轉圈圈，見 [`title_shows_busy`]）。
    pub fn is_busy(&self) -> bool {
        self.shared
            .program_title
            .lock()
            .as_deref()
            .is_some_and(title_shows_busy)
    }

    /// shell 目前所在的資料夾。PowerShell 與 cmd 自己回報（見 [`parse_cwd_title`]）；
    /// Unix 上其他 shell 向作業系統問；Windows 上的其他 shell（Git Bash、WSL…）目前沒有，是 `None`。
    pub fn cwd(&self) -> Option<PathBuf> {
        if let Some(dir) = self.shared.cwd.lock().clone() {
            return Some(dir);
        }
        #[cfg(unix)]
        {
            process_cwd(self.pid)
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    /// shell 底下有沒有正在執行的程式（shell 本身不算）。關閉分頁前用來決定要不要先確認。
    /// 找不到 shell 的程序編號、或 shell 已經結束時是 `false`。
    pub fn has_running_program(&self) -> bool {
        self.pid != 0 && !self.exited() && has_child_program(self.pid)
    }

    /// shell 底下正在執行的 AI Agent 的代號（見 [`crate::agent_resume`]）；沒有、或 shell 已經結束是 `None`。
    pub fn running_agent(&self) -> Option<String> {
        if self.exited() {
            return None;
        }
        crate::agent_resume::detect(self.pid)
    }

    /// shell 已經結束。
    pub fn exited(&self) -> bool {
        self.shared.exited.load(Ordering::Relaxed)
    }

    /// 目前的終端機模式（要不要用應用程式游標鍵、括號貼上…）。
    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn window_size(size: GridSize, cell: (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.lines.min(u16::MAX as usize) as u16,
        num_cols: size.cols.min(u16::MAX as usize) as u16,
        cell_width: cell.0.max(1),
        cell_height: cell.1.max(1),
    }
}

// ── 按鍵編碼 ────────────────────────────────────────────────

/// 把一個按鍵（含修飾鍵）翻成要送給 shell 的位元組；不是終端機要處理的鍵回傳 `None`
/// （一般的可列印字元走文字事件，不走這裡）。`mode` 決定方向鍵的寫法（應用程式游標鍵模式）。
pub fn encode_key(key: egui::Key, mods: egui::Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    use egui::Key::*;
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    // xterm 的修飾鍵參數：1 + shift(1) + alt(2) + ctrl(4)
    let m = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let csi = |final_byte: char| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{final_byte}").into_bytes()
        } else if app_cursor && "ABCDHF".contains(final_byte) {
            format!("\x1bO{final_byte}").into_bytes()
        } else {
            format!("\x1b[{final_byte}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[{n};{m}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let bytes = match key {
        // 一般 Enter 是送出；Shift／Ctrl／Alt+Enter 是「換行但不送出」，要讓 shell 分得出來
        // 程式啟用了 kitty 鍵盤協定（Claude Code 啟動時會要求）就照協定送 `CSI 13;修飾 u`，程式自己分得出 Shift+Enter
        Enter
            if (mods.shift || mods.ctrl || mods.alt)
                && mode.contains(TermMode::DISAMBIGUATE_ESC_CODES) =>
        {
            return Some(format!("\x1b[13;{m}u").into_bytes());
        }
        Enter if mods.shift || mods.ctrl || mods.alt => return Some(modified_enter(mods)),
        Enter => b"\r".to_vec(),
        Tab if mods.shift => b"\x1b[Z".to_vec(),
        Tab => b"\t".to_vec(),
        Escape => b"\x1b".to_vec(),
        Backspace if mods.ctrl => vec![0x08],
        Backspace => vec![0x7f],
        ArrowUp => csi('A'),
        ArrowDown => csi('B'),
        ArrowRight => csi('C'),
        ArrowLeft => csi('D'),
        Home => csi('H'),
        End => csi('F'),
        Insert => tilde(2),
        Delete => tilde(3),
        PageUp => tilde(5),
        PageDown => tilde(6),
        F1 => ss3_or_csi(m, 'P'),
        F2 => ss3_or_csi(m, 'Q'),
        F3 => ss3_or_csi(m, 'R'),
        F4 => ss3_or_csi(m, 'S'),
        F5 => tilde(15),
        F6 => tilde(17),
        F7 => tilde(18),
        F8 => tilde(19),
        F9 => tilde(20),
        F10 => tilde(21),
        F11 => tilde(23),
        F12 => tilde(24),
        Space if mods.ctrl => vec![0],
        // Ctrl+字母：控制字元（Ctrl+C = 0x03…）。Ctrl+C／X／V 是複製、剪下、貼上，由呼叫端處理
        k if mods.ctrl && !mods.command_only_mac() => {
            // 只有單一字母的鍵（A～Z）才有對應的控制字元。名字比較長的鍵（ControlLeft、ShiftLeft、AltLeft…，
            // 單按修飾鍵本身也是一個按鍵事件）不能拿名字的第一個字母當字母用，否則單按 Ctrl 就變成 Ctrl+C
            let name = k.name();
            let mut letters = name.chars();
            let c = letters
                .next()
                .filter(char::is_ascii_alphabetic)
                .filter(|_| letters.next().is_none())?;
            let byte = (c.to_ascii_uppercase() as u8) & 0x1f;
            if mods.alt {
                vec![0x1b, byte]
            } else {
                vec![byte]
            }
        }
        _ => return None,
    };
    Some(bytes)
}

/// 帶修飾鍵的 Enter。Windows 的 ConPTY 只認得 win32-input-mode 序列才分得出 Shift／Ctrl／Alt（PSReadLine 的
/// Shift+Enter 就是「換行不送出」）：送按下與放開兩個事件。其他系統用 `ESC CR`（Shift、Alt）與 `LF`（Ctrl），
/// 這是 bash、zsh、fish 常見的換行寫法。
fn modified_enter(mods: egui::Modifiers) -> Vec<u8> {
    if cfg!(windows) {
        let state =
            0x10 * u32::from(mods.shift) + 0x08 * u32::from(mods.ctrl) + 0x02 * u32::from(mods.alt);
        // 字元欄：Windows 上 Ctrl+Enter 產生的字元是 LF（10），不是 CR（13）。
        // Node 程式（Claude Code）只看字元，靠這個才分得出 Ctrl+Enter 是換行
        let ch = if mods.ctrl && !mods.alt { 10 } else { 13 };
        format!("\x1b[13;28;{ch};1;{state};1_\x1b[13;28;{ch};0;{state};1_").into_bytes()
    } else if mods.ctrl && !mods.alt {
        vec![b'\n']
    } else {
        b"\x1b\r".to_vec()
    }
}

fn ss3_or_csi(m: u8, final_byte: char) -> Vec<u8> {
    if m > 1 {
        format!("\x1b[1;{m}{final_byte}").into_bytes()
    } else {
        format!("\x1bO{final_byte}").into_bytes()
    }
}

trait ModsExt {
    /// 只按了 macOS 的 Command（不是 Ctrl）。
    fn command_only_mac(&self) -> bool;
}

impl ModsExt for egui::Modifiers {
    fn command_only_mac(&self) -> bool {
        self.mac_cmd && !self.ctrl
    }
}

/// 滑鼠事件要送給程式時的編碼（程式用 `ESC[?1000h` 這類序列要求了滑鼠回報）。
/// `button` 是 0 左鍵、1 中鍵、2 右鍵、3 沒有按鍵（只有移動）、64 滾輪往上、65 滾輪往下；
/// `col`、`row` 從 0 起算；`release` 是放開按鍵；`motion` 是移動中。
/// 程式要求 SGR 格式（`ESC[?1006h`）就用 SGR，否則用傳統格式（座標超過 223 的格子送不出去，回傳 `None`）。
pub fn encode_mouse(
    button: u8,
    col: usize,
    row: usize,
    release: bool,
    mods: egui::Modifiers,
    motion: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let mut code = button;
    if mods.shift {
        code += 4;
    }
    if mods.alt {
        code += 8;
    }
    if mods.ctrl {
        code += 16;
    }
    if motion {
        code += 32;
    }
    let (x, y) = (col + 1, row + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        let last = if release { 'm' } else { 'M' };
        Some(format!("\x1b[<{code};{x};{y}{last}").into_bytes())
    } else {
        if x > 223 || y > 223 {
            return None;
        }
        // 傳統格式的放開不分哪個鍵，一律是 3
        let b = if release { 3 + (code & !3) } else { code };
        Some(vec![0x1b, b'[', b'M', 32 + b, 32 + x as u8, 32 + y as u8])
    }
}

/// 只有按鍵事件、沒有文字事件的 Alt+字母／數字（輸入法吃掉文字時）：補成 ESC＋字元。
/// 沒有按 Alt、或同時按了 Ctrl／Command 的不處理。
pub fn alt_letter_fallback(key: egui::Key, mods: egui::Modifiers) -> Option<Vec<u8>> {
    if !mods.alt || mods.ctrl || mods.command || mods.mac_cmd {
        return None;
    }
    let name = key.name();
    let mut chars = name.chars();
    let c = chars
        .next()
        .filter(char::is_ascii_alphanumeric)
        .filter(|_| chars.next().is_none())?;
    let c = if mods.shift {
        c.to_ascii_uppercase()
    } else {
        c.to_ascii_lowercase()
    };
    Some(alt_text(&c.to_string()))
}

/// Alt＋可列印字元：前面加 ESC（讓 shell 當成 Meta 鍵）。
pub fn alt_text(text: &str) -> Vec<u8> {
    let mut out = vec![0x1b];
    out.extend_from_slice(text.as_bytes());
    out
}

/// 拖進終端機的檔案或資料夾：路徑之間用空格隔開；只有安全字元就原樣貼上，有空白或特殊字元才依 shell 的規則加引號。
pub fn dropped_paths_text(kind: ShellKind, paths: &[PathBuf]) -> String {
    let plain = |c: char| {
        c.is_alphanumeric() || "-_./:~".contains(c) || (c == '\\' && kind != ShellKind::Posix)
    };
    paths
        .iter()
        .map(|p| {
            let text = p.to_string_lossy();
            if !text.is_empty() && text.chars().all(plain) {
                text.into_owned()
            } else {
                kind.quote(&text)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 命令列 `send -k` 的按鍵寫法：`Enter`、`Esc`、`Tab`、`Space`、`Backspace`、`Delete`、`Insert`、`Home`、`End`、
/// `PageUp`、`PageDown`、`Up`／`Down`／`Left`／`Right`、`F1`～`F12`、單一字母或數字，前面可以用 `+` 接
/// `Ctrl`、`Shift`、`Alt`（例如 `Ctrl+C`、`Alt+B`、`Ctrl+Shift+Left`）。不分大小寫。
pub fn parse_key(spec: &str) -> Result<(egui::Key, egui::Modifiers), String> {
    let mut mods = egui::Modifiers::NONE;
    let mut parts: Vec<&str> = spec.split('+').map(str::trim).collect();
    let name = parts
        .pop()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| format!("不認得的按鍵：{spec}"))?;
    for m in parts {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "shift" => mods.shift = true,
            "alt" | "option" => mods.alt = true,
            _ => {
                return Err(format!(
                    "不認得的修飾鍵「{m}」（可用 Ctrl、Shift、Alt）：{spec}"
                ));
            }
        }
    }
    let lower = name.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "enter" | "return" => "Enter",
        "esc" | "escape" => "Escape",
        "tab" => "Tab",
        "space" => "Space",
        "backspace" | "bs" => "Backspace",
        "delete" | "del" => "Delete",
        "insert" | "ins" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" => "PageDown",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        _ => name,
    };
    let canonical = if canonical.len() == 1 {
        canonical.to_ascii_uppercase()
    } else if canonical.starts_with(['f', 'F']) {
        canonical.to_ascii_uppercase()
    } else {
        canonical.to_owned()
    };
    egui::Key::from_name(&canonical)
        .map(|k| (k, mods))
        .ok_or_else(|| format!("不認得的按鍵：{spec}"))
}

/// 一個按鍵要送給 shell 的位元組。沒有修飾鍵（或只有 Shift）的字母、數字就是那個字元；Alt 加字元是 ESC 加字元；
/// 其餘照一般按鍵編碼（方向鍵、Ctrl+字母…）。
fn key_bytes(key: egui::Key, mods: egui::Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let name = key.name();
    let mut chars = name.chars();
    let single = chars
        .next()
        .filter(char::is_ascii_alphanumeric)
        .filter(|_| chars.next().is_none());
    if let Some(c) = single.filter(|_| !mods.ctrl) {
        let c = if mods.shift {
            c.to_ascii_uppercase()
        } else {
            c.to_ascii_lowercase()
        };
        return Some(if mods.alt {
            alt_text(&c.to_string())
        } else {
            c.to_string().into_bytes()
        });
    }
    encode_key(key, mods, mode)
}

/// `--send` 的內容換成要寫進 shell 的位元組：文字照打（換行是 `\r`），`paste` 時改用括號貼上（見 [`paste_bytes`]）；
/// 按鍵依 [`parse_key`] 編碼。
pub fn send_bytes(
    items: &[crate::cli::SendItem],
    paste: bool,
    mode: TermMode,
) -> Result<Vec<u8>, String> {
    Ok(send_chunks(items, paste, mode)?.concat())
}

/// 貼上和後面的按鍵（例如 Enter）之間，不管多短至少要等多久再送。
/// Codex 這類程式會把「貼上之後馬上來的 Enter」當成貼上內容的換行，不會送出；實測 50ms 不夠、150ms 可以。
pub const PASTE_ENTER_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

/// 沒指定 `--delay` 時，貼上之後等多久才送後面的按鍵：程式消化貼上文字的時間和長度成正比（Windows 上的 Codex
/// 是把貼上拆成一連串按鍵事件逐一處理，處理時完全不輸出，所以看畫面或「輸出安靜」都判斷不出來），
/// 實測固定 200～500ms 對長文字會失敗（1070 字元要 0.8 秒以上）。這裡取 200ms + 每字 1.5ms，上限 8 秒。
const PASTE_PER_CHAR: std::time::Duration = std::time::Duration::from_micros(1500);
const PASTE_SCALED_MAX: std::time::Duration = std::time::Duration::from_secs(8);
/// 輸出要安靜多久才算對方處理完，以及最多等多久（程式一直在輸出，例如轉圈圈，就等到上限為止）。
const PASTE_QUIET: std::time::Duration = std::time::Duration::from_millis(300);
const PASTE_QUIET_MAX: std::time::Duration = std::time::Duration::from_secs(5);
/// 最後再多等一下，讓對方的「貼上之後的 Enter 當換行」視窗（Codex 是 120ms）過去。
const PASTE_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

/// 貼上 `pasted` 之後、沒指定 `--delay` 時的最短等待時間（見 [`PASTE_PER_CHAR`]）。
pub fn auto_delay(pasted: &[u8]) -> std::time::Duration {
    let chars = String::from_utf8_lossy(pasted).chars().count() as u32;
    (PASTE_ENTER_DELAY + PASTE_PER_CHAR * chars).min(PASTE_SCALED_MAX)
}

/// 貼上 `pasted` 之後、送後面的按鍵之前：先等 [`auto_delay`]，再等到程式的輸出安靜了 [`PASTE_QUIET`]
/// （最多 [`PASTE_QUIET_MAX`]），最後多等 [`PASTE_SETTLE`]。
fn wait_for_settle(shared: &Shared, pasted: &[u8]) {
    std::thread::sleep(auto_delay(pasted));
    let deadline = std::time::Instant::now() + PASTE_QUIET_MAX;
    let quiet_ms = PASTE_QUIET.as_millis() as u64;
    while std::time::Instant::now() < deadline
        && now_ms().saturating_sub(shared.last_output_ms.load(Ordering::Relaxed)) < quiet_ms
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::thread::sleep(PASTE_SETTLE);
}
/// 和 [`send_bytes`] 一樣，但用 `paste` 時，貼上的文字之後的內容會另成一段，
/// 呼叫端要隔 [`PASTE_ENTER_DELAY`] 再送（見 [`Term::write_chunks`]）；沒用 `paste` 就只有一段。
///
/// 程式有沒有開括號貼上模式都要分段：Windows 上的 Codex 在 FEditor 眼中沒開括號貼上，文字是當成快速打字送進去的，
/// 緊接在後面的 Enter 會被它的「貼上偵測」當成換行而不送出（實測：輸入列留著文字、游標在下一行）。
pub fn send_chunks(
    items: &[crate::cli::SendItem],
    paste: bool,
    mode: TermMode,
) -> Result<Vec<Vec<u8>>, String> {
    let split = paste;
    let mut chunks: Vec<Vec<u8>> = vec![Vec::new()];
    let mut after_paste = false;
    for item in items {
        if split && after_paste && chunks.last().is_some_and(|c| !c.is_empty()) {
            chunks.push(Vec::new());
        }
        after_paste = false;
        let out = chunks.last_mut().expect("至少有一段");
        match item {
            crate::cli::SendItem::Text(text) if paste => {
                out.extend(if mode.contains(TermMode::BRACKETED_PASTE) {
                    paste_bytes(text, mode)
                } else {
                    // 沒有括號貼上可用（例如 Windows 上的 Codex）：換行送 LF（Ctrl+J）。CR 是 Enter，
                    // 文字長了、分批送到的間隔一拉長，程式就會把中間的 Enter 當成送出，一則訊息被拆成好幾則
                    // （實測 30 行被拆開）；LF 在 Codex、readline 這類輸入框都是「只換行」。
                    text.replace("\r\n", "\n").replace('\r', "\n").into_bytes()
                });
                after_paste = true;
            }
            crate::cli::SendItem::Text(text) => {
                out.extend(text.replace("\r\n", "\r").replace('\n', "\r").into_bytes())
            }
            crate::cli::SendItem::Stdin | crate::cli::SendItem::File(_) => {
                return Err("內部錯誤：標準輸入或檔案還沒讀進來".to_owned());
            }
            crate::cli::SendItem::Key(spec) => {
                let (key, mods) = parse_key(spec)?;
                out.extend(
                    key_bytes(key, mods, mode)
                        .ok_or_else(|| format!("這個按鍵沒辦法送進終端機：{spec}"))?,
                );
            }
        }
    }
    Ok(chunks)
}

/// 貼上的文字：換行統一成 `\r`；shell 要求括號貼上模式時加上包裝，並去掉文字裡會提早結束它的序列。
pub fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    let body = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        let body = body.replace("\x1b[201~", "");
        let mut out = b"\x1b[200~".to_vec();
        out.extend_from_slice(body.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        body.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_letters_without_a_text_event_become_esc_plus_letter() {
        let alt = egui::Modifiers::ALT;
        assert_eq!(
            alt_letter_fallback(egui::Key::V, alt),
            Some(b"\x1bv".to_vec())
        );
        assert_eq!(
            alt_letter_fallback(egui::Key::V, egui::Modifiers { shift: true, ..alt }),
            Some(b"\x1bV".to_vec())
        );
        assert_eq!(
            alt_letter_fallback(egui::Key::Num1, alt),
            Some(b"\x1b1".to_vec())
        );
        assert_eq!(
            alt_letter_fallback(egui::Key::V, egui::Modifiers::NONE),
            None
        );
        assert_eq!(
            alt_letter_fallback(egui::Key::V, egui::Modifiers::ALT | egui::Modifiers::CTRL),
            None
        );
        assert_eq!(alt_letter_fallback(egui::Key::ArrowUp, alt), None);
    }

    #[test]
    fn a_shim_relaunching_the_same_shell_is_not_a_running_program() {
        let p = |id: u32, parent: u32, name: &str| (id, parent, name.to_owned());
        // shim pwsh → 真 pwsh（只有 OpenConsole 和它）：不算
        let idle = [
            p(1, 0, "pwsh.exe"),
            p(2, 1, "openconsole.exe"),
            p(3, 1, "pwsh.exe"),
        ];
        assert!(!any_foreign_child(&idle, 1));
        // 真 pwsh 底下跑了 ping：算
        let busy = [
            p(1, 0, "pwsh.exe"),
            p(3, 1, "pwsh.exe"),
            p(4, 3, "ping.exe"),
        ];
        assert!(any_foreign_child(&busy, 1));
        // 沒有 shim 的情況照舊
        assert!(any_foreign_child(
            &[p(1, 0, "pwsh.exe"), p(4, 1, "ping.exe")],
            1
        ));
        assert!(!any_foreign_child(&[p(1, 0, "pwsh.exe")], 1));
    }

    #[test]
    fn shell_kinds_are_told_apart_by_program_name() {
        assert_eq!(ShellKind::of("pwsh"), ShellKind::PowerShell);
        assert_eq!(
            ShellKind::of(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            ShellKind::PowerShell
        );
        assert_eq!(ShellKind::of("CMD.EXE"), ShellKind::Cmd);
        assert_eq!(
            ShellKind::of(r"C:\Windows\System32\cmd.exe"),
            ShellKind::Cmd
        );
        assert_eq!(ShellKind::of("/bin/zsh"), ShellKind::Posix);
        assert_eq!(ShellKind::of("nu"), ShellKind::Posix);
    }

    #[test]
    fn shells_are_told_apart_from_ordinary_programs() {
        for shell in [r"C:\Windows\System32\cmd.exe", "PowerShell.EXE", "/bin/zsh", "wsl"] {
            assert!(is_shell(shell), "{shell}");
        }
        for program in [r"C:\Python\python.exe", "cmdkey.exe", "/usr/bin/top", ""] {
            assert!(!is_shell(program), "{program}");
        }
    }

    #[test]
    fn run_and_cd_lines_are_quoted_for_each_shell() {
        let args = vec!["-3".to_owned()];
        assert_eq!(
            ShellKind::Posix.run_line("/my dir/python", &args, "/p/it's.py", ""),
            r"'/my dir/python' -3 '/p/it'\''s.py'"
        );
        assert_eq!(
            ShellKind::PowerShell.run_line(r"C:\Program Files\py.exe", &args, r"C:\it's\a.py", ""),
            r"& 'C:\Program Files\py.exe' -3 'C:\it''s\a.py'"
        );
        assert_eq!(
            ShellKind::Cmd.run_line(
                r"C:\Windows\System32\cmd.exe",
                &["/c".to_owned()],
                r"C:\a b\x.bat",
                "/q"
            ),
            r#""C:\Windows\System32\cmd.exe" /c "C:\a b\x.bat" /q"#
        );
        assert_eq!(
            ShellKind::Cmd.run_line(r"C:\py.exe", &[], r"C:\a b\a.py", ""),
            r#""C:\py.exe" "C:\a b\a.py""#
        );
        // 命令列參數原樣接在最後（前後空白去掉），交給 shell 解析
        assert_eq!(
            ShellKind::Posix.run_line("python", &[], "a.py", "  --port 8080 \"x y\"  "),
            r#"'python' 'a.py' --port 8080 "x y""#
        );
        assert_eq!(
            ShellKind::Posix.run_line("python", &[], "a.py", "   "),
            "'python' 'a.py'",
            "只有空白就當沒有"
        );
        // 專案命令：不接檔案；額外參數放在 -- 後面
        assert_eq!(
            ShellKind::Posix.command_line("/u/cargo", &["run".to_owned()], None, true, "--port 1"),
            "'/u/cargo' run -- --port 1"
        );
        assert_eq!(
            ShellKind::Posix.command_line(
                "/u/cargo",
                &["build".to_owned()],
                None,
                false,
                "--release"
            ),
            "'/u/cargo' build --release"
        );
        assert_eq!(
            ShellKind::Posix.command_line("/u/cargo", &["run".to_owned()], None, true, "  "),
            "'/u/cargo' run",
            "沒有額外參數就不加 --"
        );
        assert_eq!(
            ShellKind::Posix.command_line("uv", &["run".to_owned()], Some("a b.py"), true, "-v"),
            "'uv' run 'a b.py' -- -v"
        );
        assert_eq!(ShellKind::Posix.cd_line("/a b"), "cd '/a b'");
        assert_eq!(
            ShellKind::PowerShell.cd_line(r"C:\a b"),
            r"Set-Location -LiteralPath 'C:\a b'"
        );
        assert_eq!(ShellKind::Cmd.cd_line(r"D:\a b"), r#"cd /d "D:\a b""#);
    }

    #[test]
    fn a_program_can_put_text_on_the_clipboard_with_osc_52_but_not_read_it() {
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let ctx = egui::Context::default();
        let size = GridSize { cols: 20, lines: 3 };
        let listener = Listener {
            ctx: ctx.clone(),
            shared: Arc::new(Shared::default()),
        };
        let mut term = Term::new(Config::default(), &size, listener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        // "hello 你好" 的 base64；後面再問一次剪貼簿內容（`?`），不該有人回答
        parser.advance(&mut term, b"\x1b]52;c;aGVsbG8g5L2g5aW9\x07\x1b]52;c;?\x07");
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let copied: Vec<String> = output
            .platform_output
            .commands
            .iter()
            .filter_map(|c| {
                if let egui::OutputCommand::CopyText(t) = c {
                    Some(t.clone())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(copied, vec!["hello 你好".to_owned()]);
    }

    #[test]
    fn color_questions_are_answered_from_the_current_theme() {
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let theme = ThemeColors {
            fg: Rgb { r: 1, g: 2, b: 3 },
            bg: Rgb {
                r: 10,
                g: 20,
                b: 30,
            },
            cursor: Rgb { r: 7, g: 8, b: 9 },
            ansi: std::array::from_fn(|i| Rgb {
                r: i as u8,
                g: 0,
                b: 0,
            }),
        };
        // 色立方與灰階用標準值
        assert_eq!(theme.color(16), Rgb { r: 0, g: 0, b: 0 });
        assert_eq!(theme.color(196), Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(
            theme.color(255),
            Rgb {
                r: 238,
                g: 238,
                b: 238
            }
        );
        assert_eq!(theme.color(5), Rgb { r: 5, g: 0, b: 0 });

        #[derive(Clone)]
        struct Asked(Arc<std::sync::Mutex<Vec<String>>>, ThemeColors);
        impl EventListener for Asked {
            fn send_event(&self, event: Event) {
                if let Event::ColorRequest(index, format) = event {
                    self.0.lock().unwrap().push(format(self.1.color(index)));
                }
            }
        }
        let asked = Asked(Arc::default(), theme);
        let size = GridSize { cols: 20, lines: 3 };
        let mut term = Term::new(Config::default(), &size, asked.clone());
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        // 問背景色（OSC 11）、前景色（OSC 10）、游標色（OSC 12）、第 1 號顏色（OSC 4）
        parser.advance(
            &mut term,
            b"\x1b]11;?\x07\x1b]10;?\x07\x1b]12;?\x07\x1b]4;1;?\x07",
        );
        let answers = asked.0.lock().unwrap().clone();
        assert_eq!(
            answers,
            vec![
                "\x1b]11;rgb:0a0a/1414/1e1e\x07".to_owned(),
                "\x1b]10;rgb:0101/0202/0303\x07".to_owned(),
                "\x1b]12;rgb:0707/0808/0909\x07".to_owned(),
                "\x1b]4;1;rgb:0101/0000/0000\x07".to_owned(),
            ]
        );
    }

    #[test]
    fn window_size_in_pixels_is_answered_from_the_cell_size() {
        use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
        let size = GridSize { cols: 20, lines: 3 };
        let window = window_size(size, (9, 18));
        #[derive(Clone)]
        struct Asked(Arc<std::sync::Mutex<Vec<String>>>, WindowSize);
        impl EventListener for Asked {
            fn send_event(&self, event: Event) {
                match event {
                    Event::TextAreaSizeRequest(format) => {
                        self.0.lock().unwrap().push(format(self.1))
                    }
                    Event::PtyWrite(text) => self.0.lock().unwrap().push(text),
                    _ => {}
                }
            }
        }
        let asked = Asked(Arc::default(), window);
        let mut term = Term::new(Config::default(), &size, asked.clone());
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        // `CSI 14 t` 問像素大小（高;寬）、`CSI 18 t` 問字元數（行;列）
        parser.advance(&mut term, b"\x1b[14t\x1b[18t");
        let answers = asked.0.lock().unwrap().clone();
        assert_eq!(
            answers,
            vec!["\x1b[4;54;180t".to_owned(), "\x1b[8;3;20t".to_owned()]
        );
    }

    use egui::{Key, Modifiers};

    const NONE: Modifiers = Modifiers::NONE;
    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };

    fn enc(key: Key, mods: Modifiers) -> Option<String> {
        encode_key(key, mods, TermMode::NONE).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    #[test]
    fn enter_with_modifiers_is_not_a_plain_submit() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        for mods in [
            shift,
            CTRL,
            Modifiers {
                alt: true,
                ..Modifiers::NONE
            },
        ] {
            let s = enc(Key::Enter, mods).unwrap();
            assert_ne!(s, "\r");
            assert!(s.len() > 1 || s == "\n");
        }
        if cfg!(windows) {
            assert_eq!(
                enc(Key::Enter, shift).as_deref(),
                Some("\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_")
            );
        }
    }

    #[test]
    fn enter_with_modifiers_follows_the_kitty_protocol_when_the_program_asks_for_it() {
        let kitty = TermMode::DISAMBIGUATE_ESC_CODES;
        let s = |m| String::from_utf8(encode_key(Key::Enter, m, kitty).unwrap()).unwrap();
        assert_eq!(s(Modifiers::SHIFT), "\x1b[13;2u");
        assert_eq!(
            s(Modifiers {
                alt: true,
                ..Modifiers::NONE
            }),
            "\x1b[13;3u"
        );
        assert_eq!(s(CTRL), "\x1b[13;5u");
        assert_eq!(
            encode_key(Key::Enter, NONE, kitty),
            Some(b"\r".to_vec()),
            "沒有修飾鍵的 Enter 還是 CR"
        );
    }

    #[test]
    fn special_keys_become_the_usual_escape_sequences() {
        assert_eq!(enc(Key::Enter, NONE).as_deref(), Some("\r"));
        assert_eq!(enc(Key::Backspace, NONE).as_deref(), Some("\x7f"));
        assert_eq!(enc(Key::Tab, NONE).as_deref(), Some("\t"));
        assert_eq!(enc(Key::Tab, Modifiers::SHIFT).as_deref(), Some("\x1b[Z"));
        assert_eq!(enc(Key::ArrowUp, NONE).as_deref(), Some("\x1b[A"));
        assert_eq!(enc(Key::Delete, NONE).as_deref(), Some("\x1b[3~"));
        assert_eq!(enc(Key::PageDown, NONE).as_deref(), Some("\x1b[6~"));
        assert_eq!(enc(Key::F1, NONE).as_deref(), Some("\x1bOP"));
        assert_eq!(enc(Key::F5, NONE).as_deref(), Some("\x1b[15~"));
        // 修飾鍵：Ctrl+→ 是 ESC [ 1 ; 5 C
        assert_eq!(enc(Key::ArrowRight, CTRL).as_deref(), Some("\x1b[1;5C"));
        assert_eq!(
            enc(Key::ArrowLeft, Modifiers::ALT).as_deref(),
            Some("\x1b[1;3D")
        );
    }

    #[test]
    fn pressing_a_modifier_key_alone_sends_nothing() {
        // 單按 Ctrl／Shift／Alt 本身也是按鍵事件（Key::ControlLeft…），名字的第一個字母不能被當成 Ctrl+字母
        for key in [
            Key::ControlLeft,
            Key::ControlRight,
            Key::ShiftLeft,
            Key::ShiftRight,
            Key::AltLeft,
            Key::AltRight,
            Key::SuperLeft,
        ] {
            let all = Modifiers {
                ctrl: true,
                shift: true,
                alt: true,
                ..Modifiers::NONE
            };
            for mods in [CTRL, Modifiers::SHIFT, Modifiers::ALT, all] {
                assert_eq!(
                    encode_key(key, mods, TermMode::NONE),
                    None,
                    "{key:?} {mods:?}"
                );
            }
        }
        // 名字比較長的一般鍵也一樣：Copy／Cut／Paste 專用鍵不是 Ctrl+C／X／V
        assert_eq!(encode_key(Key::Copy, CTRL, TermMode::NONE), None);
        // 真的字母鍵不受影響
        assert_eq!(encode_key(Key::C, CTRL, TermMode::NONE), Some(vec![3]));
        assert_eq!(encode_key(Key::Z, CTRL, TermMode::NONE), Some(vec![26]));
    }

    #[test]
    fn application_cursor_mode_changes_plain_arrows_only() {
        let app = TermMode::APP_CURSOR;
        let s = |k, m| String::from_utf8(encode_key(k, m, app).unwrap()).unwrap();
        assert_eq!(s(Key::ArrowUp, NONE), "\x1bOA");
        assert_eq!(s(Key::Home, NONE), "\x1bOH");
        assert_eq!(s(Key::ArrowUp, CTRL), "\x1b[1;5A", "有修飾鍵時照舊");
        assert_eq!(s(Key::PageUp, NONE), "\x1b[5~", "不是游標鍵");
    }

    #[test]
    fn ctrl_letters_are_control_characters_and_plain_letters_are_not_handled_here() {
        assert_eq!(encode_key(Key::C, CTRL, TermMode::NONE), Some(vec![3]));
        assert_eq!(encode_key(Key::D, CTRL, TermMode::NONE), Some(vec![4]));
        assert_eq!(encode_key(Key::L, CTRL, TermMode::NONE), Some(vec![12]));
        assert_eq!(encode_key(Key::Space, CTRL, TermMode::NONE), Some(vec![0]));
        assert_eq!(
            encode_key(Key::A, NONE, TermMode::NONE),
            None,
            "一般字母走文字事件"
        );
        assert_eq!(encode_key(Key::Num1, CTRL, TermMode::NONE), None);
    }

    #[test]
    fn commands_split_into_program_and_arguments_and_a_custom_shell_overrides_the_default() {
        assert_eq!(split_command("pwsh -NoLogo"), vec!["pwsh", "-NoLogo"]);
        assert_eq!(
            split_command("  bash   --login  -i "),
            vec!["bash", "--login", "-i"]
        );
        assert_eq!(
            split_command(r#""C:\Program Files\Git\bin\bash.exe" --login"#),
            vec![r"C:\Program Files\Git\bin\bash.exe", "--login"]
        );
        assert_eq!(split_command(""), Vec::<String>::new());
        assert_eq!(split_command("   "), Vec::<String>::new());
        assert_eq!(
            split_command(r#"x "" y"#),
            vec!["x", "", "y"],
            "空的引號是一個空的參數"
        );
        let env = |_: &str| None;
        let any = |_: &str| true;
        let custom = resolve_shell("nu --no-config", &env, &any);
        assert_eq!(
            (custom.program.as_str(), custom.args.as_slice()),
            ("nu", &["--no-config".to_owned()][..])
        );
        assert_eq!(
            resolve_shell("", &env, &any),
            default_shell(&env, &any),
            "沒指定就用系統預設的"
        );
    }

    #[test]
    fn windows_shells_are_found_from_the_path_and_known_git_bash_locations() {
        let env = |k: &str| match k {
            "ProgramFiles" => Some("C:\\Program Files".to_owned()),
            "COMSPEC" => Some("C:\\Windows\\System32\\cmd.exe".to_owned()),
            _ => None,
        };
        let in_path =
            |exe: &str| matches!(exe, "pwsh.exe" | "powershell.exe" | "cmd.exe" | "wsl.exe");
        let exists = |p: &str| p == "C:\\Program Files\\Git\\bin\\bash.exe";
        let list = shells_for(true, &env, &in_path, &exists, "");
        let labels: Vec<&str> = list.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "PowerShell 7",
                "Windows PowerShell",
                "Command Prompt (cmd)",
                "Git Bash",
                "WSL"
            ]
        );
        assert_eq!(list[0].command, "pwsh -NoLogo");
        assert_eq!(
            list[3].command, "\"C:\\Program Files\\Git\\bin\\bash.exe\" --login -i",
            "路徑有空白要加引號"
        );
        // 指令可以被拆回程式與參數
        assert_eq!(
            split_command(&list[3].command),
            vec!["C:\\Program Files\\Git\\bin\\bash.exe", "--login", "-i"]
        );
        // 什麼都沒有：清單是空的（不會報錯）
        assert!(shells_for(true, &|_| None, &|_| false, &|_| false, "").is_empty());
    }

    #[test]
    fn unix_shells_come_from_the_shell_variable_and_etc_shells_without_duplicates() {
        let env = |k: &str| (k == "SHELL").then(|| "/usr/bin/zsh".to_owned());
        let exists = |p: &str| {
            matches!(
                p,
                "/usr/bin/zsh" | "/bin/bash" | "/usr/bin/bash" | "/bin/sh"
            )
        };
        let etc = "# 可用的 shell\n/bin/sh\n/bin/bash\n/usr/bin/bash\n/usr/bin/zsh\n/usr/bin/fish\nnologin\n";
        assert_eq!(
            parse_etc_shells(etc),
            vec![
                "/bin/sh",
                "/bin/bash",
                "/usr/bin/bash",
                "/usr/bin/zsh",
                "/usr/bin/fish"
            ]
        );
        let list = shells_for(false, &env, &|_| false, &exists, etc);
        let labels: Vec<&str> = list.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["zsh", "sh", "bash"],
            "$SHELL 排第一；不存在的（fish）略過；同名的只留第一個"
        );
        assert_eq!(list[0].command, "/usr/bin/zsh");
        // 沒有 /etc/shells 也至少有 $SHELL
        assert_eq!(shells_for(false, &env, &|_| false, &exists, "").len(), 1);
    }

    #[test]
    fn the_default_option_follows_the_setting_or_the_system_default_program() {
        let pwsh = ShellOption {
            label: "PowerShell 7".into(),
            command: "pwsh -NoLogo".into(),
        };
        let cmd = ShellOption {
            label: "Command Prompt (cmd)".into(),
            command: "cmd".into(),
        };
        let system = ShellCommand {
            program: "pwsh.exe".into(),
            args: vec!["-NoLogo".into()],
        };
        // 沒指定：看程式是不是系統預設的（不分大小寫與副檔名）
        assert!(is_default_shell(&pwsh, "", &system));
        assert!(!is_default_shell(&cmd, "  ", &system));
        // 有指定：比對指令（空白的差異不算）
        assert!(is_default_shell(&cmd, "cmd", &system));
        assert!(is_default_shell(&pwsh, "pwsh   -NoLogo", &system));
        assert!(
            !is_default_shell(&pwsh, "pwsh", &system),
            "參數不同就是不同的選項"
        );
    }

    #[test]
    fn a_commands_program_is_found_on_the_path_or_by_its_own_path() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let path = std::ffi::OsString::from(format!(
            "{}{sep}{}",
            if cfg!(windows) { "C:\\a" } else { "/a" },
            if cfg!(windows) { "C:\\b" } else { "/b" }
        ));
        let (a, b) = if cfg!(windows) {
            ("C:\\a", "C:\\b")
        } else {
            ("/a", "/b")
        };
        let exists = |p: &std::path::Path| {
            p == std::path::Path::new(b).join("pwsh.exe")
                || p == std::path::Path::new(a).join("git")
        };
        // 只有程式名稱：依序在 PATH 的每個資料夾找，也試加上 .exe
        assert_eq!(
            program_path_in("pwsh -NoLogo", Some(&path), &exists),
            Some(std::path::Path::new(b).join("pwsh.exe"))
        );
        assert_eq!(
            program_path_in("git status", Some(&path), &exists),
            Some(std::path::Path::new(a).join("git"))
        );
        assert_eq!(program_path_in("nope", Some(&path), &exists), None);
        assert_eq!(
            program_path_in("pwsh", None, &exists),
            None,
            "沒有 PATH 就找不到"
        );
        assert_eq!(program_path_in("", Some(&path), &exists), None);
        // 寫了路徑（含引號與空白）：直接檢查那個檔案，不去 PATH 找
        let full = if cfg!(windows) {
            "\"C:\\Program Files\\Git\\bin\\bash.exe\" --login -i"
        } else {
            "\"/opt/my shell/bash\" --login"
        };
        let target = if cfg!(windows) {
            "C:\\Program Files\\Git\\bin\\bash.exe"
        } else {
            "/opt/my shell/bash"
        };
        assert_eq!(
            program_path_in(full, Some(&path), &|p| p == std::path::Path::new(target)),
            Some(PathBuf::from(target))
        );
        assert_eq!(program_path_in(full, Some(&path), &|_| false), None);
    }

    #[test]
    fn mouse_reports_use_sgr_when_asked_and_the_legacy_format_otherwise() {
        let none = egui::Modifiers::NONE;
        let sgr = TermMode::SGR_MOUSE;
        assert_eq!(
            encode_mouse(0, 4, 9, false, none, false, sgr),
            Some(b"\x1b[<0;5;10M".to_vec())
        );
        assert_eq!(
            encode_mouse(0, 4, 9, true, none, false, sgr),
            Some(b"\x1b[<0;5;10m".to_vec()),
            "放開用小寫 m，保留原本的按鍵"
        );
        assert_eq!(
            encode_mouse(
                2,
                0,
                0,
                false,
                egui::Modifiers {
                    ctrl: true,
                    shift: true,
                    ..none
                },
                false,
                sgr
            ),
            Some(b"\x1b[<22;1;1M".to_vec()),
            "Shift 4 ＋ Ctrl 16"
        );
        assert_eq!(
            encode_mouse(3, 7, 2, false, none, true, sgr),
            Some(b"\x1b[<35;8;3M".to_vec()),
            "只有移動：按鍵 3 加動作 32"
        );
        assert_eq!(
            encode_mouse(64, 1, 1, false, none, false, sgr),
            Some(b"\x1b[<64;2;2M".to_vec()),
            "滾輪往上"
        );
        let legacy = TermMode::NONE;
        assert_eq!(
            encode_mouse(0, 0, 0, false, none, false, legacy),
            Some(vec![0x1b, b'[', b'M', 32, 33, 33])
        );
        assert_eq!(
            encode_mouse(1, 4, 9, true, none, false, legacy),
            Some(vec![0x1b, b'[', b'M', 35, 37, 42]),
            "傳統格式放開一律是 3"
        );
        assert_eq!(
            encode_mouse(0, 300, 0, false, none, false, legacy),
            None,
            "座標超過 223 送不出去"
        );
        assert!(
            encode_mouse(0, 300, 0, false, none, false, sgr).is_some(),
            "SGR 沒有這個限制"
        );
    }

    #[test]
    fn paste_normalizes_newlines_and_honors_bracketed_paste() {
        assert_eq!(paste_bytes("a\r\nb\nc", TermMode::NONE), b"a\rb\rc");
        let bracketed = paste_bytes("x\x1b[201~y", TermMode::BRACKETED_PASTE);
        assert_eq!(bracketed, b"\x1b[200~xy\x1b[201~");
        assert_eq!(alt_text("b"), b"\x1bb");
    }

    #[test]
    fn send_keys_are_parsed_and_encoded() {
        use crate::cli::SendItem::{Key, Text};
        let bytes =
            |items: &[crate::cli::SendItem]| send_bytes(items, false, TermMode::NONE).unwrap();
        assert_eq!(bytes(&[Key("Enter".into())]), b"\r");
        assert_eq!(bytes(&[Key("esc".into())]), b"\x1b");
        assert_eq!(bytes(&[Key("Ctrl+C".into())]), vec![3]);
        assert_eq!(bytes(&[Key("ctrl+shift+left".into())]), b"\x1b[1;6D");
        assert_eq!(bytes(&[Key("Up".into())]), b"\x1b[A");
        assert_eq!(bytes(&[Key("F5".into())]), b"\x1b[15~");
        assert_eq!(bytes(&[Key("Alt+b".into())]), b"\x1bb");
        assert_eq!(
            bytes(&[Key("a".into()), Key("Shift+a".into()), Key("7".into())]),
            b"aA7"
        );
        // 文字照打，換行變成 Enter；文字與按鍵依順序
        assert_eq!(
            bytes(&[Text("ls\nnext".into()), Key("Enter".into())]),
            b"ls\rnext\r"
        );
        assert!(
            parse_key("Hyper+X").is_err() && parse_key("Ctrl+").is_err() && parse_key("").is_err()
        );
        assert!(parse_key("Nonsense").is_err());
        // --paste：整段文字用括號貼上送（換行不會觸發送出）；程式沒開括號貼上模式就和一般貼上一樣
        let paste =
            |mode| send_bytes(&[Text("a\nb".into()), Key("Enter".into())], true, mode).unwrap();
        assert_eq!(
            paste(TermMode::BRACKETED_PASTE),
            b"\x1b[200~a\rb\x1b[201~\r"
        );
        // 沒開括號貼上：換行送 LF（只換行、不送出），後面的 Enter 才是 CR
        assert_eq!(paste(TermMode::NONE), b"a\nb\r");
        // 用 --paste 時，貼上之後的 Enter 一律另成一段（呼叫端隔一下再送），有沒有開括號貼上都一樣；
        // 沒用 --paste 就只有一段
        let items = [Text("a\nb".into()), Key("Enter".into())];
        assert_eq!(
            send_chunks(&items, true, TermMode::BRACKETED_PASTE).unwrap(),
            vec![b"\x1b[200~a\rb\x1b[201~".to_vec(), b"\r".to_vec()]
        );
        assert_eq!(
            send_chunks(&items, true, TermMode::NONE).unwrap(),
            vec![b"a\nb".to_vec(), b"\r".to_vec()]
        );
        assert_eq!(
            send_chunks(&[Text("a\r\nb\rc".into())], true, TermMode::NONE).unwrap(),
            vec![b"a\nb\nc".to_vec()],
            "CRLF、CR、LF 都統一成 LF"
        );
        assert_eq!(
            send_chunks(&items, false, TermMode::NONE).unwrap(),
            vec![b"a\rb\r".to_vec()]
        );
        assert_eq!(
            send_chunks(&items, false, TermMode::BRACKETED_PASTE).unwrap(),
            vec![b"a\rb\r".to_vec()]
        );
        assert_eq!(
            send_chunks(&[Text("x".into())], true, TermMode::BRACKETED_PASTE).unwrap(),
            vec![b"\x1b[200~x\x1b[201~".to_vec()]
        );
        assert!(send_bytes(&[crate::cli::SendItem::Stdin], false, TermMode::NONE).is_err());
    }

    #[test]
    fn the_automatic_paste_delay_grows_with_the_text_and_is_capped() {
        use std::time::Duration;
        assert_eq!(auto_delay(b""), Duration::from_millis(200));
        // 1000 個字元：200ms + 1000 × 1.5ms
        assert_eq!(auto_delay("a".repeat(1000).as_bytes()), Duration::from_millis(1700));
        // 用字元數而不是位元組數，中文不會多算
        assert_eq!(auto_delay("字".repeat(100).as_bytes()), Duration::from_millis(350));
        assert_eq!(auto_delay("a".repeat(100_000).as_bytes()), Duration::from_secs(8));
    }

    #[test]
    fn dropped_paths_are_quoted_only_when_needed_and_per_shell() {
        let p = |s: &str| PathBuf::from(s);
        let plain = [p(r"C:\work\a.txt"), p("/tmp/b.txt")];
        assert_eq!(
            dropped_paths_text(ShellKind::PowerShell, &plain),
            r"C:\work\a.txt /tmp/b.txt"
        );
        assert_eq!(
            dropped_paths_text(ShellKind::Posix, &plain[..1]),
            r"'C:\work\a.txt'",
            "bash 裡反斜線要加引號"
        );
        let spaced = [p(r"C:\my docs\it's.txt")];
        assert_eq!(
            dropped_paths_text(ShellKind::Cmd, &spaced),
            "\"C:\\my docs\\it's.txt\""
        );
        assert_eq!(
            dropped_paths_text(ShellKind::PowerShell, &spaced),
            r"'C:\my docs\it''s.txt'"
        );
        assert_eq!(
            dropped_paths_text(ShellKind::Posix, &[p("/a b/c")]),
            "'/a b/c'"
        );
        assert_eq!(
            dropped_paths_text(ShellKind::PowerShell, &[p("中文.txt"), p("x y")]),
            "中文.txt 'x y'"
        );
    }

    #[test]
    fn a_program_given_as_one_string_goes_through_the_shell_unless_it_is_a_real_program() {
        let words = |w: &[&str]| w.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let command = |w: &[&str]| program_command(&words(w), &|p| p == "/opt/my app");
        let is = |program: &str, args: &[&str]| ShellCommand {
            program: program.to_owned(),
            args: words(args),
        };
        assert_eq!(command(&["vim", "a b", ""]), is("vim", &["a b", ""]));
        assert_eq!(command(&["htop"]), is("htop", &[]));
        assert_eq!(command(&["/opt/my app"]), is("/opt/my app", &[]));
        let whole = command(&["vim \"a b\""]);
        if cfg!(windows) {
            assert_eq!(whole, is("vim", &["a b"]));
        } else {
            assert_eq!(whole, is("/bin/sh", &["-c", "vim \"a b\""]));
        }
    }

    #[test]
    fn default_shell_prefers_the_users_shell_on_unix_and_powershell_on_windows() {
        let env = |k: &str| {
            (k == "SHELL")
                .then(|| "/bin/zsh".to_owned())
                .or_else(|| (k == "COMSPEC").then(|| "C:\\cmd.exe".to_owned()))
        };
        let has = |exe: &str| exe == "powershell.exe";
        let sh = default_shell(&env, &has);
        if cfg!(windows) {
            assert_eq!(sh.program, "powershell.exe");
            let none = |_: &str| false;
            assert_eq!(default_shell(&env, &none).program, "C:\\cmd.exe");
            let both = |_: &str| true;
            assert_eq!(default_shell(&env, &both).program, "pwsh.exe");
        } else {
            assert_eq!(sh.program, "/bin/zsh");
            assert_eq!(default_shell(&|_| None, &has).program, "/bin/sh");
        }
    }

    #[test]
    fn cwd_reports_ride_on_titles_and_ordinary_titles_are_ignored() {
        assert_eq!(
            parse_cwd_title(r"feditor:cwd:C:\code\a;b"),
            Some(PathBuf::from(r"C:\code\a;b"))
        );
        assert_eq!(parse_cwd_title("feditor:cwd:"), None);
        assert_eq!(parse_cwd_title("✳ Claude Code"), None);
    }

    #[test]
    fn program_titles_are_cleaned_for_the_tab_label() {
        assert_eq!(
            clean_program_title("✳ Claude Code", false).as_deref(),
            Some("✳ Claude Code")
        );
        assert_eq!(
            clean_program_title("⠂ Claude Code", false).as_deref(),
            Some("Claude Code"),
            "不顯示轉圈圈：忙碌的動畫去掉，標籤才不會一直跳"
        );
        assert_eq!(
            clean_program_title("  ⠐⠂ 修正終端機  ", false).as_deref(),
            Some("修正終端機")
        );
        assert_eq!(
            clean_program_title("⠂ fshot", true).as_deref(),
            Some("⠂ fshot"),
            "顯示轉圈圈：照原樣"
        );
        assert_eq!(
            clean_program_title("  ⠐⠂ 修正終端機  ", true).as_deref(),
            Some("⠐⠂ 修正終端機")
        );
        assert_eq!(
            clean_program_title("claude", false).as_deref(),
            Some("claude")
        );
        // shell 自己的預設標題（執行檔路徑）和空標題不顯示；只有轉圈圈也算空的
        for plain in [
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            r"C:\WINDOWS\system32\cmd.exe",
            "pwsh.exe",
            "",
            "   ",
            "⠂",
        ] {
            for keep in [false, true] {
                assert_eq!(clean_program_title(plain, keep), None, "{plain:?} {keep}");
            }
        }
        let long = clean_program_title(&"長".repeat(50), false).unwrap();
        assert_eq!(long.chars().count(), 33, "32 個字加上刪節號");
        assert!(long.ends_with('…'));
    }

    /// 真的開 PowerShell：停在提示字元時 shell 本身不算「有程式在跑」，執行外部程式（ping）期間才算，結束後又不算。
    #[test]
    fn a_real_powershell_has_a_running_program_only_while_an_external_program_runs() {
        if !cfg!(windows) || !exists_in_path("pwsh.exe") {
            return;
        }
        let ctx = egui::Context::default();
        let size = GridSize {
            cols: 80,
            lines: 24,
        };
        let t = Terminal::spawn(&ctx, size, (8, 16), None, "pwsh -NoLogo -NoProfile")
            .expect("開不了 pwsh");
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while std::time::Instant::now() < deadline && !done() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(done(), "{what}");
        };
        wait("第一個提示字元", &|| t.cwd().is_some());
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!t.has_running_program(), "停在提示字元，shell 本身不算");
        t.write(b"ping -n 6 127.0.0.1\r\n".to_vec());
        wait("外部程式執行中", &|| t.has_running_program());
        wait("程式結束後不再算", &|| !t.has_running_program());
    }

    /// 真的開 PowerShell：程式執行期間設的標題要出現，回到提示字元（程式結束）之後要消失。
    #[test]
    fn a_real_powershell_shows_a_program_title_only_while_the_program_runs() {
        if !cfg!(windows) || !exists_in_path("pwsh.exe") {
            return;
        }
        let ctx = egui::Context::default();
        let size = GridSize {
            cols: 80,
            lines: 24,
        };
        let t = Terminal::spawn(&ctx, size, (8, 16), None, "pwsh -NoLogo -NoProfile")
            .expect("開不了 pwsh");
        // 等第一個提示字元（回報了資料夾）
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while std::time::Instant::now() < deadline && !done() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(done(), "{what}");
        };
        wait("第一個提示字元", &|| t.cwd().is_some());
        t.write(
            b"$Host.UI.RawUI.WindowTitle = '\xE2\x9C\xB3 Fake CLI'; Start-Sleep 4\r\n".to_vec(),
        );
        wait("程式設的標題", &|| {
            t.program_title().as_deref() == Some("✳ Fake CLI")
        });
        wait("程式結束後標題消失", &|| {
            t.program_title().is_none()
        });
    }

    #[test]
    fn base64_matches_the_standard_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn powershell_gets_the_cwd_script_unless_it_already_has_something_to_run() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let added = powershell_cwd_args(&args(&["-NoLogo"]));
        assert_eq!(&added[..2], ["-NoExit", "-EncodedCommand"]);
        assert!(!added[2].is_empty());
        for custom in [
            &["-Command", "dir"][..],
            &["-File", "a.ps1"],
            &["-c", "dir"],
            &["-EncodedCommand", "AAA="],
        ] {
            assert!(powershell_cwd_args(&args(custom)).is_empty(), "{custom:?}");
        }
    }

    /// 用 `POWERSHELL_CWD_SCRIPT` 開一個 PowerShell（不載入使用者的設定檔），先執行 `before`，再執行 `call`，
    /// 回傳輸出。`PATH` 最前面放了一個假的 `codex.cmd`（把收到的參數印出來），所以不會真的去呼叫 Codex。
    #[cfg(windows)]
    fn run_codex_function(
        exe: &str,
        before: &str,
        call: &str,
        env: &[(&str, &str)],
        fake_dir: &std::path::Path,
    ) -> String {
        let text = format!("{before}\n{POWERSHELL_CWD_SCRIPT}\n{call}\n").replace('\n', "\r\n");
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut dirs = vec![fake_dir.to_path_buf()];
        dirs.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let mut cmd = std::process::Command::new(exe);
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &base64(&utf16),
        ])
        .env("PATH", std::env::join_paths(dirs).unwrap())
        .env_remove("FEDITOR_TERMINAL")
        .env_remove("FEDITOR_INSTANCE");
        for (k, v) in env {
            cmd.env(k, v);
        }
        // 只看 stdout：Windows PowerShell 5.1 用 -EncodedCommand 時 stderr 會多出進度的 CLIXML
        let out = cmd.output().expect("PowerShell 要能執行");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// 真的開 PowerShell 7 與 Windows PowerShell 5.1（有裝的才測）：`codex` 函式要加上 `--no-daemon`（內嵌伺服器，
    /// 指令才會繼承這個終端機自己的環境）；使用者已經帶了 `--no-daemon`、用 `--remote`、或自己有 `codex` 函式時，不能亂加。
    #[cfg(windows)]
    #[test]
    fn the_codex_function_runs_codex_without_the_shared_daemon() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("codex.cmd"), "@echo ARGS: %*\r\n").unwrap();
        // 兩種 PowerShell 都沒裝的機器上沒東西可測
        for exe in ["pwsh.exe", "powershell.exe"] {
            if !exists_in_path(exe) {
                continue;
            }
            let run = |before: &str, call: &str| {
                run_codex_function(exe, before, call, &[], dir.path())
            };
            assert_eq!(
                run("", "codex resume --last").trim(),
                "ARGS: --no-daemon resume --last",
                "{exe}：加在最前面，使用者的參數接在後面"
            );
            assert_eq!(
                run("", "codex exec hi").trim(),
                "ARGS: --no-daemon exec hi",
                "{exe}：子命令也一樣"
            );
            assert_eq!(
                run("", "codex --no-daemon resume").trim(),
                "ARGS: --no-daemon resume",
                "{exe}：使用者已經帶了就不重複"
            );
            assert_eq!(
                run("", "codex --remote ws://x resume").trim(),
                "ARGS: --remote ws://x resume",
                "{exe}：--remote 與 --no-daemon 互斥，不加"
            );
            assert_eq!(
                run("", "codex --remote=ws://x").trim(),
                "ARGS: --remote=ws://x",
                "{exe}：--remote=值 的寫法也一樣"
            );
            assert_eq!(
                run("function codex { 'mine' }", "codex").trim(),
                "mine",
                "{exe}：使用者自己的 codex 函式優先"
            );
        }
    }

    /// 真的開 PowerShell：`cd` 之後，回報的資料夾要跟著變，而且使用者原本的 prompt 還在。
    #[test]
    fn a_real_powershell_reports_its_folder_after_cd() {
        if !cfg!(windows) || !exists_in_path("pwsh.exe") {
            return;
        }
        let ctx = egui::Context::default();
        let size = GridSize {
            cols: 80,
            lines: 24,
        };
        let start = std::env::temp_dir();
        let t = Terminal::spawn(
            &ctx,
            size,
            (8, 16),
            Some(start.clone()),
            "pwsh -NoLogo -NoProfile",
        )
        .expect("開不了 pwsh");
        let target = std::env::current_dir().unwrap();
        t.write(format!("Set-Location -LiteralPath '{}'\r\n", target.display()).into_bytes());
        let canon =
            |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut reported = None;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(200));
            reported = t.cwd();
            if reported
                .as_ref()
                .is_some_and(|d| canon(d) == canon(&target))
            {
                break;
            }
        }
        assert_eq!(reported.map(|d| canon(&d)), Some(canon(&target)));
    }

    #[test]
    fn the_cmd_prompt_keeps_the_original_after_the_report() {
        assert_eq!(cmd_prompt(None), "$E]2;feditor:cwd:$P$E\\$P$G");
        assert_eq!(cmd_prompt(Some("")), "$E]2;feditor:cwd:$P$E\\$P$G");
        assert_eq!(
            cmd_prompt(Some("$T $P$G")),
            "$E]2;feditor:cwd:$P$E\\$T $P$G"
        );
    }

    /// 開 `shell`、換到 `target`，等它回報的資料夾變成 `target`。
    fn assert_shell_reports_cwd_after(shell: &str, cd_line: &str, target: &std::path::Path) {
        let ctx = egui::Context::default();
        let size = GridSize {
            cols: 80,
            lines: 24,
        };
        let t = Terminal::spawn(&ctx, size, (8, 16), Some(std::env::temp_dir()), shell)
            .expect("開不了 shell");
        t.write(format!("{cd_line}\r\n").into_bytes());
        let canon =
            |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut reported = None;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(200));
            reported = t.cwd();
            if reported.as_ref().is_some_and(|d| canon(d) == canon(target)) {
                break;
            }
        }
        assert_eq!(reported.map(|d| canon(&d)), Some(canon(target)), "{shell}");
    }

    #[cfg(windows)]
    #[test]
    fn a_real_cmd_reports_its_folder_after_cd() {
        let target = std::env::current_dir().unwrap();
        assert_shell_reports_cwd_after("cmd", &format!("cd /d \"{}\"", target.display()), &target);
    }

    /// Unix：不靠 shell 回報，向作業系統問 shell 的工作資料夾。
    #[cfg(unix)]
    #[test]
    fn a_real_unix_shell_reports_its_folder_after_cd() {
        let target = std::env::current_dir().unwrap();
        assert_shell_reports_cwd_after("sh", &format!("cd '{}'", target.display()), &target);
    }

    #[cfg(unix)]
    #[test]
    fn a_real_program_gets_its_arguments_untouched_and_starts_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let size = GridSize {
            cols: 80,
            lines: 24,
        };
        let words = ["sh", "-c", "pwd >out; printf '%s|' \"$@\" >>out", "x", "a  \"b\"", "", "$HOME"]
            .map(str::to_owned);
        let command = program_command(&words, &|_| true);
        let start = |command| {
            Terminal::spawn_command(
                &ctx,
                size,
                (8, 16),
                Some(dir.path().to_owned()),
                command,
                HashMap::new(),
            )
        };
        let t = start(command).expect("開不了程式");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !t.exited() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(t.exited(), "程式結束後要能偵測到，分頁才會關掉");
        let out = std::fs::read_to_string(dir.path().join("out")).unwrap();
        let (cwd, args) = out.split_once('\n').unwrap();
        assert_eq!(std::path::Path::new(cwd), dir.path().canonicalize().unwrap());
        assert_eq!(args, "a  \"b\"||$HOME|");
        let missing = program_command(&["/no/such/program".to_owned()], &|_| false);
        assert!(start(missing).is_err(), "找不到程式要說出來");
    }

    #[test]
    fn a_real_shell_runs_a_command_and_its_output_reaches_the_grid() {
        let ctx = egui::Context::default();
        let size = GridSize {
            cols: 80,
            lines: 24,
        };
        let mut t = Terminal::spawn(&ctx, size, (8, 16), None, "").expect("開不了 shell");
        let command: &[u8] = if cfg!(windows) {
            b"echo feditor-terminal-ok\r\n"
        } else {
            b"echo feditor-terminal-ok\n"
        };
        t.write(command);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut found = false;
        while std::time::Instant::now() < deadline && !found {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let term = t.term.lock();
            let grid = term.grid();
            // 命令列本身也含這串字：要找「輸出」，也就是某一行只有這串字
            found = (0..grid.screen_lines() as i32).any(|l| {
                let row = &grid[alacritty_terminal::index::Line(l)];
                let text: String = (0..grid.columns())
                    .map(|c| row[alacritty_terminal::index::Column(c)].c)
                    .collect();
                text.trim_end() == "feditor-terminal-ok"
            });
        }
        assert!(found, "沒有在畫面上看到 echo 的輸出");
        {
            use alacritty_terminal::index::{Column, Line, Point, Side};
            use alacritty_terminal::selection::{Selection, SelectionType};
            let p = Point::new(Line(0), Column(0));
            let mut sel = Selection::new(SelectionType::Simple, p, Side::Left);
            sel.update(Point::new(Line(0), Column(5)), Side::Right);
            t.term.lock().selection = Some(sel);
        }
        t.resize(
            GridSize {
                cols: 100,
                lines: 30,
            },
            (8, 16),
        );
        assert_eq!(t.term.lock().columns(), 100);
        assert!(
            t.term.lock().selection.is_none(),
            "縮放後選取區要清掉，不然會停在重排後的錯誤位置"
        );
        t.write(if cfg!(windows) {
            &b"exit\r\n"[..]
        } else {
            &b"exit\n"[..]
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !t.exited() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(t.exited(), "shell 結束後要能偵測到");
    }
}

#[cfg(test)]
mod busy_title_tests {
    use super::title_shows_busy;

    #[test]
    fn spinner_glyphs_at_the_start_mean_busy() {
        assert!(title_shows_busy("⠂ Claude Code"));
        assert!(title_shows_busy("◐ picview"));
        assert!(!title_shows_busy("✳ Claude Code"));
        assert!(!title_shows_busy("vim"));
        assert!(!title_shows_busy(""));
    }
}

/// 管理員終端機：畫面端經由 helper 的連線跑 shell。這裡的 helper 是同一個程序裡的另一條執行緒
/// （沒有提升權限），只驗證資料怎麼走；真的以管理員身分執行要手動測。
#[cfg(all(test, windows))]
mod elevated_terminal_tests {
    use super::*;
    use crate::elevated_proto::{Size, Spawn, TOKEN_LEN};

    fn screen_text(t: &Terminal) -> String {
        use alacritty_terminal::index::{Column, Line, Point};
        let term = t.term.lock();
        let grid = term.grid();
        let mut text = String::new();
        for line in 0..term.screen_lines() {
            for col in 0..term.columns() {
                text.push(grid[Point::new(Line(line as i32), Column(col))].c);
            }
            text.push('\n');
        }
        text
    }

    fn wait(what: &str, done: &dyn Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline && !done() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(done(), "{what}");
    }

    #[test]
    fn a_terminal_runs_a_shell_through_the_helper_connection_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.sock");
        let listener = uds_windows::UnixListener::bind(&path).unwrap();
        let token = [3u8; TOKEN_LEN];
        let host_path = path.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let stream = uds_windows::UnixStream::connect(&host_path).unwrap();
            let _ = done_tx.send(crate::elevated_host::serve(stream, token));
        });
        let (conn, _) = listener.accept().unwrap();
        let size = GridSize { cols: 80, lines: 24 };
        let spawn = Spawn {
            program: "cmd".into(),
            args: vec![],
            cwd: None,
            env: vec![],
            size: Size {
                cols: 80,
                lines: 24,
                cell_width: 8,
                cell_height: 16,
            },
        };
        let (remote, pid) =
            crate::remote_pty::RemotePty::attach(conn, &token, spawn).expect("接不上 helper");
        assert_ne!(pid, 0);

        let ctx = egui::Context::default();
        let t = Terminal::spawn_elevated(&ctx, size, (8, 16), remote, pid).unwrap();
        wait("第一個提示字元", &|| screen_text(&t).contains('>'));
        // 打的字送得過去；輸出送得回來（用 %OS% 區分「我打的」和「shell 輸出的」）
        t.write(b"echo remote-%OS%-ok\r".to_vec());
        wait("shell 的輸出", &|| screen_text(&t).contains("remote-Windows_NT-ok"));
        // 視窗大小會傳過去
        let mut t = t;
        t.resize(GridSize { cols: 100, lines: 30 }, (8, 16));
        t.write(b"mode con\r".to_vec());
        // `mode con` 的欄位名稱依系統語言而不同（中文版不是 Columns），所以只認數字：
        // 一開始是 80 欄、24 列，調整之後要變成 100 欄（打的那行字裡沒有這個數字）
        wait("新的欄數", &|| screen_text(&t).contains("100"));
        // shell 結束，畫面端要知道
        t.write(b"exit\r".to_vec());
        wait("shell 結束", &|| t.exited());
        // 丟掉終端機之後，helper 那邊也要結束
        drop(t);
        let result = done_rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("終端機關掉後 helper 沒有結束");
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn a_wrong_token_is_refused_and_a_shell_that_cannot_start_reports_why() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.sock");
        let listener = uds_windows::UnixListener::bind(&path).unwrap();
        let spawn = |program: &str| Spawn {
            program: program.into(),
            args: vec![],
            cwd: None,
            env: vec![],
            size: Size {
                cols: 80,
                lines: 24,
                cell_width: 8,
                cell_height: 16,
            },
        };
        // 代碼不符
        let p = path.clone();
        let host = std::thread::spawn(move || {
            crate::elevated_host::serve(uds_windows::UnixStream::connect(&p).unwrap(), [1; TOKEN_LEN])
        });
        let (conn, _) = listener.accept().unwrap();
        let err = crate::remote_pty::RemotePty::attach(conn, &[2; TOKEN_LEN], spawn("cmd"))
            .err()
            .expect("代碼不符應該被拒絕");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        let _ = host.join();
        // 開不了 shell：helper 說的原因要傳回來
        let p = path.clone();
        let host = std::thread::spawn(move || {
            crate::elevated_host::serve(uds_windows::UnixStream::connect(&p).unwrap(), [1; TOKEN_LEN])
        });
        let (conn, _) = listener.accept().unwrap();
        let err = crate::remote_pty::RemotePty::attach(
            conn,
            &[1; TOKEN_LEN],
            spawn("no-such-program-feditor-xyz"),
        )
        .err()
        .expect("開不了 shell 應該回錯誤");
        assert!(!err.to_string().is_empty());
        let _ = host.join();
    }
}

#[cfg(all(test, not(windows)))]
mod utf8_locale_tests {
    use super::utf8_locale_fix;

    fn fix(pairs: &[(&str, &str)]) -> Option<(&'static str, &'static str)> {
        let m: std::collections::HashMap<_, _> = pairs.iter().copied().collect();
        utf8_locale_fix(&|k| m.get(k).map(|v| v.to_string()))
    }

    #[test]
    fn unset_gets_lang() {
        assert_eq!(fix(&[]).map(|x| x.0), Some("LANG"));
    }
    #[test]
    fn utf8_left_alone() {
        assert_eq!(fix(&[("LANG", "zh_TW.UTF-8")]), None);
        assert_eq!(fix(&[("LC_ALL", "C.utf8")]), None);
    }
    #[test]
    fn non_utf8_overridden() {
        assert_eq!(fix(&[("LANG", "C")]).map(|x| x.0), Some("LC_CTYPE"));
        assert_eq!(fix(&[("LC_ALL", "C")]).map(|x| x.0), Some("LC_ALL"));
    }
}
