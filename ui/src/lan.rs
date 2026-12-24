//! 區網訊息（階段 1 雛型 + 配對，設計見 `docs/lan-messaging.md`）：讓另一台機器上的
//! `feditor terminal send|list|name --host 位址` 把文字送進這台機器 FEditor 的終端機。
//!
//! 和本機 socket（`single_instance`）是兩條獨立的入口，產生同一種 [`Request`]：
//! - **預設關閉**：設定面板打開「允許區網訊息」才會監聽（TCP，預設埠 [`DEFAULT_PORT`]），只接受私有網段、
//!   `100.64.0.0/10`（Tailscale）與本機的連線。
//! - **沒有配對就不能送**：每一對機器配對時產生一把只屬於它們的金鑰（[`pair`]），存在通訊錄（`lan_machines.rs`）。
//!   送的時候連上去，對方在握手裡報上自己的**識別碼**，寄件端用識別碼查出金鑰；對方查不到寄件端的識別碼
//!   （沒配對、或被移除了）就拒絕。**不記位址**，位址每次用 `--host` 指定。
//! - **認證**：挑戰回應。伺服器先送一次性的隨機數，用戶端回 `HMAC-SHA256(金鑰, 隨機數 + 請求全文)`，
//!   所以換了隨機數就不能重放，內容被改過也驗不過。
//! - **沒有加密**：內容在網路上是明文，只適合信任的網路（Tailscale 本身是加密的）。
//! - **只放行安全的請求**：`send`（送文字與按鍵）、`list`、`name`。開檔、安裝、移除、開新終端機一律拒絕。
//!   `--from` 可以用：寄件端的終端機編號只當成來源標示的一部分（`機器@位址 #編號`），接收端不會拿它去查自己的終端機；
//!   沒用 `--from` 的訊息和本機互傳一樣，原樣送進去、不加前綴。
//! - **能送進這台所有的終端機**：總開關開著，就是使用者允許了；沒有逐終端機的開關。
//!
//! 協定（一行一筆文字，和本機相同；只有握手不同）：
//! ```text
//! 伺服器 → CHALLENGE <32 個十六進位字元的隨機數> <伺服器的識別碼>
//! 用戶端 → FEDITOR4 <用戶端的識別碼> <HMAC 的十六進位>
//! 用戶端 → send⇥… / text⇥… / key⇥… / list / to⇥… / port⇥…（同本機的 send 系列）
//! 用戶端 → （空行，結束）
//! 伺服器 → OK / OK⇥資訊 / ERR⇥原因
//! ```
//! 配對（`PAIR`，不送任何內容）：
//! ```text
//! 伺服器 → CHALLENGE <隨機數> <伺服器的識別碼>
//! 用戶端 → PAIR <用戶端識別碼> <用戶端名稱的十六進位> <HMAC(配對碼, 隨機數, "pair", 識別碼, 名稱)>
//! 伺服器 → OK⇥<伺服器識別碼> <伺服器名稱的十六進位> <新金鑰 XOR 由配對碼推導的密流> <HMAC(配對碼, …)>
//! ```
//! 配對碼是接收端按「新增配對」才產生的一次性密碼（20 個英數字、5 分鐘、最多 5 次嘗試、用過一次就作廢），
//! 新金鑰用它推導出的密流遮住再傳，所以旁人在網路上偷看不到金鑰（沒有配對碼就解不開，也偽造不了回覆）。

use crate::cli::SendArgs;
use crate::lan_machines::{self, Book, Machine};
use crate::single_instance::{
    Body, Request, build_send_body, dispatch_send, parse_body, parse_reply,
};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// 預設的監聽埠。
pub const DEFAULT_PORT: u16 = 49800;

/// 用戶端與伺服器握手時的開頭。
const MAGIC_NET: &str = "FEDITOR4";
const MAGIC_PAIR: &str = "PAIR";

/// 同時處理的連線數上限：超過的直接關掉。
const MAX_CONNECTIONS: usize = 8;

/// 一個請求全文的大小上限（位元組）。
const MAX_BODY_BYTES: usize = 1 << 20;

/// 配對碼有效多久、最多試幾次。
pub const PAIR_VALID: Duration = Duration::from_secs(5 * 60);
const PAIR_MAX_ATTEMPTS: u8 = 5;

/// 金鑰與配對碼用的字元（Base32，沒有容易看錯的 0/1/8/9）與長度：20 個字元約 100 位元。
const SECRET_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ234567";
const SECRET_LEN: usize = 20;

/// 產生一把新的金鑰或配對碼（20 個大寫英數字）。
pub fn generate_secret() -> String {
    let mut bytes = [0u8; SECRET_LEN];
    // 系統的亂數來源取不到時整個功能不能用（猜得到就沒有意義）
    getrandom::fill(&mut bytes).expect("取不到系統的亂數");
    bytes
        .iter()
        .map(|b| SECRET_ALPHABET[*b as usize % SECRET_ALPHABET.len()] as char)
        .collect()
}

/// 顯示的寫法：五個一組，用 `-` 隔開（`ABCDE-FGHJK-…`）。
pub fn format_secret(secret: &str) -> String {
    secret
        .as_bytes()
        .chunks(5)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// 使用者輸入的配對碼換成內部的寫法：去掉空白與 `-`、轉大寫。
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

/// `HMAC-SHA256(key, 各部分)`：每個部分後面加一個分隔字元（0x1f），所以「ab」＋「c」和「a」＋「bc」算出來不同。
fn mac_of(key: &str, parts: &[&str]) -> Hmac<Sha256> {
    let mut mac =
        <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_bytes()).expect("HMAC 接受任何長度的金鑰");
    for part in parts {
        mac.update(part.as_bytes());
        mac.update(&[0x1f]);
    }
    mac
}

/// 配對時遮住新金鑰用的密流（和金鑰同長）：`HMAC(配對碼, 隨機數, "k", 用戶端識別碼)` 的前幾個位元組。
fn keystream(code: &str, nonce: &str, client_id: &str) -> Vec<u8> {
    mac_of(code, &[nonce, "k", client_id]).finalize().into_bytes()[..SECRET_LEN].to_vec()
}

fn xor(data: &[u8], key: &[u8]) -> Vec<u8> {
    data.iter().zip(key).map(|(a, b)| a ^ b).collect()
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

/// 接收端按「新增配對」產生的一次性配對碼。
pub struct Offer {
    code: String,
    expires: Instant,
    attempts: u8,
}

impl Offer {
    pub fn new() -> Self {
        Self::with_validity(PAIR_VALID)
    }

    fn with_validity(valid: Duration) -> Self {
        Self {
            code: generate_secret(),
            expires: Instant::now() + valid,
            attempts: 0,
        }
    }

    /// 配對碼（內部寫法）。
    pub fn code(&self) -> &str {
        &self.code
    }

    /// 還剩多久（過期了是 0）。
    pub fn remaining(&self) -> Duration {
        self.expires.saturating_duration_since(Instant::now())
    }
}

impl Default for Offer {
    fn default() -> Self {
        Self::new()
    }
}

/// 伺服器和畫面共用的狀態。
pub struct ServerState {
    /// 進行中的配對（`None` 就是沒有人在配對，`PAIR` 一律拒絕）。
    pub offer: Mutex<Option<Offer>>,
    /// 這台的名稱：配對時告訴對方。
    pub name: Mutex<String>,
    /// 配對成功、通訊錄被改過：畫面看到這個旗標就重讀通訊錄（`swap(false)`）。
    pub changed: AtomicBool,
    /// 通訊錄的位置。
    pub book_path: PathBuf,
}

impl ServerState {
    pub fn new(book_path: PathBuf, name: String) -> Arc<Self> {
        Arc::new(Self {
            offer: Mutex::new(None),
            name: Mutex::new(name),
            changed: AtomicBool::new(false),
            book_path,
        })
    }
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

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// 來源前綴上的寄件端標示：`機器名@位址`，寄件端接收訊息的埠不是預設埠時再加 `:埠`（IPv6 位址要加方括號）；
/// 只有寄件端用了 `--from` 才會拿來當前綴（再接上它的終端機編號，見 `TerminalPane::handle_remote_send`）。
fn sender_label(name: &str, ip: IpAddr, reply_port: Option<u16>) -> String {
    let host = match ip {
        IpAddr::V6(_) if reply_port.is_some_and(|p| p != DEFAULT_PORT) => format!("[{ip}]"),
        _ => ip.to_string(),
    };
    match reply_port {
        Some(port) if port != DEFAULT_PORT => format!("{name}@{host}:{port}"),
        _ => format!("{name}@{host}"),
    }
}

/// 伺服器：處理一個配對要求（第一行 `PAIR …` 已經讀進來）。
fn handle_pair(
    stream: &mut TcpStream,
    state: &ServerState,
    notify: &(dyn Fn() + Send + Sync),
    nonce: &str,
    self_id: &str,
    line: &str,
    peer: IpAddr,
) {
    let _ = peer;
    let fields: Vec<&str> = line.split(' ').collect();
    let [_, client_id, name_hex, mac_hex] = fields.as_slice() else {
        reply_err(stream, "配對要求的格式不對");
        return;
    };
    let (Some(sent_mac), Some(name)) = (
        unhex(mac_hex),
        unhex(name_hex)
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|n| lan_machines::clean_name(&n).ok()),
    ) else {
        reply_err(stream, "配對要求的格式不對");
        return;
    };
    let client_id_ok = !client_id.is_empty()
        && client_id.len() <= 64
        && client_id.bytes().all(|b| b.is_ascii_alphanumeric());
    if !client_id_ok {
        reply_err(stream, "配對要求的格式不對");
        return;
    }
    // 配對碼：沒有、過期了、嘗試太多次都拒絕（先算一次嘗試，再比對）
    let code = {
        let mut guard = state.offer.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_mut() {
            Some(offer) if offer.remaining() > Duration::ZERO && offer.attempts < PAIR_MAX_ATTEMPTS => {
                offer.attempts += 1;
                offer.code.clone()
            }
            Some(offer) if offer.remaining() == Duration::ZERO => {
                *guard = None;
                drop(guard);
                reply_err(stream, "配對碼過期了，請對方重新按「新增配對」");
                return;
            }
            Some(_) => {
                *guard = None;
                drop(guard);
                reply_err(stream, "配對碼試太多次了，已經作廢，請對方重新按「新增配對」");
                return;
            }
            None => {
                drop(guard);
                reply_err(stream, "這台沒有在配對（請對方先按「新增配對」）");
                return;
            }
        }
    };
    let expected = mac_of(&code, &[nonce, "pair", client_id, name_hex]);
    if expected.verify_slice(&sent_mac).is_err() {
        std::thread::sleep(Duration::from_secs(1));
        reply_err(stream, "配對碼不對");
        return;
    }
    // 配對碼用過一次就作廢
    *state.offer.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let secret = generate_secret();
    let mut book = Book::load_from(&state.book_path);
    let name = book.free_name(&name, client_id);
    book.upsert(Machine {
        id: (*client_id).to_owned(),
        name,
        secret: secret.clone(),
        paired_at: now_secs(),
    });
    if let Err(e) = book.save_to(&state.book_path) {
        reply_err(stream, &format!("這台無法儲存配對：{e}"));
        return;
    }
    state.changed.store(true, Ordering::SeqCst);
    notify();
    let own_name = state.name.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let name_hex = hex(own_name.as_bytes());
    let enc = hex(&xor(secret.as_bytes(), &keystream(&code, nonce, client_id)));
    let rmac = hex(&mac_of(&code, &[nonce, "r", client_id, self_id, &name_hex, &enc])
        .finalize()
        .into_bytes());
    let info = format!("{self_id} {name_hex} {enc} {rmac}");
    let _ = stream.write_all(format!("OK\t{info}\n").as_bytes());
}

/// 處理一個區網連線：挑戰、驗證、檢查、交給畫面執行緒。
fn handle(
    mut stream: TcpStream,
    state: &ServerState,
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
    let book = Book::load_from(&state.book_path);
    let nonce = random_hex(16);
    if stream
        .write_all(format!("CHALLENGE {nonce} {}\n", book.self_id).as_bytes())
        .is_err()
    {
        return;
    }
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let mut first = String::new();
    if std::io::Read::take(&mut reader, 512)
        .read_line(&mut first)
        .is_err()
    {
        return;
    }
    let first = first.trim_end().to_owned();
    if first.starts_with(&format!("{MAGIC_PAIR} ")) {
        handle_pair(&mut stream, state, notify, &nonce, &book.self_id, &first, peer.ip());
        return;
    }
    let fields: Vec<&str> = first.split(' ').collect();
    let [magic, client_id, mac_hex] = fields.as_slice() else {
        return;
    };
    let (true, Some(sent_mac)) = (*magic == MAGIC_NET, unhex(mac_hex)) else {
        return;
    };
    let Some(raw) = read_raw_body(&mut reader) else {
        return;
    };
    // 沒配對過的識別碼：金鑰不存在，沒辦法驗證，直接拒絕（多等一下，不讓人快速試探有哪些識別碼）
    let Some(machine) = book.find_by_id(client_id) else {
        std::thread::sleep(Duration::from_secs(1));
        reply_err(&mut stream, "沒有配對");
        return;
    };
    // verify_slice 是定時比較；失敗時多等一下，讓猜金鑰的人沒辦法快速重試
    if mac_of(&machine.secret, &[&nonce, &raw])
        .verify_slice(&sent_mac)
        .is_err()
    {
        std::thread::sleep(Duration::from_secs(1));
        reply_err(&mut stream, "認證失敗（金鑰不對，可能要重新配對）");
        return;
    }
    let Some(body) = parse_body(&mut Cursor::new(raw)) else {
        reply_err(&mut stream, "請求的格式不對");
        return;
    };
    match check_remote(body) {
        Ok(args) => {
            // `from_uid` 是寄件端那台的終端機編號：只用來組前綴；遠端的請求走專用的路
            //（`handle_remote_send`），不會拿它去查接收端自己的終端機
            let label = sender_label(&machine.name, peer.ip(), args.reply_port);
            dispatch_send(args, Some(label), tx, notify, &mut stream);
        }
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
    /// 停下來並等監聽緒結束（最多 0.1 秒）：埠真的放掉了，馬上重新監聽同一個埠（改埠）才不會失敗。
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// [`listen`] 失敗的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenError {
    /// 埠已經被別的程式（常常是同一台機器上的另一個 FEditor 視窗）佔用。
    pub in_use: bool,
    /// 給使用者看的訊息。
    pub message: String,
}

impl std::fmt::Display for ListenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// 開始監聽 `port`（所有網卡，連進來的位址再用 [`is_lan_peer`] 擋）。收到的請求丟進 `tx`，並呼叫 `notify` 喚醒畫面。
pub fn listen(
    port: u16,
    state: Arc<ServerState>,
    tx: mpsc::Sender<Request>,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> Result<NetServer, ListenError> {
    let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|e| ListenError {
        in_use: e.kind() == std::io::ErrorKind::AddrInUse,
        message: format!("無法在埠 {port} 監聽：{e}"),
    })?;
    listener.set_nonblocking(true).map_err(|e| ListenError {
        in_use: false,
        message: e.to_string(),
    })?;
    // port 是 0 時由系統挑一個（測試用），所以要問實際綁到哪個埠
    let port = listener.local_addr().map_or(port, |a| a.port());
    let stop = Arc::new(AtomicBool::new(false));
    let active = Arc::new(AtomicUsize::new(0));
    let stop_flag = stop.clone();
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
                    let (state, tx, notify) = (state.clone(), tx.clone(), notify.clone());
                    std::thread::spawn(move || {
                        let _slot = slot;
                        handle(stream, &state, &tx, &*notify);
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

/// 連到 `host`；回傳連線、讀取用的 reader，以及伺服器在 `CHALLENGE` 裡送來的隨機數與識別碼。
fn connect_and_challenge(host: &str) -> Result<(TcpStream, BufReader<TcpStream>, String, String), String> {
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
    let stream = stream.ok_or_else(|| {
        format!("連不上 {host}（{last}）。對方有開「允許區網訊息」嗎？防火牆有放行嗎？")
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut challenge = String::new();
    let read = std::io::Read::take(&mut reader, 256)
        .read_line(&mut challenge)
        .map_err(|_| "對方沒有回應".to_owned())?;
    if read == 0 {
        // 連得上、卻什麼都沒說就關了：對方不是區網模式的 FEditor，或這台的位址不在它接受的來源網段
        return Err(format!(
            "{host} 一連上就關掉了連線。可能是：對方的 FEditor 版本太舊（沒有區網功能）、\
             這台的位址不在對方接受的來源網段（私有網段、100.64.0.0/10、本機），或連線數已滿"
        ));
    }
    let line = challenge.trim_end();
    let mut parts = line.split(' ');
    let (Some("CHALLENGE"), Some(nonce), Some(server_id), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("對方不是區網模式的 FEditor（或版本太舊）".to_owned());
    };
    if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("對方不是區網模式的 FEditor（或版本太舊）".to_owned());
    }
    Ok((stream, reader, nonce.to_owned(), server_id.to_owned()))
}

/// `feditor terminal send|list|name --host 位址`：把請求送到區網上另一台機器的 FEditor。
/// 要先配對過：連上去後用對方的識別碼查金鑰，查不到就在送出任何內容之前中止。
/// 成功時的回傳同本機（開新終端機不支援，所以是 `list` 的清單、`name` 的名稱，或空字串）。
/// `reply_port` 是這台接收訊息的埠（這台自己開著「允許區網訊息」才有），讓對方在來源前綴上標出回覆的位置。
pub fn send_remote(host: &str, args: &SendArgs, reply_port: Option<u16>) -> Result<String, String> {
    let (book, _) = lan_machines::load_with_identity()?;
    send_remote_with(&book, host, args, reply_port)
}

fn send_remote_with(
    book: &Book,
    host: &str,
    args: &SendArgs,
    reply_port: Option<u16>,
) -> Result<String, String> {
    if args.new_terminal.is_some() {
        return Err("區網上不能開新終端機".to_owned());
    }
    let (mut stream, mut reader, nonce, server_id) = connect_and_challenge(host)?;
    let machine = book.find_by_id(&server_id).ok_or_else(|| {
        format!(
            "這台沒有和 {host} 配對過（它的識別碼是 {server_id}）。先在對方的設定面板「區網」頁按「新增配對」，\
             再執行 feditor pair {host} --code 配對碼"
        )
    })?;
    let mut args = args.clone();
    args.reply_port = reply_port;
    let body = build_send_body(&args);
    let mac = hex(&mac_of(&machine.secret, &[&nonce, &body]).finalize().into_bytes());
    stream
        .write_all(format!("{MAGIC_NET} {} {mac}\n{body}", book.self_id).as_bytes())
        .map_err(|e| format!("送出失敗：{e}"))?;
    let mut reply = String::new();
    reader
        .read_line(&mut reply)
        .map_err(|_| "對方沒有回應".to_owned())?;
    match parse_reply(&reply) {
        Err(e) if e == "沒有配對" => Err(format!(
            "對方沒有和這台配對（可能被移除了）。重新配對：先在對方按「新增配對」，再執行 feditor pair {host} --code 配對碼"
        )),
        other => other,
    }
}

/// `feditor pair 位址 --code 配對碼 [--name 別名]`：和對方配對，成功回傳新加進通訊錄的機器。
/// `my_name` 是這台的名稱（告訴對方）；`alias` 是這台替對方取的名稱（沒給就用對方報上的名稱）。
pub fn pair(host: &str, code: &str, alias: Option<&str>, my_name: &str) -> Result<Machine, String> {
    let (book, path) = lan_machines::load_with_identity()?;
    pair_with(book, &path, host, code, alias, my_name)
}

fn pair_with(
    mut book: Book,
    path: &Path,
    host: &str,
    code: &str,
    alias: Option<&str>,
    my_name: &str,
) -> Result<Machine, String> {
    let code = normalize_secret(code);
    if code.len() != SECRET_LEN {
        return Err("配對碼要 20 個英數字（對方設定面板「區網」頁顯示的那一串）".to_owned());
    }
    let alias = match alias {
        Some(a) => Some(lan_machines::clean_name(a)?),
        None => None,
    };
    let my_name = if my_name.trim().is_empty() { "feditor" } else { my_name.trim() };
    let (mut stream, mut reader, nonce, server_id) = connect_and_challenge(host)?;
    let name_hex = hex(my_name.as_bytes());
    let mac = hex(&mac_of(&code, &[&nonce, "pair", &book.self_id, &name_hex])
        .finalize()
        .into_bytes());
    stream
        .write_all(format!("{MAGIC_PAIR} {} {name_hex} {mac}\n", book.self_id).as_bytes())
        .map_err(|e| format!("送出失敗：{e}"))?;
    let mut reply = String::new();
    reader
        .read_line(&mut reply)
        .map_err(|_| "對方沒有回應".to_owned())?;
    let info = parse_reply(&reply)?;
    let fields: Vec<&str> = info.split(' ').collect();
    let [their_id, their_name_hex, enc_hex, rmac_hex] = fields.as_slice() else {
        return Err("對方的回覆格式不對".to_owned());
    };
    // 先確認回覆是知道配對碼的人送的（防偽造），才去解金鑰
    let rmac = unhex(rmac_hex).ok_or("對方的回覆格式不對")?;
    mac_of(&code, &[&nonce, "r", &book.self_id, &server_id, their_name_hex, enc_hex])
        .verify_slice(&rmac)
        .map_err(|_| "對方的回覆驗證失敗（配對碼不對，或對方不是你要配對的那台）".to_owned())?;
    if *their_id != server_id {
        return Err("對方的回覆和握手報上的識別碼不一致".to_owned());
    }
    let enc = unhex(enc_hex).filter(|b| b.len() == SECRET_LEN).ok_or("對方的回覆格式不對")?;
    let secret = String::from_utf8(xor(&enc, &keystream(&code, &nonce, &book.self_id)))
        .map_err(|_| "對方的回覆格式不對".to_owned())?;
    let their_name = unhex(their_name_hex)
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|n| lan_machines::clean_name(&n).ok())
        .unwrap_or_else(|| "machine".to_owned());
    let name = book.free_name(alias.as_deref().unwrap_or(&their_name), &server_id);
    let machine = Machine {
        id: server_id,
        name,
        secret,
        paired_at: now_secs(),
    };
    book.upsert(machine.clone());
    book.save_to(path)?;
    Ok(machine)
}

/// 配對的反方向：`feditor pair` 在 FEditor 視窗裡的版本也用這個（背景執行緒呼叫）。
pub fn pair_in_background(
    host: String,
    code: String,
    alias: Option<String>,
    my_name: String,
    done: impl FnOnce(Result<Machine, String>) + Send + 'static,
) {
    std::thread::spawn(move || done(pair(&host, &code, alias.as_deref(), &my_name)));
}

/// `tailscale ip -4` 的輸出 → 第一行的 IPv4 位址（不是位址就是 `None`）。
fn parse_tailscale_ip(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    line.parse::<std::net::Ipv4Addr>().ok().map(|ip| ip.to_string())
}

/// 對外連線時這台用的 IPv4 位址：對一個外部位址「連」一個 UDP socket 再問本機位址（不會真的送出任何封包）。
fn primary_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip.to_string()),
        _ => None,
    }
}

/// Tailscale 的 IPv4 位址（有裝 Tailscale 才有）：執行 `tailscale ip -4`，最多等 1.5 秒。
fn tailscale_ip() -> Option<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut cmd = std::process::Command::new("tailscale");
        cmd.args(["ip", "-4"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW：不要閃出黑色視窗（或變成預設終端機的分頁）
        }
        let out = cmd
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| parse_tailscale_ip(&String::from_utf8_lossy(&o.stdout)));
        let _ = tx.send(out);
    });
    rx.recv_timeout(Duration::from_millis(1500)).ok().flatten()
}

/// 位址加上埠：埠是預設的 49800 就不加（`--host` 不寫埠就是預設埠）。
fn with_port(ip: &str, port: u16) -> String {
    if port == DEFAULT_PORT {
        ip.to_owned()
    } else {
        format!("{ip}:{port}")
    }
}

/// 另一台機器可以用來連到這台的位址（給「新增配對」顯示）：對外位址、Tailscale 位址，去掉重複的；
/// 埠不是預設的就加上埠。可能比較慢（要執行 `tailscale`），別在每個畫面呼叫。
pub fn local_addresses(port: u16) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for ip in [primary_ip(), tailscale_ip()].into_iter().flatten() {
        if !found.contains(&ip) {
            found.push(ip);
        }
    }
    found.iter().map(|ip| with_port(ip, port)).collect()
}

/// 這台預設的名稱：主機名稱，取不到就是 `feditor`。
pub fn default_machine_name() -> String {
    let from_env = ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok())
        .filter(|n| !n.trim().is_empty());
    let name = from_env
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "feditor".to_owned());
    lan_machines::clean_name(&name).unwrap_or_else(|_| "feditor".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{SendArgs, SendItem};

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
    fn codes_are_random_and_typing_them_with_dashes_and_lowercase_still_matches() {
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
    fn parts_are_separated_so_that_moving_a_boundary_changes_the_mac() {
        let a = hex(&mac_of("k", &["ab", "c"]).finalize().into_bytes());
        let b = hex(&mac_of("k", &["a", "bc"]).finalize().into_bytes());
        assert_ne!(a, b);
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

    #[test]
    fn tailscale_output_and_ports_are_turned_into_addresses() {
        assert_eq!(parse_tailscale_ip("100.101.26.11\n"), Some("100.101.26.11".to_owned()));
        assert_eq!(parse_tailscale_ip("100.101.26.11\nfd7a::1\n"), Some("100.101.26.11".to_owned()));
        assert_eq!(parse_tailscale_ip(""), None);
        assert_eq!(parse_tailscale_ip("Tailscale is stopped.\n"), None);
        assert_eq!(parse_tailscale_ip("fd7a:115c::1"), None, "只要 IPv4");
        assert_eq!(with_port("10.0.0.5", DEFAULT_PORT), "10.0.0.5");
        assert_eq!(with_port("10.0.0.5", 50123), "10.0.0.5:50123");
        // 查到的位址（環境不同，可能沒有）要能照常解析成連線位址
        for addr in local_addresses(50123) {
            assert!(resolve(&addr).unwrap()[0].port() == 50123, "{addr}");
        }
    }

    #[test]
    fn the_sender_label_names_the_machine_and_the_ip_and_the_port_only_when_it_is_not_the_default() {
        let v4: IpAddr = "192.168.0.5".parse().unwrap();
        assert_eq!(sender_label("機器A", v4, None), "機器A@192.168.0.5");
        assert_eq!(sender_label("機器A", v4, Some(DEFAULT_PORT)), "機器A@192.168.0.5");
        assert_eq!(sender_label("機器A", v4, Some(50123)), "機器A@192.168.0.5:50123");
        let v6: IpAddr = "::1".parse().unwrap();
        assert_eq!(sender_label("a", v6, Some(50123)), "a@[::1]:50123");
        assert_eq!(sender_label("a", v6, None), "a@::1");
    }

    // ───────── 以下用兩份通訊錄扮演兩台機器：A 是接收端（有監聽），B 是寄件端 ─────────

    struct World {
        _dir: tempfile::TempDir,
        a_path: PathBuf,
        b_path: PathBuf,
        state: Arc<ServerState>,
        _server: NetServer,
        rx: Arc<Mutex<mpsc::Receiver<Request>>>,
        port: u16,
    }

    impl World {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let (a_path, b_path) = (dir.path().join("a.conf"), dir.path().join("b.conf"));
            for (path, id) in [(&a_path, "aaaa0000aaaa0000"), (&b_path, "bbbb1111bbbb1111")] {
                Book { self_id: id.to_owned(), machines: vec![] }.save_to(path).unwrap();
            }
            let state = ServerState::new(a_path.clone(), "機器A".to_owned());
            let (tx, rx) = mpsc::channel();
            // 埠 0：系統挑一個沒人用的，平行跑的測試之間不會搶到同一個埠
            let server = listen(0, state.clone(), tx, Arc::new(|| {})).unwrap();
            let port = server.port();
            Self { _dir: dir, a_path, b_path, state, _server: server, rx: Arc::new(Mutex::new(rx)), port }
        }

        fn host(&self) -> String {
            format!("127.0.0.1:{}", self.port)
        }

        fn open_offer(&self) -> String {
            let offer = Offer::new();
            let code = offer.code().to_owned();
            *self.state.offer.lock().unwrap() = Some(offer);
            code
        }

        /// B 向 A 配對。
        fn pair(&self, code: &str, alias: Option<&str>) -> Result<Machine, String> {
            pair_with(Book::load_from(&self.b_path), &self.b_path, &self.host(), code, alias, "機器B")
        }

        fn a(&self) -> Book {
            Book::load_from(&self.a_path)
        }

        fn b(&self) -> Book {
            Book::load_from(&self.b_path)
        }

        /// B 送到 A。
        fn send(&self, args: &SendArgs, reply_port: Option<u16>) -> Result<String, String> {
            send_remote_with(&self.b(), &self.host(), args, reply_port)
        }
    }

    /// 扮演畫面執行緒：處理下一個 send 請求，回覆 `answer`。
    fn answer_once(
        rx: &Arc<Mutex<mpsc::Receiver<Request>>>,
        answer: Result<String, String>,
    ) -> std::thread::JoinHandle<crate::single_instance::SendRequest> {
        let rx = rx.clone();
        std::thread::spawn(move || {
            let mut req = rx.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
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
    fn pairing_gives_both_sides_the_same_secret_and_each_the_others_name_and_id() {
        let w = World::new();
        let code = w.open_offer();
        let got = w.pair(&format_secret(&code).to_lowercase(), Some("辦公室A")).unwrap();
        assert_eq!(got.id, "aaaa0000aaaa0000");
        assert_eq!(got.name, "辦公室A", "B 替 A 取的別名");
        let (a, b) = (w.a(), w.b());
        assert_eq!(b.machines.len(), 1);
        assert_eq!(a.machines.len(), 1);
        assert_eq!(a.machines[0].id, "bbbb1111bbbb1111");
        assert_eq!(a.machines[0].name, "機器B", "沒指定別名就用對方報上的名稱");
        assert_eq!(a.machines[0].secret, b.machines[0].secret, "兩邊的金鑰相同");
        assert_eq!(a.machines[0].secret.len(), SECRET_LEN);
        assert!(w.state.changed.swap(false, Ordering::SeqCst), "要通知畫面重讀通訊錄");
        assert!(w.state.offer.lock().unwrap().is_none(), "配對碼用過就作廢");
    }

    #[test]
    fn a_pairing_code_works_once_and_a_second_try_with_it_is_refused() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        let err = w.pair(&code, None).unwrap_err();
        assert!(err.contains("沒有在配對"), "{err}");
    }

    #[test]
    fn a_wrong_code_is_refused_and_five_wrong_tries_kill_the_offer_even_for_the_right_code() {
        let w = World::new();
        let code = w.open_offer();
        let wrong = generate_secret();
        for _ in 0..4 {
            let err = w.pair(&wrong, None).unwrap_err();
            assert!(err.contains("配對碼不對") || err.contains("驗證失敗"), "{err}");
        }
        // 第 5 次還是錯的：offer 還在（第 5 次算在內）
        assert!(w.pair(&wrong, None).is_err());
        // 嘗試次數用完，之後連對的配對碼也不行
        let err = w.pair(&code, None).unwrap_err();
        assert!(err.contains("太多次") || err.contains("沒有在配對"), "{err}");
        assert!(w.a().machines.is_empty() && w.b().machines.is_empty(), "沒有配對成功");
    }

    #[test]
    fn an_expired_or_missing_offer_cannot_pair() {
        let w = World::new();
        let err = w.pair(&generate_secret(), None).unwrap_err();
        assert!(err.contains("沒有在配對"), "{err}");
        let offer = Offer::with_validity(Duration::ZERO);
        let code = offer.code().to_owned();
        *w.state.offer.lock().unwrap() = Some(offer);
        let err = w.pair(&code, None).unwrap_err();
        assert!(err.contains("過期"), "{err}");
    }

    #[test]
    fn a_taken_name_gets_a_suffix_on_the_receiving_side() {
        let w = World::new();
        let mut a = w.a();
        a.upsert(Machine { id: "other".into(), name: "機器B".into(), secret: "S".into(), paired_at: 0 });
        a.save_to(&w.a_path).unwrap();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        assert!(w.a().find_by_id("bbbb1111bbbb1111").unwrap().name.starts_with("機器B-"));
    }

    #[test]
    fn the_new_secret_and_the_code_never_appear_on_the_wire() {
        let w = World::new();
        let (proxy_port, wire) = spawn_recorder(w.port);
        let code = w.open_offer();
        let proxied = pair_with(
            Book::load_from(&w.b_path), &w.b_path, &format!("127.0.0.1:{proxy_port}"), &code, None, "機器B",
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let seen = String::from_utf8_lossy(&wire.lock().unwrap()).into_owned();
        assert!(!seen.contains(&proxied.secret), "新金鑰不能在網路上出現：{seen}");
        assert!(!seen.contains(&code), "配對碼不能在網路上出現");
        assert!(seen.contains("PAIR "), "（確認有抓到封包）");
    }

    /// 轉送封包並記錄下來的小代理：扮演在網路上偷看的人。
    fn spawn_recorder(target: u16) -> (u16, Arc<Mutex<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let wire = Arc::new(Mutex::new(Vec::new()));
        let record = wire.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let server = TcpStream::connect(("127.0.0.1", target)).unwrap();
                for (mut from, mut to) in [
                    (client.try_clone().unwrap(), server.try_clone().unwrap()),
                    (server, client),
                ] {
                    let record = record.clone();
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = std::io::Read::read(&mut from, &mut buf) {
                            if n == 0 {
                                break;
                            }
                            record.lock().unwrap().extend_from_slice(&buf[..n]);
                            if to.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                    });
                }
            }
        });
        (port, wire)
    }

    #[test]
    fn a_paired_machine_delivers_text_labelled_with_its_name_and_address() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        let handler = answer_once(&w.rx, Ok(String::new()));
        assert_eq!(w.send(&text_args("審查", "你好"), None), Ok(String::new()));
        let got = handler.join().unwrap();
        assert_eq!(got.terminal.as_deref(), Some("審查"));
        assert_eq!(got.remote.as_deref(), Some("機器B@127.0.0.1"), "名稱是配對時認定的，位址是連線的來源");
        assert!(matches!(&got.items[0], SendItem::Text(t) if t == "你好"));
        assert!(matches!(&got.items[1], SendItem::Key(k) if k == "Enter"));
    }

    /// `--from` 跨機器：寄件端的終端機編號跟著請求送到接收端（接收端用它組前綴）；沒用 `--from` 就沒有編號。
    #[test]
    fn from_over_the_lan_carries_the_senders_terminal_id() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        let handler = answer_once(&w.rx, Ok(String::new()));
        let from = SendArgs { from_uid: Some(3), ..text_args("x", "y") };
        assert!(w.send(&from, Some(50123)).is_ok());
        let got = handler.join().unwrap();
        assert_eq!(got.remote.as_deref(), Some("機器B@127.0.0.1:50123"));
        assert_eq!(got.from_uid, Some(3), "接收端靠它判斷要不要、怎麼加前綴");
        // 沒用 --from：沒有編號（接收端因此不加前綴）
        let handler = answer_once(&w.rx, Ok(String::new()));
        assert!(w.send(&text_args("x", "y"), None).is_ok());
        let got = handler.join().unwrap();
        assert_eq!(got.remote.as_deref(), Some("機器B@127.0.0.1"));
        assert_eq!(got.from_uid, None);
    }

    #[test]
    fn the_reply_port_shows_in_the_label_only_when_it_is_not_the_default() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        for (port, want) in [
            (Some(50123), "機器B@127.0.0.1:50123"),
            (Some(DEFAULT_PORT), "機器B@127.0.0.1"),
            (None, "機器B@127.0.0.1"),
        ] {
            let handler = answer_once(&w.rx, Ok(String::new()));
            assert!(w.send(&text_args("x", "y"), port).is_ok());
            assert_eq!(handler.join().unwrap().remote.as_deref(), Some(want));
        }
    }

    #[test]
    fn list_and_name_replies_come_back() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        let handler = answer_once(&w.rx, Ok("#3\t審查\t/tmp".to_owned()));
        let args = SendArgs { list: true, ..Default::default() };
        assert_eq!(w.send(&args, None), Ok("#3\t審查\t/tmp".to_owned()));
        assert!(handler.join().unwrap().list);
    }

    #[test]
    fn an_unpaired_machine_is_stopped_before_any_text_leaves() {
        let w = World::new(); // B 的通訊錄沒有 A
        let (proxy_port, wire) = spawn_recorder(w.port);
        let err = send_remote_with(
            &w.b(), &format!("127.0.0.1:{proxy_port}"), &text_args("審查", "機密內容"), None,
        )
        .unwrap_err();
        assert!(err.contains("沒有和") && err.contains("配對"), "{err}");
        std::thread::sleep(Duration::from_millis(200));
        let seen = String::from_utf8_lossy(&wire.lock().unwrap()).into_owned();
        assert!(!seen.contains("機密內容"), "內容不能送出去：{seen}");
        assert!(w.rx.lock().unwrap().recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_machine_the_receiver_forgot_is_refused_even_with_the_old_secret() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        // A 移除了 B（例如 feditor machines remove）
        let mut a = w.a();
        assert!(a.remove("機器B"));
        a.save_to(&w.a_path).unwrap();
        let err = w.send(&text_args("審查", "x"), None).unwrap_err();
        assert!(err.contains("沒有和這台配對"), "{err}");
        assert!(w.rx.lock().unwrap().recv_timeout(Duration::from_millis(300)).is_err(), "不能進畫面");
    }

    #[test]
    fn a_secret_that_does_not_match_is_refused_and_nothing_reaches_the_ui() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        let mut b = w.b();
        b.machines[0].secret = generate_secret();
        b.save_to(&w.b_path).unwrap();
        let err = w.send(&text_args("審查", "x"), None).unwrap_err();
        assert!(err.contains("認證失敗"), "{err}");
        assert!(w.rx.lock().unwrap().recv_timeout(Duration::from_millis(300)).is_err(), "不能進畫面");
    }

    /// 自己照協定連：用同一個隨機數重放、或改了內容，都驗不過。
    fn raw_attempt(w: &World, mutate: impl FnOnce(&str, &str, &str) -> (String, String)) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", w.port)).unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut challenge = String::new();
        reader.read_line(&mut challenge).unwrap();
        let nonce = challenge.trim_end().split(' ').nth(1).unwrap().to_owned();
        let body = build_send_body(&text_args("審查", "原本的"));
        let secret = w.b().machines[0].secret.clone();
        let mac = hex(&mac_of(&secret, &[&nonce, &body]).finalize().into_bytes());
        let (mac, body) = mutate(&nonce, &mac, &body);
        stream.write_all(format!("{MAGIC_NET} bbbb1111bbbb1111 {mac}\n{body}").as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = reader.read_line(&mut reply);
        reply
    }

    #[test]
    fn a_tampered_body_or_a_mac_from_another_connection_fails() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        let reply = raw_attempt(&w, |_, mac, body| (mac.to_owned(), body.replace("原本的", "被改的")));
        assert!(reply.starts_with("ERR"), "{reply}");
        let reply = raw_attempt(&w, |_, _, body| ("00".repeat(32), body.to_owned()));
        assert!(reply.starts_with("ERR"), "{reply}");
        assert!(w.rx.lock().unwrap().recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn refused_requests_never_reach_the_ui_even_when_the_secret_is_right() {
        let w = World::new();
        let code = w.open_offer();
        w.pair(&code, None).unwrap();
        let secret = w.b().machines[0].secret.clone();
        // 用戶端自己就擋的
        let new = SendArgs {
            new_terminal: Some(crate::cli::NewTerminal::default()),
            ..text_args("x", "y")
        };
        assert!(w.send(&new, None).unwrap_err().contains("新終端機"));
        // 繞過用戶端、直接照協定送：伺服器也要擋（認證是對的，內容不被允許）
        for forbidden in [
            "open\t0\t0\t/etc/passwd\n\n".to_owned(),
            "install\tmacro\tx\nbody\tevil\n\n".to_owned(),
            "uninstall\tmacro\tx\n\n".to_owned(),
            "wait\nopen\t0\t0\t/x\n\n".to_owned(),
            "send\tx\nnew\t\t\t/tmp\ntext\ta\n\n".to_owned(),
        ] {
            let reply = raw_attempt(&w, |nonce, _, _| {
                let mac = hex(&mac_of(&secret, &[nonce, &forbidden]).finalize().into_bytes());
                (mac, forbidden.clone())
            });
            assert!(reply.starts_with("ERR"), "{forbidden:?} → {reply}");
        }
        assert!(w.rx.lock().unwrap().recv_timeout(Duration::from_millis(300)).is_err(), "一個都不能進畫面");
    }

    #[test]
    fn nothing_is_listening_after_the_server_is_dropped() {
        let w = World::new();
        let port = w.port;
        drop(w);
        let err = connect_and_challenge(&format!("127.0.0.1:{port}")).err().unwrap();
        assert!(err.contains("連不上"), "{err}");
    }

    #[test]
    fn a_server_that_closes_at_once_is_explained_not_called_an_old_version_only() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _ = listener.accept(); // 接受後直接丟掉：像是來源網段被擋
        });
        let err = connect_and_challenge(&format!("127.0.0.1:{port}")).err().unwrap();
        assert!(err.contains("一連上就關掉") && err.contains("來源網段"), "{err}");
    }

    #[test]
    fn the_pair_code_must_look_right_before_anything_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.conf");
        let book = Book { self_id: "bbbb1111bbbb1111".into(), machines: vec![] };
        let err = pair_with(book, &path, "127.0.0.1:1", "ABC", None, "x").unwrap_err();
        assert!(err.contains("20 個"), "{err}");
    }
}
