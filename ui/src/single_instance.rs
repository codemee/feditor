//! 單一執行個體：用命令列給路徑啟動（檔案總管、Finder 的右鍵選單）時，如果已經有 FEditor 在執行，
//! 就把路徑交給它去開，自己直接結束；沒有才自己啟動。
//!
//! 做法：用「本機 socket」通訊，不佔網路埠。Unix 是 Unix domain socket（標準庫），Windows 是 AF_UNIX
//! （`uds_windows`，API 和標準庫一樣），所以三個平台共用同一套程式。socket 與鎖檔都放在使用者自己的資料夾，
//! 檔名帶使用者名稱與「執行個體名稱」（`--instance`，預設 `default`）。
//!
//! 誰是主角：先用鎖檔決定。搶到鎖的才能清掉舊的 socket 檔（上次當掉留下的）再 listen，搶不到的就連上去
//! 把路徑傳過去。鎖由系統在行程結束（包括當掉）時放掉，所以不會有殘留的鎖。
//!
//! 通訊協定（一行一筆文字）：
//! ```text
//! 用戶端 → FEDITOR2 <使用者名稱>
//! 用戶端 → wait（要等檔案關閉才結束時才有這一行）
//! 用戶端 → open<TAB><行><TAB><欄><TAB><絕對路徑>（有幾個就幾行；行、欄是 0 表示沒指定）
//! 用戶端 → send<TAB><終端機名稱，可空>（feditor terminal send：之後接 text<TAB><文字>、key<TAB><按鍵>；文字裡的反斜線、換行、TAB 寫成 \\ \n \r \t）
//! 用戶端 → to<TAB><目的地的終端機編號>、lookup（只問 to 那個終端機的名稱，回 OK<TAB><名稱>）、list（只問現在有哪些終端機，回 OK<TAB>每行「#編號<TAB>名稱<TAB>資料夾」，行與欄的分隔照上面的跳脫）、paste、delay<TAB><毫秒>、from<TAB><送出者的終端機編號>、new<TAB><名稱><TAB><shell><TAB><資料夾>（send 才有；new 是先開新終端機，三個欄位都可以空）
//! 用戶端 → （空行，結束）
//! 用戶端 → FEDITOR4 <使用者名稱>，之後 cwd<TAB><資料夾>、arg<TAB><程式或參數>（一個一行）、空行（feditor -e、--open-terminal）
//! 伺服器 → OK（send 是處理完才回；開了新終端機時是 OK<TAB><它的名稱>；失敗回 ERR<TAB><原因>）
//! 伺服器 → DONE<TAB><結束碼>（只有 wait 才有：那些檔案都關閉之後；結束碼見 `wait_files`。舊版只回 DONE，當作 0）
//! ```
//!
//! `--wait` 而沒有 FEditor 在執行時：這個行程不能同時是視窗本身（檔案一關它就該結束，視窗卻要留著），
//! 所以放掉主角身分，另外啟動一個 FEditor 當視窗，自己再轉交過去等。
//! 第一行必須是這個固定的開頭加上同一個使用者名稱：別的程式亂送的資料開頭對不上就直接丟掉。

use crate::cli::{NewTerminal, RunArgs, SendArgs, SendItem, Target};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;
#[cfg(unix)]
use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};
#[cfg(windows)]
use uds_windows::{UnixListener as Listener, UnixStream as Stream};

/// 沒指定時的執行個體名稱。
pub const DEFAULT_INSTANCE: &str = "default";

/// 命令列 `--instance`（或 `--port`）指定的執行個體名稱。啟動時由 `main` 設定一次。
static INSTANCE_OVERRIDE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// 設定命令列指定的執行個體名稱，之後 [`instance`] 就用它。
pub fn set_instance(name: &str) {
    *INSTANCE_OVERRIDE.lock().unwrap() = Some(name.to_owned());
}

/// 執行個體名稱可以用的字元：英數、`-`、`_`，1 到 32 個（它會變成檔名的一部分）。
pub fn valid_instance(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 舊的 `--port 埠`、`FEDITOR_PORT` 換成執行個體名稱，讓原本的用法繼續能分開多個 FEditor。
///
/// 舊的預設埠 49731 就是「沒指定」，要對到 `default`：舊版開的終端機帶著 `FEDITOR_PORT=49731`，
/// 對到別的名稱的話，裡面的 `feditor` 就找不到現在的視窗（codex 回報失敗就是這樣來的）。
pub fn instance_for_port(port: u16) -> String {
    if port == LEGACY_DEFAULT_PORT {
        DEFAULT_INSTANCE.to_owned()
    } else {
        format!("port-{port}")
    }
}

/// 舊版（TCP）的預設埠。
const LEGACY_DEFAULT_PORT: u16 = 49731;

/// 實際用的執行個體名稱：命令列優先，其次環境變數 `FEDITOR_INSTANCE`，再其次舊的 `FEDITOR_PORT`，
/// 都沒有就是 [`DEFAULT_INSTANCE`]。這個 FEditor 開的終端機會帶著 `FEDITOR_INSTANCE`，
/// 所以從裡面下的 `feditor terminal` 指令會送到同一個 FEditor。
pub fn instance() -> String {
    if let Some(name) = INSTANCE_OVERRIDE.lock().unwrap().clone() {
        return name;
    }
    if let Ok(name) = std::env::var("FEDITOR_INSTANCE") {
        if valid_instance(name.trim()) {
            return name.trim().to_owned();
        }
    }
    if let Some(port) = std::env::var("FEDITOR_PORT")
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|&p| p >= 1024)
    {
        return instance_for_port(port);
    }
    DEFAULT_INSTANCE.to_owned()
}

/// socket 與鎖檔所在的資料夾：Linux 優先用 `XDG_RUNTIME_DIR`（只有自己讀得到），
/// 其他是系統的暫存資料夾（Windows、macOS 都是每個使用者各自一個）。
fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// 檔名用：使用者名稱只留英數與 `-`、`_`。
fn user_tag() -> String {
    user_name()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

/// 某個執行個體的 socket 與鎖檔路徑。
fn endpoint(name: &str) -> (PathBuf, PathBuf) {
    let base = format!("feditor-{}-{name}", user_tag());
    let dir = runtime_dir();
    (dir.join(format!("{base}.sock")), dir.join(format!("{base}.lock")))
}
const MAGIC: &str = "FEDITOR2";
/// `terminal` 系列用另一個開頭：不認得它的舊版會把它當成陌生資料直接丟掉（用戶端就知道對方太舊），
/// 不會像開檔請求那樣不管內容就回 OK。
const MAGIC_SEND: &str = "FEDITOR3";
/// 開終端機執行程式（`feditor -e`）再用另一個開頭：舊版會丟掉，用戶端就自己開視窗，不會變成只開了一個 shell。
/// 這種要求只有本機 socket 認得；區網連線（`lan.rs`）用 [`parse_body`]，解析不出它。
const MAGIC_RUN: &str = "FEDITOR4";
/// `feditor -e` 的要求最多這麼長（位元組）：比作業系統的命令列上限大，正常的都放得下。
const MAX_RUN_BYTES: u64 = 8 * 1024 * 1024;

/// 轉交來的一批要開的檔案，或一個 `terminal` 子命令的要求（送內容、開新終端機、查名稱、列清單）。
pub struct Request {
    pub targets: Vec<Target>,
    /// 對方在等：這些檔案都關閉之後，對 `done` 送結束碼（或直接丟掉它，表示不用等了）。
    pub done: Option<mpsc::Sender<i32>>,
    pub send: Option<SendRequest>,
    /// `feditor install …` 的請求（要使用者在視窗裡確認）。
    pub install: Option<InstallRequest>,
    /// `feditor --open-terminal`、`feditor -e` 的請求：收到就回覆，不等畫面處理。
    pub run: Option<RunArgs>,
}

/// `feditor install 種類 檔案`：要安裝的內容。處理完（使用者按了安裝或取消、或檢查沒過）把結果丟進 `reply`。
pub struct InstallRequest {
    pub kind: crate::ext_install::Kind,
    /// 檔名的主檔名（命令列的 `--name`，沒給就是來源檔案的主檔名）。
    pub name: String,
    pub content: String,
    /// `feditor uninstall`：要移除（`name` 是主檔名，`content` 是空的），不是安裝。
    pub remove: bool,
    pub reply: mpsc::Sender<Result<String, String>>,
    /// 對方等不下去了（逾時）：之後使用者才按「安裝」也不能再寫，因為指令已經回報「沒有安裝」。
    pub expired: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// 等使用者在視窗裡確認安裝的最長時間（秒）。
pub const INSTALL_WAIT_SECS: u64 = 120;

/// `feditor terminal …` 的請求：處理完（或失敗）把結果丟進 `reply`，對方才會結束並顯示錯誤。
pub struct SendRequest {
    pub terminal: Option<String>,
    /// 用識別編號指定的目的地（優先於 `terminal`）。
    pub terminal_id: Option<u64>,
    pub items: Vec<SendItem>,
    /// 文字用括號貼上送。
    pub paste: bool,
    /// 貼上和後面的按鍵之間等幾毫秒；沒指定用預設值。
    pub delay_ms: Option<u64>,
    /// 先開一個新終端機（內容送進它）。
    pub new_terminal: Option<NewTerminal>,
    /// 送出者所在終端機的識別編號：內容最前面要加上它的名稱。
    pub from_uid: Option<u64>,
    /// 只問 `terminal_id` 那個終端機現在的名稱（不送內容）。
    pub lookup: bool,
    /// 只問現在有哪些終端機（不送內容）：每行一個，`#編號⇥名稱⇥資料夾`。
    pub list: bool,
    /// 這個要求是從區網上另一台機器送來的（值是對方的位址）：不是本機的 `feditor` 行程。
    /// 只能送進「允許遠端傳入」的終端機，寄件端用了 `--from` 時內容前面會加上來源的標示（見 `TerminalPane::handle_remote_send`）。
    pub remote: Option<String>,
    /// 成功時回覆附帶的資訊（開了新終端機或 `lookup` 就是名稱，`list` 是清單，沒有就是空字串）。
    pub reply: mpsc::Sender<Result<String, String>>,
}

/// 文字要拆成不超過這麼多字元一行送出（協定一行有長度上限）。
pub(crate) const TEXT_CHUNK: usize = 4000;

pub(crate) fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

pub(crate) fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// `feditor terminal send|new|name|list`：把要求交給執行中的 FEditor。沒有 FEditor 在執行、或對方回報失敗（找不到終端機…）就回傳錯誤訊息。
/// 成功時回傳對方附帶的資訊（開了新終端機或查名稱是名稱，`list` 是清單，否則是空字串）。
pub fn send(args: &SendArgs) -> Result<String, String> {
    send_at(&instance(), args)
}

pub fn send_at(name: &str, args: &SendArgs) -> Result<String, String> {
    let mut stream = Stream::connect(endpoint(name).0)
        .map_err(|_| "FEditor 沒有在執行，沒辦法送".to_owned())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let message = format!("{MAGIC_SEND} {}\n{}", user_name(), build_send_body(args));
    stream
        .write_all(message.as_bytes())
        .map_err(|e| format!("送出失敗：{e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|_| "FEditor 沒有回應".to_owned())?;
    parse_reply(&reply)
}

/// `send` 請求第一行之後的內容（以空行結尾）。本機 socket 與區網連線共用。
pub(crate) fn build_send_body(args: &SendArgs) -> String {
    let mut message = format!(
        "send\t{}\n",
        escape(args.terminal.as_deref().unwrap_or(""))
    );
    if args.paste {
        message.push_str("paste\n");
    }
    if let Some(ms) = args.delay_ms {
        message.push_str(&format!("delay\t{ms}\n"));
    }
    if let Some(uid) = args.from_uid {
        message.push_str(&format!("from\t{uid}\n"));
    }
    if let Some(port) = args.reply_port {
        message.push_str(&format!("port\t{port}\n"));
    }
    if args.lookup {
        message.push_str("lookup\n");
    }
    if args.list {
        message.push_str("list\n");
    }
    if let Some(id) = args.terminal_id {
        message.push_str(&format!("to\t{id}\n"));
    }
    if let Some(new) = &args.new_terminal {
        // 相對的資料夾用「這個行程」的目前資料夾換成絕對路徑，對方的目前資料夾不一樣；沒指定就用這個行程所在的資料夾
        let cwd = new
            .cwd
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .map(|d| std::path::absolute(&d).unwrap_or(d));
        message.push_str(&format!(
            "new\t{}\t{}\t{}\n",
            escape(new.name.as_deref().unwrap_or("")),
            escape(new.shell.as_deref().unwrap_or("")),
            escape(
                &cwd.map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or_default()
            )
        ));
    }
    for item in &args.items {
        match item {
            SendItem::Text(text) => {
                let chars: Vec<char> = text.chars().collect();
                for chunk in chars.chunks(TEXT_CHUNK) {
                    message.push_str(&format!(
                        "text\t{}\n",
                        escape(&chunk.iter().collect::<String>())
                    ));
                }
            }
            SendItem::Key(key) => message.push_str(&format!("key\t{}\n", escape(key))),
            // 標準輸入在送出之前就換成文字了（見 SendArgs::resolve_inputs）
            SendItem::Stdin | SendItem::File(_) => {}
        }
    }
    message.push('\n');
    message
}

/// 伺服器回的那一行（`OK`、`OK⇥資訊`、`ERR⇥原因`）→ 結果。本機 socket 與區網連線共用。
pub(crate) fn parse_reply(reply: &str) -> Result<String, String> {
    let reply = reply.trim_end_matches(['\r', '\n']);
    if reply == "OK" {
        Ok(String::new())
    } else if let Some(info) = reply.strip_prefix("OK\t") {
        Ok(unescape(info))
    } else if let Some(message) = reply.strip_prefix("ERR\t") {
        Err(unescape(message))
    } else {
        Err(
            "FEditor 沒有回應（可能是不支援 terminal 子命令的舊版，或別的使用者的 FEditor）"
                .to_owned(),
        )
    }
}

/// `feditor install 種類 檔案`：把內容交給執行中的 FEditor，由它在視窗裡請使用者確認後安裝。
/// 回傳安裝結果的說明；沒有 FEditor 在執行、檢查沒過、或使用者不同意都回傳錯誤訊息。
pub fn install(kind: crate::ext_install::Kind, name: &str, content: &str) -> Result<String, String> {
    install_at(&instance(), kind, name, content)
}

/// `feditor uninstall 種類 名稱`：請執行中的 FEditor 在視窗裡讓使用者確認後移除。結果同 [`install`]。
pub fn uninstall(kind: crate::ext_install::Kind, name: &str) -> Result<String, String> {
    ask_at(&instance(), "uninstall", kind, name, "")
}

pub fn install_at(
    instance_name: &str,
    kind: crate::ext_install::Kind,
    name: &str,
    content: &str,
) -> Result<String, String> {
    ask_at(instance_name, "install", kind, name, content)
}

pub fn uninstall_at(
    instance_name: &str,
    kind: crate::ext_install::Kind,
    name: &str,
) -> Result<String, String> {
    ask_at(instance_name, "uninstall", kind, name, "")
}

fn ask_at(
    instance_name: &str,
    verb: &str,
    kind: crate::ext_install::Kind,
    name: &str,
    content: &str,
) -> Result<String, String> {
    let mut stream = Stream::connect(endpoint(instance_name).0)
        .map_err(|_| "FEditor 沒有在執行，沒辦法安裝（先開啟 FEditor，再執行一次）".to_owned())?;
    // 要等使用者在視窗裡按確認，比其他請求久得多（比對方等的時間再多一點，讓對方的訊息先到）
    let _ = stream.set_read_timeout(Some(Duration::from_secs(INSTALL_WAIT_SECS + 10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut message = format!(
        "{MAGIC_SEND} {}\n{verb}\t{}\t{}\n",
        user_name(),
        kind.word(),
        escape(name)
    );
    let chars: Vec<char> = content.chars().collect();
    for chunk in chars.chunks(TEXT_CHUNK) {
        message.push_str(&format!("body\t{}\n", escape(&chunk.iter().collect::<String>())));
    }
    message.push('\n');
    stream
        .write_all(message.as_bytes())
        .map_err(|e| format!("送出失敗：{e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|_| "FEditor 沒有回應".to_owned())?;
    let reply = reply.trim_end_matches(['\r', '\n']);
    if reply == "OK" {
        Ok(String::new())
    } else if let Some(info) = reply.strip_prefix("OK\t") {
        Ok(unescape(info))
    } else if let Some(message) = reply.strip_prefix("ERR\t") {
        Err(unescape(message))
    } else {
        Err("FEditor 沒有回應（可能是不支援 install 的舊版，或別的使用者的 FEditor）".to_owned())
    }
}

/// 啟動時的角色。
pub enum Claim {
    /// 已經有 FEditor 在執行，路徑已經交給它了：這個行程可以結束（`wait` 時是檔案關閉之後），結束碼是對方回報的。
    Forwarded(i32),
    /// 我是第一個：用 [`serve`] 開始接收別人轉交的路徑。
    Primary(Primary),
    /// 沒辦法協調（連不上、對方不是 FEditor、建不了 socket…）：照常自己啟動。
    Standalone,
}

/// 主角：握著鎖檔（行程結束時由系統放掉）與監聽中的 socket。
pub struct Primary {
    listener: Listener,
    _lock: std::fs::File,
}

/// 搶鎖檔；搶到的清掉舊的 socket 檔再 listen。任何一步失敗都回 `None`。
fn become_primary(name: &str) -> Option<Primary> {
    let (sock, lock_path) = endpoint(name);
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)
        .ok()?;
    lock.try_lock().ok()?;
    // 有鎖才動 socket 檔：這時候留著的一定是上次當掉的殘骸
    let _ = std::fs::remove_file(&sock);
    let listener = Listener::bind(&sock).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600));
    }
    Some(Primary {
        listener,
        _lock: lock,
    })
}

fn user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default()
        .replace(['\r', '\n'], " ")
}

/// 決定這個行程的角色。沒有檔案的啟動（例如從開始功能表）一律開新視窗，不會去驚動別的視窗；
/// 有檔案時，已經有 FEditor 在跑就轉交給它（`wait` 時等到那些檔案關閉才回來）；`new_window` 則不轉交。
pub fn claim(targets: &[Target], wait: bool, new_window: bool) -> Claim {
    claim_at(&instance(), targets, wait, new_window)
}

pub fn claim_at(name: &str, targets: &[Target], wait: bool, new_window: bool) -> Claim {
    claim_with(name, targets, wait, new_window, &spawn_host)
}

/// 同 [`claim_at`]；`spawn` 是「沒有 FEditor 在執行又要等」時用來啟動視窗的函式（測試時換成替身）。
fn claim_with(
    name: &str,
    targets: &[Target],
    wait: bool,
    new_window: bool,
    spawn: &dyn Fn(&str) -> bool,
) -> Claim {
    let sock = endpoint(name).0;
    if new_window {
        return become_primary(name).map_or(Claim::Standalone, Claim::Primary);
    }
    // 同時啟動好幾個（在檔案總管選了很多個檔案）時，第一個搶到鎖的是主角，其餘的稍等它開始接收再轉交
    for attempt in 0..10 {
        match become_primary(name) {
            Some(primary) if wait && !targets.is_empty() => {
                // 要等檔案關閉的行程不能同時是視窗：放掉主角身分（鎖與 socket），另外開一個 FEditor 當視窗
                drop(primary);
                return host_then_wait(&sock, targets, name, spawn);
            }
            Some(primary) => return Claim::Primary(primary),
            None if targets.is_empty() => return Claim::Standalone,
            None => {
                if let Some(code) = forward(&sock, targets, wait) {
                    return Claim::Forwarded(code);
                }
                if attempt < 9 {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    Claim::Standalone
}

/// `feditor --open-terminal`、`feditor -e`：已經有 FEditor 在執行就交給它開分頁，沒有就由這個行程開視窗。
pub fn claim_run(run: &RunArgs, new_window: bool) -> Claim {
    claim_run_at(&instance(), run, new_window)
}

fn claim_run_at(name: &str, run: &RunArgs, new_window: bool) -> Claim {
    for attempt in 0..10 {
        if let Some(primary) = become_primary(name) {
            return Claim::Primary(primary);
        }
        if new_window {
            break;
        }
        if forward_run(&endpoint(name).0, run) {
            return Claim::Forwarded(0);
        }
        // 對方可能剛搶到鎖、還沒開始接收
        if attempt < 9 {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Claim::Standalone
}

/// 把 `run` 交給 `sock` 上的 FEditor；對方確認收到才是 `true`。
fn forward_run(sock: &Path, run: &RunArgs) -> bool {
    let Ok(mut stream) = Stream::connect(sock) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    allow_foreground();
    let mut message = format!("{MAGIC_RUN} {}\n", user_name());
    if let Some(cwd) = run.cwd.as_ref().and_then(|d| d.to_str()) {
        message.push_str(&format!("cwd\t{}\n", escape(cwd)));
    }
    for word in &run.command {
        message.push_str(&format!("arg\t{}\n", escape(word)));
    }
    message.push('\n');
    let mut reply = String::new();
    stream.write_all(message.as_bytes()).is_ok()
        && BufReader::new(stream).read_line(&mut reply).is_ok()
        && reply.trim() == "OK"
}

/// 讀 [`forward_run`] 第一行之後的內容，直到空行；格式不對、太長、沒有結尾空行都是 `None`。
fn parse_run(reader: &mut impl BufRead) -> Option<RunArgs> {
    let mut run = RunArgs::default();
    let mut reader = std::io::Read::take(reader, MAX_RUN_BYTES);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.strip_suffix('\n')?;
        if line.is_empty() {
            return Some(run);
        }
        match line.split_once('\t')? {
            ("cwd", dir) => run.cwd = Some(PathBuf::from(unescape(dir))),
            ("arg", word) => run.command.push(unescape(word)),
            _ => return None,
        }
    }
}

/// 啟動一個當視窗用的 FEditor，等它開始接收之後把檔案轉交過去並等到關閉。視窗要等一陣子才會開好，所以重試比較久。
/// 啟動不了或一直連不上就 `Standalone`：這個行程自己當視窗（等不到檔案關閉，但至少能編輯）。
fn host_then_wait(sock: &Path, targets: &[Target], name: &str, spawn: &dyn Fn(&str) -> bool) -> Claim {
    if !spawn(name) {
        return Claim::Standalone;
    }
    for _ in 0..HOST_START_TRIES {
        if let Some(code) = forward(sock, targets, true) {
            return Claim::Forwarded(code);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Claim::Standalone
}

/// 等視窗開始接收的最多次數（每次隔 100 毫秒）。
const HOST_START_TRIES: usize = 150;

/// 另外啟動一個 FEditor 當視窗（不帶檔案，之後由等待的行程轉交）。和呼叫端（例如 git）完全脫鉤：
/// 不繼承標準輸出入，不然呼叫端在等管線關閉時會被視窗卡住。
fn spawn_host(name: &str) -> bool {
    use std::process::{Command, Stdio};
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("--instance")
        .arg(name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP：不跟著呼叫端的主控台與 Ctrl+C
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
        // 上面的 Stdio::null 只換掉子行程自己的標準輸出入；呼叫端（git）交給這個行程的 handle（管線、重新導向的檔案）
        // 仍是「可繼承」的，會被一起帶進視窗行程，呼叫端就等不到管線關閉（或檔案一直被鎖住）。
        // 先把它們標成不可繼承（這個行程之後就會結束，不受影響）。
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        use windows_sys::Win32::System::Console::{
            GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        };
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: GetStdHandle 沒有指標參數；SetHandleInformation 對無效的 handle 只是回傳失敗，不會出事
            unsafe {
                let handle = GetStdHandle(which);
                if !handle.is_null() {
                    SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().is_ok()
}

/// 把檔案交給 `sock` 那個 socket 上的 FEditor。對方確認收到才回傳結束碼（沒有 `wait` 時是 0）；
/// `wait` 時還會等到對方說那些檔案關閉了，並帶回它回報的結束碼。轉交不成功回傳 `None`。
fn forward(sock: &Path, targets: &[Target], wait: bool) -> Option<i32> {
    let Ok(mut stream) = Stream::connect(sock) else {
        return None;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    allow_foreground();
    let mut message = format!("{MAGIC} {}\n", user_name());
    if wait {
        message.push_str("wait\n");
    }
    for target in targets {
        // 相對路徑要用「這個行程」的目前資料夾換成絕對路徑，對方的目前資料夾不一樣
        let absolute = std::path::absolute(&target.path).unwrap_or_else(|_| target.path.clone());
        if let Some(text) = absolute.to_str().filter(|t| !t.contains(['\r', '\n'])) {
            message.push_str(&format!(
                "open\t{}\t{}\t{text}\n",
                target.line.unwrap_or(0),
                target.col.unwrap_or(0)
            ));
        }
    }
    message.push('\n');
    if stream.write_all(message.as_bytes()).is_err() {
        return None;
    }
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    if reader.read_line(&mut reply).is_err() || reply.trim() != "OK" {
        return None;
    }
    if !wait {
        return Some(0);
    }
    // 檔案關閉要多久不一定：不設逾時。對方結束（連線斷了）也就不用等了
    let _ = reader.get_ref().set_read_timeout(None);
    let mut done = String::new();
    let _ = reader.read_line(&mut done);
    Some(parse_done(&done))
}

/// `DONE`（舊版）或 `DONE<TAB>結束碼` → 結束碼；讀不到（連線斷了）或看不懂就是 0。
fn parse_done(line: &str) -> i32 {
    line.trim()
        .strip_prefix("DONE\t")
        .and_then(|code| code.trim().parse().ok())
        .unwrap_or(0)
}

/// Windows 不讓背景行程把視窗拉到最前面；剛被使用者操作（右鍵選單）啟動的這個行程可以授權對方。
fn allow_foreground() {
    #[cfg(windows)]
    // SAFETY: 單純的系統呼叫，沒有指標參數；ASFW_ANY 是 u32::MAX
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
}

/// 開始接收別人轉交的路徑：背景執行緒處理連線，每收到一批就呼叫 `notify`（用來喚醒畫面）並把路徑送進回傳的通道。
pub fn serve(
    primary: Primary,
    notify: impl Fn() + Send + Sync + 'static,
) -> mpsc::Receiver<Request> {
    let (tx, rx) = mpsc::channel();
    let notify = std::sync::Arc::new(notify);
    std::thread::spawn(move || {
        // 整個 Primary（含鎖檔）搬進執行緒：它活著，鎖就一直握著。
        // 一定要具名綁定 `_lock`：closure 只會捕獲用到的欄位，不綁的話鎖檔在 serve 一回傳就被放掉了
        let Primary {
            listener,
            _lock: _lock_held,
        } = primary;
        for stream in listener.incoming().flatten() {
            // 每個連線各用一個執行緒：有人連上來卻不說話，不會卡住後面正常的請求
            let (tx, notify) = (tx.clone(), notify.clone());
            std::thread::spawn(move || {
                let Some(parsed) = read_request(stream) else {
                    return;
                };
                let (targets, wait, mut stream) = (parsed.targets, parsed.wait, parsed.stream);
                if let Some(run) = parsed.run {
                    let request = Request {
                        targets: Vec::new(),
                        done: None,
                        send: None,
                        install: None,
                        run: Some(run),
                    };
                    if tx.send(request).is_ok() {
                        let _ = stream.write_all(b"OK\n");
                        notify();
                    }
                    return;
                }
                if let Some(args) = parsed.install {
                    // install：要使用者在視窗裡確認，等很久；對方在等的時候不會有別的輸出
                    let (reply_tx, reply_rx) = mpsc::channel();
                    let expired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let request = Request {
                        targets: Vec::new(),
                        done: None,
                        send: None,
                        install: Some(InstallRequest {
                            kind: args.kind,
                            name: args.name,
                            content: args.content,
                            remove: args.remove,
                            reply: reply_tx,
                            expired: expired.clone(),
                        }),
                        run: None,
                    };
                    if tx.send(request).is_err() {
                        return;
                    }
                    notify();
                    let answer = match reply_rx.recv_timeout(Duration::from_secs(INSTALL_WAIT_SECS)) {
                        Ok(Ok(info)) if info.is_empty() => "OK\n".to_owned(),
                        Ok(Ok(info)) => format!("OK\t{}\n", escape(&info)),
                        Ok(Err(message)) => format!("ERR\t{}\n", escape(&message)),
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            format!("ERR\t{}\n", escape("FEditor 已經關閉，沒有安裝"))
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // 告訴畫面這個要求作廢了：對話框關掉，之後也不能再寫檔
                            expired.store(true, std::sync::atomic::Ordering::SeqCst);
                            format!(
                                "ERR\t{}\n",
                                escape("等不到使用者確認（FEditor 視窗裡的安裝對話框沒有人按），沒有安裝")
                            )
                        }
                    };
                    let _ = stream.write_all(answer.as_bytes());
                    return;
                }
                if let Some(args) = parsed.send {
                    // send：等畫面那邊處理完，把結果（OK 或錯誤）回給對方
                    dispatch_send(args, None, &tx, &*notify, &mut stream);
                    return;
                }
                if targets.is_empty() {
                    return;
                }
                let _ = stream.write_all(b"OK\n");
                let (done_tx, done_rx) = mpsc::channel();
                let done = wait.then_some(done_tx);
                if tx
                    .send(Request {
                        targets,
                        done,
                        send: None,
                        install: None,
                        run: None,
                    })
                    .is_err()
                {
                    return;
                }
                notify();
                // 等的話就停在這裡，直到畫面那邊說檔案都關了（recv 失敗是畫面結束了，不用再等）
                if wait && let Ok(code) = done_rx.recv() {
                    let _ = stream.write_all(format!("DONE\t{code}\n").as_bytes());
                }
                // 明確關閉連線：Windows 上 try_clone 出來的複本若沒被放掉，單靠 drop 不保證對方讀到 EOF
                let _ = stream.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    rx
}

/// 把一個 `send` 請求交給畫面執行緒、等它處理完，再把結果（`OK`、`OK⇥資訊` 或 `ERR⇥原因`）寫回連線。
/// `remote` 是區網上對方的位址（本機 socket 來的是 `None`）。
pub(crate) fn dispatch_send(
    args: SendArgs,
    remote: Option<String>,
    tx: &mpsc::Sender<Request>,
    notify: &(dyn Fn() + Send + Sync),
    stream: &mut impl Write,
) {
    let (reply_tx, reply_rx) = mpsc::channel();
    let request = Request {
        targets: Vec::new(),
        done: None,
        install: None,
        run: None,
        send: Some(SendRequest {
            terminal: args.terminal,
            terminal_id: args.terminal_id,
            items: args.items,
            paste: args.paste,
            delay_ms: args.delay_ms,
            new_terminal: args.new_terminal,
            from_uid: args.from_uid,
            lookup: args.lookup,
            list: args.list,
            remote,
            reply: reply_tx,
        }),
    };
    if tx.send(request).is_err() {
        return;
    }
    notify();
    let answer = match reply_rx.recv_timeout(Duration::from_secs(8)) {
        Ok(Ok(info)) if info.is_empty() => "OK\n".to_owned(),
        Ok(Ok(info)) => format!("OK\t{}\n", escape(&info)),
        Ok(Err(message)) => format!("ERR\t{}\n", escape(&message)),
        Err(_) => format!(
            "ERR\t{}\n",
            escape("FEditor 沒有及時處理（可能正在顯示對話框）")
        ),
    };
    let _ = stream.write_all(answer.as_bytes());
}

pub(crate) struct InstallArgs {
    pub(crate) kind: crate::ext_install::Kind,
    pub(crate) name: String,
    pub(crate) content: String,
    pub(crate) remove: bool,
}

struct Parsed {
    targets: Vec<Target>,
    wait: bool,
    /// `install` 請求的內容。
    install: Option<InstallArgs>,
    /// `send` 請求的內容。
    send: Option<SendArgs>,
    /// `feditor -e`、`--open-terminal` 請求的內容。
    run: Option<RunArgs>,
    stream: Stream,
}

/// 讀一個連線的請求；格式不對就 `None`。正確的話把連線交還：開檔的請求之後要先回 `OK`（`wait` 時再回 `DONE`），
/// `send` 要等處理完才回 `OK` 或錯誤。
fn read_request(stream: Stream) -> Option<Parsed> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    // 限制長度：不是我們的用戶端就不要一直讀下去
    std::io::Read::take(&mut reader, 4096)
        .read_line(&mut first)
        .ok()?;
    // 只去掉換行：沒有使用者名稱的環境（容器）裡，這一行本來就以空白結尾
    let first = first.trim_end_matches(['\r', '\n']);
    if first == format!("{MAGIC_RUN} {}", user_name()) {
        return Some(Parsed {
            targets: Vec::new(),
            wait: false,
            install: None,
            send: None,
            run: Some(parse_run(&mut reader)?),
            stream,
        });
    }
    if first != format!("{MAGIC} {}", user_name())
        && first != format!("{MAGIC_SEND} {}", user_name())
    {
        return None;
    }
    let Body {
        targets,
        wait,
        install,
        send,
    } = parse_body(&mut reader)?;
    Some(Parsed {
        targets,
        wait,
        install,
        send,
        run: None,
        stream,
    })
}

/// 請求第一行之後的內容（直到空行）解析出來的結果。本機 socket 與區網連線共用。
pub(crate) struct Body {
    pub(crate) targets: Vec<Target>,
    pub(crate) wait: bool,
    pub(crate) install: Option<InstallArgs>,
    pub(crate) send: Option<SendArgs>,
}

/// 讀請求第一行之後的每一行，直到空行；格式不對、太長、行太多、沒有結尾空行都是 `None`。
pub(crate) fn parse_body<R: BufRead>(reader: &mut R) -> Option<Body> {
    let mut targets = Vec::new();
    let mut wait = false;
    let mut send: Option<SendArgs> = None;
    let mut install: Option<InstallArgs> = None;
    for _ in 0..2000 {
        let mut line = String::new();
        if std::io::Read::take(&mut *reader, 32768)
            .read_line(&mut line)
            .ok()?
            == 0
        {
            return None; // 沒收到結束的空行就斷線
        }
        // 沒有換行結尾：一行長過上限被截斷了（或對方半途斷線），不是我們的用戶端，整個請求丟掉
        if !line.ends_with('\n') {
            return None;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            // 內容有大小上限：多出來的（不是我們的用戶端）直接丟掉這個請求
            if install
                .as_ref()
                .is_some_and(|i| i.content.len() > crate::ext_install::MAX_BYTES)
            {
                return None;
            }
            return Some(Body {
                targets,
                wait,
                install,
                send,
            });
        }
        if line == "wait" {
            wait = true;
        } else if let Some(rest) = line.strip_prefix("send\t") {
            let name = unescape(rest);
            send = Some(SendArgs {
                terminal: (!name.is_empty()).then_some(name),
                ..Default::default()
            });
        } else if let Some(rest) = line.strip_prefix("install\t") {
            let (kind, name) = rest.split_once('\t')?;
            install = Some(InstallArgs {
                kind: crate::ext_install::Kind::parse(kind)?,
                name: unescape(name),
                content: String::new(),
                remove: false,
            });
        } else if let Some(rest) = line.strip_prefix("uninstall\t") {
            let (kind, name) = rest.split_once('\t')?;
            install = Some(InstallArgs {
                kind: crate::ext_install::Kind::parse(kind)?,
                name: unescape(name),
                content: String::new(),
                remove: true,
            });
        } else if let Some(rest) = line.strip_prefix("body\t") {
            let install = install.as_mut()?;
            // 移除不帶內容
            if install.remove {
                return None;
            }
            install.content.push_str(&unescape(rest));
            // 邊收邊擋：超過上限就不再收下去
            if install.content.len() > crate::ext_install::MAX_BYTES {
                return None;
            }
        } else if let Some(rest) = line.strip_prefix("text\t") {
            send.as_mut()?.items.push(SendItem::Text(unescape(rest)));
        } else if let Some(rest) = line.strip_prefix("key\t") {
            send.as_mut()?.items.push(SendItem::Key(unescape(rest)));
        } else if line == "paste" {
            send.as_mut()?.paste = true;
        } else if let Some(rest) = line.strip_prefix("delay\t") {
            send.as_mut()?.delay_ms = Some(rest.trim().parse().ok()?);
        } else if let Some(rest) = line.strip_prefix("to\t") {
            send.as_mut()?.terminal_id = Some(rest.trim().parse().ok()?);
        } else if let Some(rest) = line.strip_prefix("port\t") {
            send.as_mut()?.reply_port = Some(rest.trim().parse().ok()?);
        } else if line == "lookup" {
            send.as_mut()?.lookup = true;
        } else if line == "list" {
            send.as_mut()?.list = true;
        } else if let Some(rest) = line.strip_prefix("from\t") {
            send.as_mut()?.from_uid = Some(rest.trim().parse().ok()?);
        } else if let Some(rest) = line.strip_prefix("new\t") {
            let mut f = rest.splitn(3, '\t');
            let (name, shell, cwd) = (
                unescape(f.next()?),
                unescape(f.next()?),
                unescape(f.next()?),
            );
            let some = |t: String| (!t.is_empty()).then_some(t);
            send.as_mut()?.new_terminal = Some(NewTerminal {
                name: some(name),
                shell: some(shell),
                cwd: some(cwd).map(PathBuf::from),
            });
        } else if let Some(rest) = line.strip_prefix("open\t") {
            let mut f = rest.splitn(3, '\t');
            let (l, c, path) = (f.next()?, f.next()?, f.next()?);
            let num = |t: &str| t.parse::<usize>().ok().filter(|&n| n > 0);
            targets.push(Target {
                path: PathBuf::from(path),
                line: num(l),
                col: num(c),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 測試用的 socket 與鎖檔的檔名前綴（`feditor-<使用者>-test-`）。
    fn test_prefix() -> String {
        format!("feditor-{}-test-", user_tag())
    }

    /// 刪掉 `runtime_dir()` 裡測試留下的 socket 與鎖檔。`only_mine` 為真時只刪這個行程的（結束時用）；
    /// 否則刪別的行程留下的：鎖得到鎖檔就表示那個行程已經結束（當掉、被殺掉也一樣），沒有人在用。
    fn remove_test_files(only_mine: bool) {
        let prefix = test_prefix();
        let mine = format!("{prefix}{}-", std::process::id());
        let Ok(entries) = std::fs::read_dir(runtime_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = file.strip_suffix(".lock") else {
                continue;
            };
            if !stem.starts_with(&prefix) || stem.starts_with(&mine) != only_mine {
                continue;
            }
            let free = only_mine
                || std::fs::OpenOptions::new()
                    .write(true)
                    .open(entry.path())
                    .is_ok_and(|f| f.try_lock().is_ok());
            if free {
                let _ = std::fs::remove_file(runtime_dir().join(format!("{stem}.sock")));
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// 測試行程結束時（正常結束，`exit` 會呼叫）刪掉自己留下的檔案。
    extern "C" fn cleanup_at_exit() {
        remove_test_files(true);
    }

    unsafe extern "C" {
        fn atexit(callback: extern "C" fn()) -> i32;
    }

    /// 每個測試各用一個沒人用的執行個體名稱（行程編號加流水號；洩漏字串讓它可以複製進執行緒）。
    ///
    /// 第一次呼叫時順便清掉以前當掉的測試行程留下的檔案，並登記結束時清掉這一次的：
    /// 不然 `/run/user/<uid>` 裡的 `feditor-*-test-*.sock` 會越積越多。
    fn free_name() -> &'static str {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        static SETUP: std::sync::Once = std::sync::Once::new();
        SETUP.call_once(|| {
            remove_test_files(false);
            // SAFETY: atexit 只是登記一個沒有參數的回呼；回呼只做刪檔，不碰其他狀態
            unsafe { atexit(cleanup_at_exit) };
        });
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::leak(format!("test-{}-{n}", std::process::id()).into_boxed_str())
    }

    #[test]
    fn leftover_test_files_of_dead_processes_are_swept_and_live_ones_kept() {
        // 假裝是別的（已結束）行程留下的，與正在執行（鎖著）的
        let dead = format!("{}999999991-0", test_prefix());
        let live = format!("{}999999992-0", test_prefix());
        let dir = runtime_dir();
        for stem in [&dead, &live] {
            std::fs::write(dir.join(format!("{stem}.sock")), "").unwrap();
            std::fs::write(dir.join(format!("{stem}.lock")), "").unwrap();
        }
        let held = std::fs::OpenOptions::new()
            .write(true)
            .open(dir.join(format!("{live}.lock")))
            .unwrap();
        held.lock().unwrap();
        remove_test_files(false);
        assert!(!dir.join(format!("{dead}.sock")).exists());
        assert!(!dir.join(format!("{dead}.lock")).exists());
        assert!(dir.join(format!("{live}.sock")).exists(), "有人鎖著的不能刪");
        drop(held);
        remove_test_files(false);
        assert!(!dir.join(format!("{live}.lock")).exists());
    }

    fn sock(name: &str) -> PathBuf {
        endpoint(name).0
    }
    #[test]
    fn a_program_to_run_goes_to_the_running_window_word_for_word() {
        let name = free_name();
        let run = RunArgs {
            cwd: Some(PathBuf::from("/a\tb")),
            command: ["sh", "-c", "echo 'a\\n'\n\techo 中文", "", &"長".repeat(50_000)]
                .map(str::to_owned)
                .to_vec(),
        };
        let Claim::Primary(primary) = claim_run_at(name, &run, false) else {
            panic!("沒有別的視窗：自己開")
        };
        let rx = serve(primary, || {});
        assert!(matches!(claim_run_at(name, &run, false), Claim::Forwarded(0)));
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(got.run, Some(run.clone()));
        assert!(matches!(claim_run_at(name, &run, true), Claim::Standalone), "-n 不轉交");
        assert!(rx.try_recv().is_err());
        // 區網連線用的解析器認不出這種要求
        let raw = "cwd\t/x\narg\tsh\n\n";
        assert_eq!(parse_run(&mut raw.as_bytes()).unwrap().command, ["sh"]);
        let body = parse_body(&mut raw.as_bytes()).unwrap();
        assert!(body.send.is_none() && body.install.is_none() && body.targets.is_empty());
        for bad in ["arg\tsh\n", "arg\tsh", "what\tsh\n\n", "sh\n\n"] {
            assert!(parse_run(&mut bad.as_bytes()).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn the_first_instance_is_primary_and_later_ones_forward_their_paths() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!("第一個應該是主角")
        };
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = woken.clone();
        let rx = serve(listener, move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        // 沒有路徑的啟動（開始功能表）：不轉交，自己開新視窗
        assert!(matches!(
            claim_at(name, &[], false, false),
            Claim::Standalone
        ));
        // 有路徑：轉交給主角，自己結束
        let file = std::env::temp_dir().join("feditor single instance 測試.txt");
        let folder = std::env::temp_dir();
        let targets = [
            Target::plain(file.clone()),
            Target {
                path: folder.clone(),
                line: Some(12),
                col: Some(3),
            },
        ];
        assert!(matches!(
            claim_at(name, &targets, false, false),
            Claim::Forwarded(0)
        ));
        let got = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(
            got.targets,
            targets.to_vec(),
            "路徑原樣送到（含空白與中文）與行、欄"
        );
        assert!(got.done.is_none());
        // 路徑先進通道、之後才喚醒畫面（畫面醒來一定拿得到路徑），所以收到路徑時喚醒可能還沒執行：稍等一下
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while woken.load(std::sync::atomic::Ordering::SeqCst) == 0
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            woken.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "每一批喚醒畫面一次"
        );
    }

    #[test]
    fn relative_paths_become_absolute_for_the_receiver() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        assert!(forward(&sock(name), &[Target::plain("relative.txt")], false).is_some());
        let got = rx.recv_timeout(Duration::from_secs(3)).unwrap().targets;
        assert!(
            got[0].path.is_absolute() && got[0].path.ends_with("relative.txt"),
            "{got:?}"
        );
    }

    #[test]
    fn strangers_and_other_users_are_ignored() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let send = |text: &str| {
            let mut s = Stream::connect(sock(name)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            s.write_all(text.as_bytes()).unwrap();
            let mut reply = String::new();
            let _ = BufReader::new(s).read_line(&mut reply);
            reply
        };
        // 網頁送來的 HTTP 請求、別的使用者、沒有結束空行：都不回 OK，也不開任何檔案
        assert_eq!(
            send("POST / HTTP/1.1\r\nHost: localhost\r\n\r\n/etc/passwd\n\n"),
            ""
        );
        // 舊版只認得 FEDITOR2：send 的開頭它不會回 OK（用戶端據此知道對方不支援）
        assert_eq!(
            send(&format!("{MAGIC_SEND} someone-else\nsend\t\ntext\tx\n\n")),
            ""
        );
        assert_eq!(
            send(&format!("{MAGIC} someone-else\nopen\t0\t0\t/tmp/x\n\n")),
            ""
        );
        assert_eq!(
            send(&format!("{MAGIC} {}\nopen\t0\t0\t/tmp/x\n", user_name())),
            ""
        );
        assert!(
            rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "不該收到任何路徑"
        );
        // 之後正常的請求還是收得到
        assert!(forward(&sock(name), &[Target::plain("/tmp/ok.txt")], false).is_some());
        assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok());
    }

    #[test]
    fn a_socket_held_by_something_else_falls_back_to_a_normal_start() {
        // 鎖被別人握著、socket 上也有東西接受連線卻不回應（不是 FEditor）：轉交失敗，重試之後照常啟動
        let name = free_name();
        let (sock_path, lock_path) = endpoint(name);
        let lock = std::fs::File::create(lock_path).unwrap();
        lock.try_lock().unwrap();
        let blocker = Listener::bind(&sock_path).unwrap();
        std::thread::spawn(move || {
            for s in blocker.incoming().flatten() {
                drop(s);
            }
        });
        assert!(matches!(
            claim_at(name, &[Target::plain("x.txt")], false, false),
            Claim::Standalone
        ));
        drop(lock);
    }

    #[test]
    fn a_stale_socket_file_left_by_a_crash_is_replaced_by_the_next_primary() {
        // 上次當掉：socket 檔還在，但沒有人握鎖、也沒有人在聽
        let name = free_name();
        let (sock_path, _) = endpoint(name);
        drop(Listener::bind(&sock_path).unwrap());
        assert!(sock_path.exists(), "殭屍檔還在");
        let Claim::Primary(primary) = claim_at(name, &[], false, false) else {
            panic!("沒有人握鎖，應該能接手")
        };
        let rx = serve(primary, || {});
        assert!(forward(&sock_path, &[Target::plain("/tmp/s.txt")], false).is_some());
        assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok());
    }

    #[test]
    fn different_instance_names_are_independent_worlds() {
        let (a, b) = (free_name(), free_name());
        let Claim::Primary(pa) = claim_at(a, &[], false, false) else {
            panic!()
        };
        let Claim::Primary(pb) = claim_at(b, &[], false, false) else {
            panic!("另一個名稱不受影響，也該是主角")
        };
        let (rx_a, rx_b) = (serve(pa, || {}), serve(pb, || {}));
        assert!(forward(&sock(b), &[Target::plain("/tmp/b.txt")], false).is_some());
        assert!(rx_b.recv_timeout(Duration::from_secs(3)).is_ok());
        assert!(rx_a.recv_timeout(Duration::from_millis(200)).is_err());
    }
    #[test]
    fn a_waiting_client_returns_only_after_the_receiver_says_done() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let (result_tx, result_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = result_tx.send(forward(&sock(name), &[Target::plain("/tmp/w.txt")], true));
        });
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            result_rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "檔案還沒關，不該回來"
        );
        req.done.unwrap().send(7).unwrap();
        // 有上限地等：卡住時 15 秒就失敗
        let result = result_rx
            .recv_timeout(Duration::from_secs(15))
            .expect("客戶端 15 秒內沒有收到結束碼（伺服器送出 DONE 後對方仍被卡住）");
        assert_eq!(result, Some(7), "對方回報的結束碼原樣帶回來");
    }

    #[test]
    fn done_lines_from_new_and_old_servers_both_parse() {
        assert_eq!(parse_done("DONE\t1\n"), 1);
        assert_eq!(parse_done("DONE\t0\n"), 0);
        assert_eq!(parse_done("DONE\n"), 0, "舊版只回 DONE");
        assert_eq!(parse_done(""), 0, "連線斷了");
        assert_eq!(parse_done("DONE\tabc\n"), 0);
    }

    /// 沒有 FEditor 在執行又要等：放掉主角身分、啟動視窗、轉交過去，結束碼從視窗那邊帶回來。
    #[test]
    fn waiting_without_a_running_editor_starts_a_host_and_forwards_to_it() {
        let name = free_name();
        let (rx_tx, rx_rx) = mpsc::channel();
        let spawn = move |n: &str| {
            // 扮演新開的視窗：不帶檔案啟動就成為主角，開始接收
            let Claim::Primary(primary) = claim_at(n, &[], false, false) else {
                return false;
            };
            rx_tx.send(serve(primary, || {})).is_ok()
        };
        let app = std::thread::spawn(move || {
            let rx: mpsc::Receiver<Request> = rx_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let req = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(req.targets.len(), 1);
            req.done.expect("對方在等").send(1).unwrap();
        });
        let claim = claim_with(name, &[Target::plain("/tmp/COMMIT_EDITMSG")], true, false, &spawn);
        assert!(matches!(claim, Claim::Forwarded(1)));
        app.join().unwrap();
    }

    #[test]
    fn waiting_gives_up_and_runs_standalone_when_no_host_can_be_started() {
        let name = free_name();
        let claim = claim_with(name, &[Target::plain("x.txt")], true, false, &|_| false);
        assert!(matches!(claim, Claim::Standalone));
        // 放掉的主角身分已經還回去：之後的啟動還是能成為主角
        assert!(matches!(
            claim_at(name, &[], false, false),
            Claim::Primary(_)
        ));
    }

    #[test]
    fn a_waiting_client_gives_up_waiting_when_the_receiver_goes_away() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let (result_tx, result_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = result_tx.send(forward(&sock(name), &[Target::plain("/tmp/w.txt")], true));
        });
        drop(rx.recv_timeout(Duration::from_secs(3)).unwrap()); // 丟掉 done：不用等了
        // 有上限地等：卡住時 15 秒就失敗，不要拖到 CI 的總逾時
        let result = result_rx.recv_timeout(Duration::from_secs(15)).expect(
            "客戶端 15 秒內沒有讀到 EOF（--wait 伺服器關閉連線後對方仍被卡住）",
        );
        assert_eq!(result, Some(0));
    }

    #[test]
    fn send_carries_text_and_keys_and_returns_the_receivers_answer() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        // 扮演畫面那一邊：收到 send 就檢查內容，名稱叫「壞」的回報失敗
        let app = std::thread::spawn(move || {
            for _ in 0..2 {
                let send = rx
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap()
                    .send
                    .unwrap();
                let answer = if send.terminal.as_deref() == Some("壞") {
                    Err("找不到終端機「壞」".to_owned())
                } else {
                    Ok(String::new())
                };
                if answer.is_ok() {
                    assert_eq!(send.terminal.as_deref(), Some("伺服器"));
                    assert!(send.paste, "--paste 旗標送到");
                    assert_eq!(send.delay_ms, Some(350), "--delay 送到");
                    assert_eq!(
                        send.items,
                        vec![
                            SendItem::Text("ls\ttab\\back\nline2".into()),
                            SendItem::Key("Enter".into())
                        ],
                        "tab、反斜線、換行原樣送到"
                    );
                }
                send.reply.send(answer).unwrap();
            }
        });
        let args = SendArgs {
            terminal: Some("伺服器".into()),
            items: vec![
                SendItem::Text("ls\ttab\\back\nline2".into()),
                SendItem::Key("Enter".into()),
            ],
            paste: true,
            delay_ms: Some(350),
            ..Default::default()
        };
        assert_eq!(send_at(name, &args), Ok(String::new()));
        let bad = SendArgs {
            terminal: Some("壞".into()),
            items: vec![SendItem::Key("Enter".into())],
            ..Default::default()
        };
        assert_eq!(send_at(name, &bad), Err("找不到終端機「壞」".to_owned()));
        app.join().unwrap();
        // 沒人在聽
        assert!(
            send_at(free_name(), &args)
                .unwrap_err()
                .contains("沒有在執行")
        );
    }

    #[test]
    fn escaping_round_trips_special_characters_and_long_text_is_split() {
        let text = "a\tb\\n\r\n中文\\";
        assert_eq!(unescape(&escape(text)), text);
        assert!(!escape(text).contains(['\n', '\r', '\t']));
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let long = "字".repeat(TEXT_CHUNK * 2 + 5);
        let sent = long.clone();
        let client = std::thread::spawn(move || {
            send_at(
                name,
                &SendArgs {
                    items: vec![SendItem::Text(sent)],
                    ..Default::default()
                },
            )
        });
        let send = rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .send
            .unwrap();
        let joined: String = send
            .items
            .iter()
            .map(|i| match i {
                SendItem::Text(t) => t.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(joined, long, "拆成好幾行送，收到的接起來和原本一樣");
        assert!(send.items.len() >= 3 && send.terminal.is_none());
        send.reply.send(Ok(String::new())).unwrap();
        assert_eq!(client.join().unwrap(), Ok(String::new()));
    }

    #[test]
    fn new_terminal_and_from_travel_to_the_receiver_and_the_new_name_comes_back() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            send_at(
                name,
                &SendArgs {
                    items: vec![SendItem::Key("Enter".into())],
                    new_terminal: Some(NewTerminal {
                        name: Some("伺服\t器".into()),
                        shell: Some("pwsh -NoLogo".into()),
                        cwd: Some(std::env::temp_dir()),
                    }),
                    from_uid: Some(7),
                    terminal_id: Some(3),
                    ..Default::default()
                },
            )
        });
        let send = rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .send
            .unwrap();
        let new = send.new_terminal.expect("有開新終端機的要求");
        assert_eq!(new.name.as_deref(), Some("伺服\t器"));
        assert_eq!(new.shell.as_deref(), Some("pwsh -NoLogo"));
        assert_eq!(new.cwd, Some(std::env::temp_dir()));
        assert_eq!(send.from_uid, Some(7));
        assert_eq!(send.terminal_id, Some(3), "用編號指定的目的地送到");
        send.reply.send(Ok("伺服\t器".into())).unwrap();
        assert_eq!(client.join().unwrap(), Ok("伺服\t器".to_owned()));
        // 沒指定的欄位（空字串）收到是 None；沒指定資料夾時用送出者所在的資料夾
        let client = std::thread::spawn(move || {
            send_at(
                name,
                &SendArgs {
                    new_terminal: Some(NewTerminal::default()),
                    ..Default::default()
                },
            )
        });
        let send = rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .send
            .unwrap();
        let new = send.new_terminal.unwrap();
        assert!(new.name.is_none() && new.shell.is_none());
        assert_eq!(new.cwd, std::env::current_dir().ok());
        assert!(send.items.is_empty() && send.from_uid.is_none());
        send.reply.send(Err("窗格太小".into())).unwrap();
        assert_eq!(client.join().unwrap(), Err("窗格太小".to_owned()));
    }

    #[test]
    fn name_of_asks_for_the_name_of_a_terminal_by_its_number() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            send_at(
                name,
                &SendArgs {
                    terminal_id: Some(9),
                    lookup: true,
                    ..Default::default()
                },
            )
        });
        let send = rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .send
            .unwrap();
        assert!(send.lookup && send.terminal_id == Some(9) && send.items.is_empty());
        send.reply.send(Ok("審查".into())).unwrap();
        assert_eq!(client.join().unwrap(), Ok("審查".to_owned()));
    }

    #[test]
    fn list_asks_for_all_terminals_and_the_multi_line_answer_comes_back_intact() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            send_at(
                name,
                &SendArgs {
                    list: true,
                    ..Default::default()
                },
            )
        });
        let send = rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .send
            .unwrap();
        assert!(send.list && !send.lookup && send.items.is_empty());
        let answer = "#3\t終端機 2\t\n#9\t伺服器\tC:\\code\\app";
        send.reply.send(Ok(answer.into())).unwrap();
        assert_eq!(
            client.join().unwrap(),
            Ok(answer.to_owned()),
            "換行、Tab、反斜線原樣回來"
        );
    }

    #[test]
    fn install_carries_kind_name_and_long_content_and_returns_the_users_answer() {
        use crate::ext_install::Kind;
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        // 比一行的上限（4000 字元）長，含換行、Tab、反斜線、中文
        let content: String = (0..2500).map(|n| format!("行{n}\t\\x\r\n")).collect();
        assert!(content.chars().count() > TEXT_CHUNK * 2);
        let sent = content.clone();
        let client = std::thread::spawn(move || install_at(name, Kind::Macro, "加 括號", &sent));
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(req.send.is_none() && req.targets.is_empty());
        let install = req.install.unwrap();
        assert_eq!((install.kind, install.name.as_str()), (Kind::Macro, "加 括號"));
        assert_eq!(install.content, content, "內容一個字都不能少");
        install.reply.send(Ok("已安裝：x".into())).unwrap();
        assert_eq!(client.join().unwrap(), Ok("已安裝：x".to_owned()));

        // 使用者不同意：錯誤原因原樣回到指令
        let client = std::thread::spawn(move || install_at(name, Kind::Theme, "t", "name = T\n"));
        let install = rx.recv_timeout(Duration::from_secs(3)).unwrap().install.unwrap();
        install.reply.send(Err("使用者沒有同意安裝".into())).unwrap();
        assert_eq!(client.join().unwrap(), Err("使用者沒有同意安裝".to_owned()));

        // 對方（視窗）關了：回覆的那一端沒了，指令馬上得到說明，不用等到逾時
        let client = std::thread::spawn(move || install_at(name, Kind::Syntax, "s", "name = S\n"));
        drop(rx.recv_timeout(Duration::from_secs(3)).unwrap());
        assert!(client.join().unwrap().unwrap_err().contains("已經關閉"));
    }

    #[test]
    fn uninstall_carries_kind_and_name_with_the_remove_flag() {
        use crate::ext_install::Kind;
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || uninstall_at(name, Kind::Syntax, "加 括號"));
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let job = req.install.unwrap();
        assert!(job.remove);
        assert_eq!((job.kind, job.name.as_str()), (Kind::Syntax, "加 括號"));
        assert!(job.content.is_empty());
        job.reply.send(Ok("已移除".into())).unwrap();
        assert_eq!(client.join().unwrap(), Ok("已移除".to_owned()));
    }

    #[test]
    fn install_requests_with_a_bad_kind_or_oversized_content_are_dropped() {
        use std::io::Read;
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let raw = |lines: &str| {
            let mut stream = Stream::connect(endpoint(name).0).unwrap();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            // 伺服器丟掉請求時會提早關線，這邊還在寫就可能收到 Broken pipe（macOS 常見）：那正是預期的，不算失敗
            let _ = stream.write_all(format!("{MAGIC_SEND} {}\n{lines}\n", user_name()).as_bytes());
            let mut answer = String::new();
            let _ = stream.read_to_string(&mut answer);
            answer
        };
        // 不認得的種類、沒有 install 就先送 body：整個請求丟掉，沒有任何回覆也不會送進畫面
        assert_eq!(raw("install\tbogus\tx\nbody\ta\n"), "");
        assert_eq!(raw("body\ta\n"), "");
        // 超過大小上限（分成一行 4000 字元的很多行）
        let chunk = "x".repeat(TEXT_CHUNK);
        let lines = format!("install\tmacro\tx\n{}", format!("body\t{chunk}\n").repeat(70));
        assert_eq!(raw(&lines), "");
        // 單行長過協定的上限：被截斷的請求不能當成有效的送進畫面
        let huge = "x".repeat(40_000);
        assert_eq!(raw(&format!("install\tmacro\tx\nbody\t{huge}\n")), "");
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "不該有請求進到畫面");
    }
    #[test]
    fn instance_names_are_checked_and_the_old_port_maps_to_one() {
        assert!(valid_instance("dev") && valid_instance("a-b_9"));
        assert!(!valid_instance("") && !valid_instance("a b") && !valid_instance("../x"));
        assert!(!valid_instance(&"x".repeat(33)));
        assert_eq!(instance_for_port(49732), "port-49732");
        assert_eq!(
            instance_for_port(49731),
            DEFAULT_INSTANCE,
            "舊的預設埠就是沒指定：舊版開的終端機帶著它，也要找得到現在的視窗"
        );
        // 只讀、不改環境變數，也不呼叫 set_instance（測試是平行跑的，全域狀態會互相影響）：
        // 沒設時是預設，設了的測試環境就不比
        if std::env::var_os("FEDITOR_INSTANCE").is_none() && std::env::var_os("FEDITOR_PORT").is_none() {
            assert_eq!(instance(), DEFAULT_INSTANCE);
        }
    }
    #[test]
    fn new_window_never_forwards() {
        let name = free_name();
        let Claim::Primary(listener) = claim_at(name, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        assert!(matches!(
            claim_at(name, &[Target::plain("/tmp/n.txt")], false, true),
            Claim::Standalone
        ));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }
}
