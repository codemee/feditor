//! 區網訊息（階段 1 雛型，設計見 `docs/lan-messaging.md`）：讓另一台機器上的 `feditor terminal send|list|name --host …`
//! 把文字送進這台機器 FEditor 的終端機。
//!
//! 和本機 socket（`single_instance`）是兩條獨立的入口，產生同一種 [`Request`]：
//! - **預設關閉**：設定面板打開「允許區網訊息」才會監聽（TCP，預設埠 [`DEFAULT_PORT`]），只接受私有網段與本機的連線。
//! - **認證**：共用金鑰的挑戰回應。伺服器先送一次性的隨機數，用戶端回 `HMAC-SHA256(金鑰, 隨機數 + 請求全文)`，
//!   所以換了隨機數就不能重放，內容被改過也驗不過。
//! - **沒有加密**：內容在網路上是明文，只適合信任的區網（設定面板有警告）；階段 2 要換成加密的傳輸。
//! - **只放行安全的請求**：`send`（送文字與按鍵）、`list`、`name`。開檔、安裝、移除、開新終端機、`--from` 一律拒絕。
//! - **終端機要逐一允許**：沒有在分頁上勾選「允許區網傳入」的終端機，遠端看不到也送不進去（見 `TerminalPane::handle_remote_send`）。
//!
//! 協定（一行一筆文字，和本機相同；只有開頭不同）：
//! ```text
//! 伺服器 → CHALLENGE <32 個十六進位字元的隨機數>
//! 用戶端 → FEDITOR4 <HMAC 的十六進位>
//! 用戶端 → send⇥… / text⇥… / key⇥… / list / to⇥…（同本機的 send 系列）
//! 用戶端 → （空行，結束）
//! 伺服器 → OK / OK⇥資訊 / ERR⇥原因
//! ```

use crate::cli::SendArgs;
use crate::single_instance::{
    Body, Request, build_send_body, dispatch_send, parse_body, parse_reply,
};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// 預設的監聽埠。
pub const DEFAULT_PORT: u16 = 49800;

/// 用戶端與伺服器握手時的開頭。
const MAGIC_NET: &str = "FEDITOR4";

/// 同時處理的連線數上限：超過的直接關掉。
const MAX_CONNECTIONS: usize = 8;

/// 一個請求全文的大小上限（位元組）。
const MAX_BODY_BYTES: usize = 1 << 20;

/// 金鑰用的字元（Base32，沒有容易看錯的 0/1/8/9）與長度：20 個字元約 100 位元。
const SECRET_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ234567";
const SECRET_LEN: usize = 20;

/// 產生一把新的金鑰（20 個大寫英數字）。
pub fn generate_secret() -> String {
    let mut bytes = [0u8; SECRET_LEN];
    // 系統的亂數來源取不到時整個功能不能用（金鑰猜得到就沒有意義）
    getrandom::fill(&mut bytes).expect("取不到系統的亂數");
    bytes
        .iter()
        .map(|b| SECRET_ALPHABET[*b as usize % SECRET_ALPHABET.len()] as char)
        .collect()
}

/// 金鑰的顯示寫法：四個一組，用 `-` 隔開（`ABCDE-FGHJK-…`）。
pub fn format_secret(secret: &str) -> String {
    secret
        .as_bytes()
        .chunks(5)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// 使用者輸入的金鑰換成內部的寫法：去掉空白與 `-`、轉大寫。
pub fn normalize_secret(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_uppercase()
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("取不到系統的亂數");
    hex(&buf)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// 請求的認證碼：`HMAC-SHA256(金鑰, 隨機數 + "\n" + 請求全文)`。
fn mac_for(secret: &str, nonce: &str, body: &str) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .expect("HMAC 接受任何長度的金鑰");
    mac.update(nonce.as_bytes());
    mac.update(b"\n");
    mac.update(body.as_bytes());
    mac
}

/// 區網上能不能連進來：只接受私有網段、本機、連結本地位址，以及 `100.64.0.0/10`
/// （Tailscale 等 VPN 用的共享位址空間；電信業者的 CGNAT 也用它，但外部本來就連不進來）。
fn is_lan_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || (a == 100 && (b & 0xC0) == 64)
        }
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// 遠端能做的請求只有 `send`（文字與按鍵）、`list`、`name`：其餘一律拒絕（用允許清單，不是拒絕清單）。
fn check_remote(body: Body) -> Result<SendArgs, String> {
    const REFUSED: &str = "區網上只接受 terminal send、list、name";
    if !body.targets.is_empty() || body.wait || body.install.is_some() {
        return Err(REFUSED.to_owned());
    }
    let send = body.send.ok_or_else(|| REFUSED.to_owned())?;
    if send.new_terminal.is_some() {
        return Err("區網上不能開新終端機".to_owned());
    }
    if send.from_uid.is_some() {
        return Err("區網上不能用 --from（終端機編號只在各自的機器上有意義）".to_owned());
    }
    Ok(send)
}

/// 讀請求第一行之後的原始文字（含結尾的空行），不解析；行長、行數、總大小都有上限。
fn read_raw_body(reader: &mut impl BufRead) -> Option<String> {
    let mut raw = String::new();
    for _ in 0..2000 {
        let mut line = String::new();
        let n = std::io::Read::take(&mut *reader, 32768)
            .read_line(&mut line)
            .ok()?;
        if n == 0 || !line.ends_with('\n') {
            return None;
        }
        raw.push_str(&line);
        if raw.len() > MAX_BODY_BYTES {
            return None;
        }
        if line.trim_end_matches(['\r', '\n']).is_empty() {
            return Some(raw);
        }
    }
    None
}

/// 正在處理的連線數：用完（含提早 return）自動減一。
struct Slot(Arc<AtomicUsize>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn reply_err(stream: &mut TcpStream, message: &str) {
    let _ = stream.write_all(
        format!("ERR\t{}\n", crate::single_instance::escape(message)).as_bytes(),
    );
}

/// 處理一個區網連線：挑戰、驗證、檢查、交給畫面執行緒。
fn handle(
    mut stream: TcpStream,
    secret: &str,
    tx: &mpsc::Sender<Request>,
    notify: &(dyn Fn() + Send + Sync),
) {
    let Ok(peer) = stream.peer_addr() else {
        return;
    };
    if !is_lan_peer(peer.ip()) {
        return;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let nonce = random_hex(16);
    if stream
        .write_all(format!("CHALLENGE {nonce}\n").as_bytes())
        .is_err()
    {
        return;
    }
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let mut first = String::new();
    if std::io::Read::take(&mut reader, 256)
        .read_line(&mut first)
        .is_err()
    {
        return;
    }
    let Some(sent_mac) = first
        .trim_end()
        .strip_prefix(MAGIC_NET)
        .and_then(|rest| rest.strip_prefix(' '))
        .and_then(unhex)
    else {
        return;
    };
    let Some(raw) = read_raw_body(&mut reader) else {
        return;
    };
    // verify_slice 是定時比較；失敗時多等一下，讓猜金鑰的人沒辦法快速重試
    if mac_for(secret, &nonce, &raw).verify_slice(&sent_mac).is_err() {
        std::thread::sleep(Duration::from_secs(1));
        reply_err(&mut stream, "認證失敗（金鑰不對）");
        return;
    }
    let Some(body) = parse_body(&mut Cursor::new(raw)) else {
        reply_err(&mut stream, "請求的格式不對");
        return;
    };
    match check_remote(body) {
        Ok(args) => dispatch_send(args, Some(peer.ip().to_string()), tx, notify, &mut stream),
        Err(message) => reply_err(&mut stream, &message),
    }
}

/// 執行中的區網監聽：丟掉（`drop`）就會停下來。
pub struct NetServer {
    stop: Arc<AtomicBool>,
    port: u16,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl NetServer {
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for NetServer {
    /// 停下來並等監聽緒結束（最多 0.1 秒）：埠真的放掉了，馬上重新監聽同一個埠（換金鑰、改設定）才不會失敗。
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 開始監聽 `port`（所有網卡，連進來的位址再用 [`is_lan_peer`] 擋）。收到的請求丟進 `tx`，並呼叫 `notify` 喚醒畫面。
pub fn listen(
    port: u16,
    secret: String,
    tx: mpsc::Sender<Request>,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> Result<NetServer, String> {
    let listener = TcpListener::bind(("0.0.0.0", port))
        .map_err(|e| format!("無法在埠 {port} 監聽：{e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| e.to_string())?;
    // port 是 0 時由系統挑一個（測試用），所以要問實際綁到哪個埠
    let port = listener.local_addr().map_or(port, |a| a.port());
    let stop = Arc::new(AtomicBool::new(false));
    let active = Arc::new(AtomicUsize::new(0));
    let (stop_flag, secret) = (stop.clone(), Arc::new(secret));
    let thread = std::thread::spawn(move || {
        while !stop_flag.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                        active.fetch_sub(1, Ordering::SeqCst);
                        continue; // 滿了：直接關掉這個連線
                    }
                    let slot = Slot(active.clone());
                    let (secret, tx, notify) = (secret.clone(), tx.clone(), notify.clone());
                    std::thread::spawn(move || {
                        let _slot = slot;
                        handle(stream, &secret, &tx, &*notify);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    });
    Ok(NetServer {
        stop,
        port,
        thread: Some(thread),
    })
}

/// 把 `host`（`位址` 或 `位址:埠`）解析成要連的位址。
fn resolve(host: &str) -> Result<Vec<std::net::SocketAddr>, String> {
    let with_port = if host.contains(':') && !host.starts_with('[') && host.matches(':').count() == 1
        || host.starts_with('[') && host.contains("]:")
    {
        host.to_owned()
    } else {
        format!("{host}:{DEFAULT_PORT}")
    };
    with_port
        .to_socket_addrs()
        .map(|a| a.collect())
        .map_err(|e| format!("找不到 {host}：{e}"))
}

/// `feditor terminal send|list|name --host 位址 --secret 金鑰`：把請求送到區網上另一台機器的 FEditor。
/// 成功時的回傳同本機（開新終端機不支援，所以是 `list` 的清單、`name` 的名稱，或空字串）。
pub fn send_remote(host: &str, secret: &str, args: &SendArgs) -> Result<String, String> {
    if args.new_terminal.is_some() {
        return Err("區網上不能開新終端機".to_owned());
    }
    if args.from_uid.is_some() {
        return Err("區網上不能用 --from".to_owned());
    }
    let secret = normalize_secret(secret);
    if secret.is_empty() {
        return Err("要用 --secret 給金鑰（對方設定面板「區網訊息」裡顯示的那一串）".to_owned());
    }
    let addrs = resolve(host)?;
    let mut last = String::new();
    let mut stream = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    let mut stream = stream.ok_or_else(|| {
        format!("連不上 {host}（{last}）。對方有開「允許區網訊息」嗎？防火牆有放行嗎？")
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut challenge = String::new();
    let read = std::io::Read::take(&mut reader, 128)
        .read_line(&mut challenge)
        .map_err(|_| "對方沒有回應".to_owned())?;
    if read == 0 {
        // 連得上、卻什麼都沒說就關了：對方不是區網模式的 FEditor，或這台的位址不在它接受的來源網段
        return Err(format!(
            "{host} 一連上就關掉了連線。可能是：對方的 FEditor 版本太舊（沒有區網功能）、\
             這台的位址不在對方接受的來源網段（私有網段、100.64.0.0/10、本機），或連線數已滿"
        ));
    }
    let nonce = challenge
        .trim_end()
        .strip_prefix("CHALLENGE ")
        .filter(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("對方不是區網模式的 FEditor（或版本太舊）")?;
    let body = build_send_body(args);
    let mac = hex(&mac_for(&secret, nonce, &body).finalize().into_bytes());
    stream
        .write_all(format!("{MAGIC_NET} {mac}\n{body}").as_bytes())
        .map_err(|e| format!("送出失敗：{e}"))?;
    let mut reply = String::new();
    reader
        .read_line(&mut reply)
        .map_err(|_| "對方沒有回應".to_owned())?;
    parse_reply(&reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{SendItem, SendArgs};

    /// RFC 4231 的測試向量 2：金鑰 "Jefe"、資料 "what do ya want for nothing?"。
    #[test]
    fn hmac_sha256_matches_the_rfc_4231_vector() {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(b"Jefe").unwrap();
        mac.update(b"what do ya want for nothing?");
        assert_eq!(
            hex(&mac.finalize().into_bytes()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn secrets_are_random_and_typing_them_with_dashes_and_lowercase_still_matches() {
        let a = generate_secret();
        assert_eq!(a.len(), SECRET_LEN);
        assert!(a.bytes().all(|b| SECRET_ALPHABET.contains(&b)));
        assert_ne!(a, generate_secret());
        let shown = format_secret(&a);
        assert_eq!(shown.matches('-').count(), 3);
        assert_eq!(normalize_secret(&shown.to_lowercase()), a);
        assert_eq!(normalize_secret(&format!(" {shown} ")), a);
    }

    #[test]
    fn hex_round_trips_and_rejects_garbage() {
        assert_eq!(unhex(&hex(&[0, 1, 254, 255])), Some(vec![0, 1, 254, 255]));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
        assert_eq!(unhex("é9"), None);
    }

    #[test]
    fn only_private_and_local_peers_may_connect() {
        for ok in [
            "127.0.0.1", "10.1.2.3", "172.16.0.5", "192.168.1.20", "169.254.3.4", "::1",
            "100.64.0.1", "100.101.26.11", "100.127.255.254", // Tailscale 等 100.64.0.0/10
        ] {
            assert!(is_lan_peer(ok.parse().unwrap()), "{ok}");
        }
        for bad in ["8.8.8.8", "172.32.0.1", "203.0.113.9", "2001:db8::1", "100.63.255.255", "100.128.0.1"] {
            assert!(!is_lan_peer(bad.parse().unwrap()), "{bad}");
        }
    }

    #[test]
    fn addresses_get_the_default_port_unless_given_one() {
        assert_eq!(resolve("127.0.0.1").unwrap()[0].port(), DEFAULT_PORT);
        assert_eq!(resolve("127.0.0.1:5000").unwrap()[0].port(), 5000);
    }

    /// 起一個真的監聽，讓測試扮演另一台機器；回傳 (伺服器, 收到的請求, 埠)。
    fn serve_for_test(secret: &str) -> (NetServer, mpsc::Receiver<Request>, u16) {
        // 埠 0：系統挑一個沒人用的，平行跑的測試之間不會搶到同一個埠
        let (tx, rx) = mpsc::channel();
        let server = listen(0, secret.to_owned(), tx, Arc::new(|| {})).unwrap();
        let port = server.port();
        (server, rx, port)
    }

    /// 扮演畫面執行緒：處理一個 send 請求，回覆 `answer`。
    fn answer_once(
        rx: mpsc::Receiver<Request>,
        answer: Result<String, String>,
    ) -> std::thread::JoinHandle<crate::single_instance::SendRequest> {
        std::thread::spawn(move || {
            let mut req = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let send = req.send.take().unwrap();
            let _ = send.reply.send(answer);
            send
        })
    }

    fn text_args(terminal: &str, text: &str) -> SendArgs {
        SendArgs {
            terminal: Some(terminal.to_owned()),
            items: vec![SendItem::Text(text.to_owned()), SendItem::Key("Enter".to_owned())],
            ..Default::default()
        }
    }

    #[test]
    fn a_correct_secret_delivers_text_and_marks_the_request_as_remote() {
        let (_server, rx, port) = serve_for_test("ABCDE23456FGHJK23456");
        let handler = answer_once(rx, Ok(String::new()));
        let result = send_remote(
            &format!("127.0.0.1:{port}"),
            "abcde-23456-fghjk-23456",
            &text_args("審查", "你好"),
        );
        assert_eq!(result, Ok(String::new()));
        let got = handler.join().unwrap();
        assert_eq!(got.terminal.as_deref(), Some("審查"));
        assert_eq!(got.remote.as_deref(), Some("127.0.0.1"), "要標出來源");
        assert!(matches!(&got.items[0], SendItem::Text(t) if t == "你好"));
        assert!(matches!(&got.items[1], SendItem::Key(k) if k == "Enter"));
    }

    #[test]
    fn list_and_name_replies_come_back() {
        let (_server, rx, port) = serve_for_test("ABCDE23456FGHJK23456");
        let handler = answer_once(rx, Ok("#3\t審查\t/tmp".to_owned()));
        let args = SendArgs { list: true, ..Default::default() };
        assert_eq!(
            send_remote(&format!("127.0.0.1:{port}"), "ABCDE23456FGHJK23456", &args),
            Ok("#3\t審查\t/tmp".to_owned())
        );
        assert!(handler.join().unwrap().list);
    }

    #[test]
    fn a_wrong_secret_is_refused_and_nothing_reaches_the_ui() {
        let (_server, rx, port) = serve_for_test("ABCDE23456FGHJK23456");
        let result = send_remote(
            &format!("127.0.0.1:{port}"),
            "ZZZZZ23456FGHJK23456",
            &text_args("審查", "x"),
        );
        assert!(result.unwrap_err().contains("認證失敗"));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "不能進畫面");
    }

    /// 自己照協定連：用同一個隨機數重放、或改了內容，都驗不過。
    fn raw_attempt(port: u16, mutate: impl FnOnce(&str, &str, &str) -> (String, String)) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut challenge = String::new();
        reader.read_line(&mut challenge).unwrap();
        let nonce = challenge.trim_end().strip_prefix("CHALLENGE ").unwrap().to_owned();
        let body = build_send_body(&text_args("審查", "原本的"));
        let mac = hex(&mac_for("ABCDE23456FGHJK23456", &nonce, &body).finalize().into_bytes());
        let (mac, body) = mutate(&nonce, &mac, &body);
        stream.write_all(format!("{MAGIC_NET} {mac}\n{body}").as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = reader.read_line(&mut reply);
        reply
    }

    #[test]
    fn a_tampered_body_or_a_replayed_mac_fails() {
        let (_server, rx, port) = serve_for_test("ABCDE23456FGHJK23456");
        // 內容被改過
        let reply = raw_attempt(port, |_, mac, body| (mac.to_owned(), body.replace("原本的", "被改的")));
        assert!(reply.starts_with("ERR"), "{reply}");
        // 拿別的連線算出來的認證碼（隨機數不同）
        let reply = raw_attempt(port, |_, _, body| ("00".repeat(32), body.to_owned()));
        assert!(reply.starts_with("ERR"), "{reply}");
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn refused_requests_never_reach_the_ui() {
        let (_server, rx, port) = serve_for_test("ABCDE23456FGHJK23456");
        let secret = "ABCDE23456FGHJK23456";
        let addr = format!("127.0.0.1:{port}");
        // 用戶端自己就擋的
        let new = SendArgs {
            new_terminal: Some(crate::cli::NewTerminal::default()),
            ..text_args("x", "y")
        };
        assert!(send_remote(&addr, secret, &new).unwrap_err().contains("新終端機"));
        let from = SendArgs { from_uid: Some(3), ..text_args("x", "y") };
        assert!(send_remote(&addr, secret, &from).unwrap_err().contains("--from"));
        // 繞過用戶端、直接照協定送：伺服器也要擋（認證是對的，內容不被允許）
        for forbidden in [
            "open\t0\t0\t/etc/passwd\n\n".to_owned(),
            "install\tmacro\tx\nbody\tevil\n\n".to_owned(),
            "uninstall\tmacro\tx\n\n".to_owned(),
            "wait\nopen\t0\t0\t/x\n\n".to_owned(),
            "send\tx\nnew\t\t\t/tmp\ntext\ta\n\n".to_owned(),
            "send\tx\nfrom\t3\ntext\ta\n\n".to_owned(),
        ] {
            let reply = raw_attempt(port, |nonce, _, _| {
                let mac = hex(&mac_for(secret, nonce, &forbidden).finalize().into_bytes());
                (mac, forbidden.clone())
            });
            assert!(reply.starts_with("ERR"), "{forbidden:?} → {reply}");
        }
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "一個都不能進畫面");
    }

    #[test]
    fn nothing_is_listening_after_the_server_is_dropped() {
        let (server, _rx, port) = serve_for_test("ABCDE23456FGHJK23456");
        drop(server);
        let result = send_remote(
            &format!("127.0.0.1:{port}"),
            "ABCDE23456FGHJK23456",
            &text_args("x", "y"),
        );
        assert!(result.unwrap_err().contains("連不上"));
    }

    #[test]
    fn a_server_that_closes_at_once_is_explained_not_called_an_old_version_only() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _ = listener.accept(); // 接受後直接丟掉：像是來源網段被擋
        });
        let err = send_remote(
            &format!("127.0.0.1:{port}"),
            "ABCDE23456FGHJK23456",
            &text_args("x", "y"),
        )
        .unwrap_err();
        assert!(err.contains("一連上就關掉") && err.contains("來源網段"), "{err}");
    }

    #[test]
    fn a_missing_secret_is_explained() {
        let err = send_remote("127.0.0.1:1", "  ", &text_args("x", "y")).unwrap_err();
        assert!(err.contains("--secret"), "{err}");
    }
}
