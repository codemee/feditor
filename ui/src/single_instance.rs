//! 單一執行個體：用命令列給路徑啟動（檔案總管、Finder 的右鍵選單）時，如果已經有 FEditor 在執行，
//! 就把路徑交給它去開，自己直接結束；沒有才自己啟動。
//!
//! 做法：第一個啟動的 FEditor 在本機的固定埠（127.0.0.1）上監聽。埠只能被一個行程綁住，
//! 所以「綁得到」就是「我是第一個」，這是不會有時間差的鎖；行程結束（包括當掉）時系統自動放掉，不會有殘留的鎖檔。
//! 後來啟動的綁不到，就連上去把路徑傳過去。
//!
//! 通訊協定（一行一筆文字）：
//! ```text
//! 用戶端 → FEDITOR2 <使用者名稱>
//! 用戶端 → wait（要等檔案關閉才結束時才有這一行）
//! 用戶端 → open<TAB><行><TAB><欄><TAB><絕對路徑>（有幾個就幾行；行、欄是 0 表示沒指定）
//! 用戶端 → send<TAB><終端機名稱，可空>（feditor terminal send：之後接 text<TAB><文字>、key<TAB><按鍵>；文字裡的反斜線、換行、TAB 寫成 \\ \n \r \t）
//! 用戶端 → to<TAB><目的地的終端機編號>、lookup（只問 to 那個終端機的名稱，回 OK<TAB><名稱>）、list（只問現在有哪些終端機，回 OK<TAB>每行「#編號<TAB>名稱<TAB>資料夾」，行與欄的分隔照上面的跳脫）、paste、from<TAB><送出者的終端機編號>、new<TAB><名稱><TAB><shell><TAB><資料夾>（send 才有；new 是先開新終端機，三個欄位都可以空）
//! 用戶端 → （空行，結束）
//! 伺服器 → OK（send 是處理完才回；開了新終端機時是 OK<TAB><它的名稱>；失敗回 ERR<TAB><原因>）
//! 伺服器 → DONE（只有 wait 才有：那些檔案都關閉之後）
//! ```
//! 第一行必須是這個固定的開頭加上同一個使用者名稱：網頁或別的程式亂送的資料（例如 HTTP 請求）
//! 開頭對不上就直接丟掉；同一台機器上別的使用者的 FEditor 也不會互相收到路徑。

use crate::cli::{NewTerminal, SendArgs, SendItem, Target};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// 預設監聽的埠。被別的軟體佔走時，FEditor 會當成「連不上」，照常自己啟動（只是不會互相轉交）。
///
/// 要同時跑兩個互不干擾的 FEditor（例如測試版和正式版）時，用 `--port` 或環境變數 `FEDITOR_PORT` 改埠。
pub const DEFAULT_PORT: u16 = 49731;

/// 命令列 `--port` 指定的埠（0 是沒指定）。啟動時由 `main` 設定一次。
static PORT_OVERRIDE: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// 設定命令列 `--port` 指定的埠，之後 [`port`] 就用它。
pub fn set_port(port: u16) {
    PORT_OVERRIDE.store(port, std::sync::atomic::Ordering::Relaxed);
}

/// 實際用的埠：命令列 `--port` 優先，其次環境變數 `FEDITOR_PORT`（1024 以上的數字），否則 [`DEFAULT_PORT`]。
/// 這個 FEditor 開的終端機會帶著 `FEDITOR_PORT`，所以從裡面下的 `feditor terminal` 指令會送到同一個 FEditor。
pub fn port() -> u16 {
    match PORT_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => std::env::var("FEDITOR_PORT")
            .ok()
            .and_then(|v| v.trim().parse::<u16>().ok())
            .filter(|&p| p >= 1024)
            .unwrap_or(DEFAULT_PORT),
        p => p,
    }
}

const MAGIC: &str = "FEDITOR2";
/// `terminal` 系列用另一個開頭：不認得它的舊版會把它當成陌生資料直接丟掉（用戶端就知道對方太舊），
/// 不會像開檔請求那樣不管內容就回 OK。
const MAGIC_SEND: &str = "FEDITOR3";

/// 轉交來的一批要開的檔案，或一個 `terminal` 子命令的要求（送內容、開新終端機、查名稱、列清單）。
pub struct Request {
    pub targets: Vec<Target>,
    /// 對方在等：這些檔案都關閉之後，對 `done` 送一個訊號（或直接丟掉它，表示不用等了）。
    pub done: Option<mpsc::Sender<()>>,
    pub send: Option<SendRequest>,
}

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
    /// 成功時回覆附帶的資訊（開了新終端機或 `lookup` 就是名稱，`list` 是清單，沒有就是空字串）。
    pub reply: mpsc::Sender<Result<String, String>>,
}

/// 文字要拆成不超過這麼多字元一行送出（協定一行有長度上限）。
const TEXT_CHUNK: usize = 4000;

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn unescape(text: &str) -> String {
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
    send_at(port(), args)
}

pub fn send_at(port: u16, args: &SendArgs) -> Result<String, String> {
    let mut stream = TcpStream::connect_timeout(&address(port), Duration::from_millis(500))
        .map_err(|_| "FEditor 沒有在執行，沒辦法送".to_owned())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut message = format!(
        "{MAGIC_SEND} {}\nsend\t{}\n",
        user_name(),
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
        Err(
            "FEditor 沒有回應（可能是不支援 terminal 子命令的舊版，或別的使用者的 FEditor）"
                .to_owned(),
        )
    }
}

/// 啟動時的角色。
pub enum Claim {
    /// 已經有 FEditor 在執行，路徑已經交給它了：這個行程可以結束。
    Forwarded,
    /// 我是第一個：用 [`serve`] 開始接收別人轉交的路徑。
    Primary(TcpListener),
    /// 沒辦法協調（埠被別的軟體佔用、連不上、對方不是 FEditor…）：照常自己啟動。
    Standalone,
}

fn user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default()
        .replace(['\r', '\n'], " ")
}

fn address(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// 決定這個行程的角色。沒有檔案的啟動（例如從開始功能表）一律開新視窗，不會去驚動別的視窗；
/// 有檔案時，已經有 FEditor 在跑就轉交給它（`wait` 時等到那些檔案關閉才回來）；`new_window` 則不轉交。
pub fn claim(targets: &[Target], wait: bool, new_window: bool) -> Claim {
    claim_at(port(), targets, wait, new_window)
}

pub fn claim_at(port: u16, targets: &[Target], wait: bool, new_window: bool) -> Claim {
    let addr = address(port);
    if new_window {
        return TcpListener::bind(addr).map_or(Claim::Standalone, Claim::Primary);
    }
    // 同時啟動好幾個（在檔案總管選了很多個檔案）時，第一個綁到的是主角，其餘的稍等它開始接收再轉交
    for attempt in 0..10 {
        match TcpListener::bind(addr) {
            Ok(listener) => return Claim::Primary(listener),
            Err(_) if targets.is_empty() => return Claim::Standalone,
            Err(_) => {
                if forward(addr, targets, wait) {
                    return Claim::Forwarded;
                }
                if attempt < 9 {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    Claim::Standalone
}

/// 把檔案交給 `addr` 上的 FEditor。對方確認收到才回傳 `true`；`wait` 時還會等到對方說那些檔案關閉了。
fn forward(addr: SocketAddr, targets: &[Target], wait: bool) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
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
        return false;
    }
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    if reader.read_line(&mut reply).is_err() || reply.trim() != "OK" {
        return false;
    }
    if wait {
        // 檔案關閉要多久不一定：不設逾時。對方結束（連線斷了）也就不用等了
        let _ = reader.get_ref().set_read_timeout(None);
        let mut done = String::new();
        let _ = reader.read_line(&mut done);
    }
    true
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
    listener: TcpListener,
    notify: impl Fn() + Send + Sync + 'static,
) -> mpsc::Receiver<Request> {
    let (tx, rx) = mpsc::channel();
    let notify = std::sync::Arc::new(notify);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // 每個連線各用一個執行緒：有人連上來卻不說話，不會卡住後面正常的請求
            let (tx, notify) = (tx.clone(), notify.clone());
            std::thread::spawn(move || {
                let Some(parsed) = read_request(stream) else {
                    return;
                };
                let (targets, wait, mut stream) = (parsed.targets, parsed.wait, parsed.stream);
                if let Some(args) = parsed.send {
                    // send：等畫面那邊處理完，把結果（OK 或錯誤）回給對方
                    let (reply_tx, reply_rx) = mpsc::channel();
                    let request = Request {
                        targets: Vec::new(),
                        done: None,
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
                    })
                    .is_err()
                {
                    return;
                }
                notify();
                // 等的話就停在這裡，直到畫面那邊說檔案都關了（recv 失敗是畫面結束了，不用再等）
                if wait && done_rx.recv().is_ok() {
                    let _ = stream.write_all(b"DONE\n");
                }
            });
        }
    });
    rx
}

struct Parsed {
    targets: Vec<Target>,
    wait: bool,
    /// `send` 請求的內容。
    send: Option<SendArgs>,
    stream: TcpStream,
}

/// 讀一個連線的請求；格式不對就 `None`。正確的話把連線交還：開檔的請求之後要先回 `OK`（`wait` 時再回 `DONE`），
/// `send` 要等處理完才回 `OK` 或錯誤。
fn read_request(stream: TcpStream) -> Option<Parsed> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    // 限制長度：不是我們的用戶端就不要一直讀下去
    std::io::Read::take(&mut reader, 4096)
        .read_line(&mut first)
        .ok()?;
    let first = first.trim_end();
    if first != format!("{MAGIC} {}", user_name())
        && first != format!("{MAGIC_SEND} {}", user_name())
    {
        return None;
    }
    let mut targets = Vec::new();
    let mut wait = false;
    let mut send: Option<SendArgs> = None;
    for _ in 0..2000 {
        let mut line = String::new();
        if std::io::Read::take(&mut reader, 32768)
            .read_line(&mut line)
            .ok()?
            == 0
        {
            return None; // 沒收到結束的空行就斷線
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            return Some(Parsed {
                targets,
                wait,
                send,
                stream,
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

    /// 找一個沒人用的埠（綁 0 讓系統挑，再放掉）。
    fn free_port() -> u16 {
        TcpListener::bind(address(0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn the_first_instance_is_primary_and_later_ones_forward_their_paths() {
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!("第一個應該是主角")
        };
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = woken.clone();
        let rx = serve(listener, move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        // 沒有路徑的啟動（開始功能表）：不轉交，自己開新視窗
        assert!(matches!(
            claim_at(port, &[], false, false),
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
            claim_at(port, &targets, false, false),
            Claim::Forwarded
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
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        assert!(forward(
            address(port),
            &[Target::plain("relative.txt")],
            false
        ));
        let got = rx.recv_timeout(Duration::from_secs(3)).unwrap().targets;
        assert!(
            got[0].path.is_absolute() && got[0].path.ends_with("relative.txt"),
            "{got:?}"
        );
    }

    #[test]
    fn strangers_and_other_users_are_ignored() {
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let send = |text: &str| {
            let mut s = TcpStream::connect(address(port)).unwrap();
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
        assert!(forward(
            address(port),
            &[Target::plain("/tmp/ok.txt")],
            false
        ));
        assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok());
    }

    #[test]
    fn a_port_taken_by_something_else_falls_back_to_a_normal_start() {
        // 佔住埠但不是 FEditor（接受連線卻不回應）：轉交失敗，重試之後照常啟動
        let blocker = TcpListener::bind(address(0)).unwrap();
        let port = blocker.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in blocker.incoming().flatten() {
                drop(s);
            }
        });
        assert!(matches!(
            claim_at(port, &[Target::plain("x.txt")], false, false),
            Claim::Standalone
        ));
    }

    #[test]
    fn a_waiting_client_returns_only_after_the_receiver_says_done() {
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            forward(address(port), &[Target::plain("/tmp/w.txt")], true)
        });
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!client.is_finished(), "檔案還沒關，不該回來");
        req.done.unwrap().send(()).unwrap();
        assert!(client.join().unwrap());
    }

    #[test]
    fn a_waiting_client_gives_up_waiting_when_the_receiver_goes_away() {
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            forward(address(port), &[Target::plain("/tmp/w.txt")], true)
        });
        drop(rx.recv_timeout(Duration::from_secs(3)).unwrap()); // 丟掉 done：不用等了
        assert!(client.join().unwrap());
    }

    #[test]
    fn send_carries_text_and_keys_and_returns_the_receivers_answer() {
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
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
        assert_eq!(send_at(port, &args), Ok(String::new()));
        let bad = SendArgs {
            terminal: Some("壞".into()),
            items: vec![SendItem::Key("Enter".into())],
            ..Default::default()
        };
        assert_eq!(send_at(port, &bad), Err("找不到終端機「壞」".to_owned()));
        app.join().unwrap();
        // 沒人在聽
        assert!(
            send_at(free_port(), &args)
                .unwrap_err()
                .contains("沒有在執行")
        );
    }

    #[test]
    fn escaping_round_trips_special_characters_and_long_text_is_split() {
        let text = "a\tb\\n\r\n中文\\";
        assert_eq!(unescape(&escape(text)), text);
        assert!(!escape(text).contains(['\n', '\r', '\t']));
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let long = "字".repeat(TEXT_CHUNK * 2 + 5);
        let sent = long.clone();
        let client = std::thread::spawn(move || {
            send_at(
                port,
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
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            send_at(
                port,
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
                port,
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
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            send_at(
                port,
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
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        let client = std::thread::spawn(move || {
            send_at(
                port,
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
    fn the_port_defaults_to_the_standard_port_unless_overridden() {
        // 只讀、不改環境變數，也不呼叫 set_port（測試是平行跑的，全域狀態會互相影響）：
        // 沒設時是預設，設了的測試環境就不比
        if std::env::var_os("FEDITOR_PORT").is_none() {
            assert_eq!(port(), DEFAULT_PORT);
        }
    }

    #[test]
    fn new_window_never_forwards() {
        let port = free_port();
        let Claim::Primary(listener) = claim_at(port, &[], false, false) else {
            panic!()
        };
        let rx = serve(listener, || {});
        assert!(matches!(
            claim_at(port, &[Target::plain("/tmp/n.txt")], false, true),
            Claim::Standalone
        ));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }
}
