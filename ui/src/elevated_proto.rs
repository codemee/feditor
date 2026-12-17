//! 管理員終端機：FEditor 與提升權限的 helper 之間的傳輸格式。
//!
//! 一般權限的 FEditor 沒辦法直接開一個管理員權限的 shell（Windows 只能經過 UAC 另外啟動一個程序），
//! 所以由 helper（同一個 `feditor.exe` 的隱藏模式，以系統管理員身分啟動）在自己那邊開 ConPTY 和 shell，
//! 再用本機 socket 把輸入輸出轉給 FEditor 的終端機畫面。這個檔案只定義兩邊說的話，沒有任何平台相關的程式，
//! 所以可以直接單元測試。
//!
//! 流程：
//! ```text
//! helper → FEditor   Hello(一次性代碼)      證明自己是 FEditor 剛才啟動的那個 helper
//! FEditor → helper   Spawn(要開的 shell…)
//! helper → FEditor   Started(shell 的程序編號)      或 Failed(原因)
//! FEditor → helper   Input(位元組)／Resize(大小)    使用者打的字、視窗大小變了
//! helper → FEditor   Output(位元組)         shell 輸出的資料（含跳脫序列，原樣轉送）
//! helper → FEditor   Failed(原因)／Exited(結束碼)
//! ```
//!
//! 每個訊息是一個訊框：`類型（1 位元組）｜長度（4 位元組，小端）｜內容`。內容的長度有上限，
//! 收到超過上限、不認得的類型、或內容裡的長度對不上都當成錯誤，不嘗試猜。

use std::io::{self, Read, Write};

/// 一次性代碼的長度（位元組）。
pub const TOKEN_LEN: usize = 16;

/// 單一訊框內容的長度上限。比 `alacritty_terminal` 一次讀取的量大很多，只用來擋亂送的資料。
pub const MAX_PAYLOAD: usize = 1 << 20;

/// 終端機的大小：格數與像素。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

/// 要在 helper 那邊開的 shell。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub size: Size,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// helper → FEditor：連上之後第一個訊息。
    Hello([u8; TOKEN_LEN]),
    /// FEditor → helper：開 shell。
    Spawn(Spawn),
    /// FEditor → helper：使用者輸入。
    Input(Vec<u8>),
    /// FEditor → helper：視窗大小變了。
    Resize(Size),
    /// helper → FEditor：shell 開好了（它的程序編號，FEditor 用來查它底下有沒有程式在跑）。
    Started(u32),
    /// helper → FEditor：shell 輸出。
    Output(Vec<u8>),
    /// helper → FEditor：開不了 shell（原因給使用者看）。
    Failed(String),
    /// helper → FEditor：shell 結束了。
    Exited(Option<u32>),
}

const T_HELLO: u8 = 1;
const T_SPAWN: u8 = 2;
const T_INPUT: u8 = 3;
const T_RESIZE: u8 = 4;
const T_OUTPUT: u8 = 5;
const T_FAILED: u8 = 6;
const T_EXITED: u8 = 7;
const T_STARTED: u8 = 8;

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_owned())
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn put_size(out: &mut Vec<u8>, s: Size) {
    for v in [s.cols, s.lines, s.cell_width, s.cell_height] {
        put_u16(out, v);
    }
}

/// 從內容裡依序讀出欄位的小工具：不夠長就回錯誤，不會 panic。
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(bad("訊息內容不夠長"));
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn u16(&mut self) -> io::Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> io::Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn string(&mut self) -> io::Result<String> {
        let n = self.u32()? as usize;
        let bytes = self.take(n)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| bad("文字不是有效的 UTF-8"))
    }
    fn size(&mut self) -> io::Result<Size> {
        Ok(Size {
            cols: self.u16()?,
            lines: self.u16()?,
            cell_width: self.u16()?,
            cell_height: self.u16()?,
        })
    }
    fn finish(self) -> io::Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(bad("訊息後面多出資料"))
        }
    }
}

impl Message {
    fn kind_and_payload(&self) -> (u8, Vec<u8>) {
        let mut p = Vec::new();
        let kind = match self {
            Message::Hello(token) => {
                p.extend_from_slice(token);
                T_HELLO
            }
            Message::Spawn(s) => {
                put_str(&mut p, &s.program);
                p.extend_from_slice(&(s.args.len() as u32).to_le_bytes());
                for a in &s.args {
                    put_str(&mut p, a);
                }
                // 起始資料夾：先放有沒有，再放內容
                match &s.cwd {
                    Some(c) => {
                        p.push(1);
                        put_str(&mut p, c);
                    }
                    None => p.push(0),
                }
                p.extend_from_slice(&(s.env.len() as u32).to_le_bytes());
                for (k, v) in &s.env {
                    put_str(&mut p, k);
                    put_str(&mut p, v);
                }
                put_size(&mut p, s.size);
                T_SPAWN
            }
            Message::Input(b) => {
                p.extend_from_slice(b);
                T_INPUT
            }
            Message::Resize(s) => {
                put_size(&mut p, *s);
                T_RESIZE
            }
            Message::Started(pid) => {
                p.extend_from_slice(&pid.to_le_bytes());
                T_STARTED
            }
            Message::Output(b) => {
                p.extend_from_slice(b);
                T_OUTPUT
            }
            Message::Failed(why) => {
                p.extend_from_slice(why.as_bytes());
                T_FAILED
            }
            Message::Exited(code) => {
                match code {
                    Some(c) => {
                        p.push(1);
                        p.extend_from_slice(&c.to_le_bytes());
                    }
                    None => p.push(0),
                }
                T_EXITED
            }
        };
        (kind, p)
    }

    /// 編成一個完整的訊框。內容超過上限時回錯誤（呼叫端應該先把大量資料切小塊）。
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let (kind, payload) = self.kind_and_payload();
        if payload.len() > MAX_PAYLOAD {
            return Err(bad("訊息太大"));
        }
        let mut out = Vec::with_capacity(5 + payload.len());
        out.push(kind);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    }

    fn decode(kind: u8, payload: &[u8]) -> io::Result<Self> {
        let mut c = Cursor(payload);
        let msg = match kind {
            T_HELLO => {
                let mut token = [0u8; TOKEN_LEN];
                token.copy_from_slice(c.take(TOKEN_LEN)?);
                Message::Hello(token)
            }
            T_SPAWN => {
                let program = c.string()?;
                let n = c.u32()? as usize;
                // 先擋掉不合理的個數，避免亂送的資料讓我們一次配置超大的陣列
                if n > payload.len() {
                    return Err(bad("參數個數不合理"));
                }
                let mut args = Vec::with_capacity(n);
                for _ in 0..n {
                    args.push(c.string()?);
                }
                let cwd = match c.take(1)?[0] {
                    0 => None,
                    1 => Some(c.string()?),
                    _ => return Err(bad("資料夾欄位不合法")),
                };
                let n = c.u32()? as usize;
                if n > payload.len() {
                    return Err(bad("環境變數個數不合理"));
                }
                let mut env = Vec::with_capacity(n);
                for _ in 0..n {
                    env.push((c.string()?, c.string()?));
                }
                let size = c.size()?;
                Message::Spawn(Spawn {
                    program,
                    args,
                    cwd,
                    env,
                    size,
                })
            }
            T_INPUT => return Ok(Message::Input(payload.to_vec())),
            T_OUTPUT => return Ok(Message::Output(payload.to_vec())),
            T_RESIZE => Message::Resize(c.size()?),
            T_STARTED => Message::Started(c.u32()?),
            T_FAILED => {
                return Ok(Message::Failed(
                    String::from_utf8_lossy(payload).into_owned(),
                ));
            }
            T_EXITED => match c.take(1)?[0] {
                0 => Message::Exited(None),
                1 => Message::Exited(Some(c.u32()?)),
                _ => return Err(bad("結束碼欄位不合法")),
            },
            _ => return Err(bad("不認得的訊息類型")),
        };
        c.finish()?;
        Ok(msg)
    }
}

/// 送出一個訊息。
pub fn write_message(w: &mut impl Write, msg: &Message) -> io::Result<()> {
    w.write_all(&msg.encode()?)
}

/// 讀一個訊息。對方正常關閉連線（在訊框之間）回 `Ok(None)`；訊框讀到一半斷線是錯誤。
pub fn read_message(r: &mut impl Read) -> io::Result<Option<Message>> {
    let mut head = [0u8; 5];
    // 第一個位元組單獨讀：讀到 0 個位元組表示對方在訊框之間關掉了連線
    if r.read(&mut head[..1])? == 0 {
        return Ok(None);
    }
    r.read_exact(&mut head[1..])?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(bad("訊息太大"));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    Message::decode(head[0], &payload).map(Some)
}

/// 兩個一次性代碼是否相同。不論從哪個位元組開始不同都花一樣的時間，不讓對方靠回應快慢一個位元組一個位元組猜出來。
pub fn tokens_match(a: &[u8; TOKEN_LEN], b: &[u8; TOKEN_LEN]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// 一次性代碼寫成十六進位文字（放在 helper 的命令列上）。
pub fn token_hex(token: &[u8; TOKEN_LEN]) -> String {
    token.iter().map(|b| format!("{b:02x}")).collect()
}

/// [`token_hex`] 的反向。長度不對或有非十六進位的字元都回 `None`。
pub fn parse_token_hex(text: &str) -> Option<[u8; TOKEN_LEN]> {
    if text.len() != TOKEN_LEN * 2 || !text.is_ascii() {
        return None;
    }
    let mut token = [0u8; TOKEN_LEN];
    for (i, byte) in token.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_text_round_trips_and_bad_text_is_refused() {
        let token = [0, 1, 0xab, 0xff, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let text = token_hex(&token);
        assert_eq!(text, "0001abff0405060708090a0b0c0d0e0f");
        assert_eq!(parse_token_hex(&text), Some(token));
        assert_eq!(parse_token_hex(&text.to_uppercase()), Some(token));
        assert_eq!(parse_token_hex(&text[..30]), None, "太短");
        assert_eq!(parse_token_hex(&format!("{text}00")), None, "太長");
        assert_eq!(parse_token_hex(&text.replace('a', "g")), None, "不是十六進位");
        assert_eq!(parse_token_hex(&"é".repeat(16)), None, "不是 ASCII");
    }

    fn size() -> Size {
        Size {
            cols: 120,
            lines: 30,
            cell_width: 8,
            cell_height: 16,
        }
    }

    fn round_trip(msg: Message) {
        let bytes = msg.encode().unwrap();
        let back = read_message(&mut bytes.as_slice()).unwrap();
        assert_eq!(back, Some(msg));
    }

    #[test]
    fn every_message_survives_a_round_trip() {
        round_trip(Message::Hello([7; TOKEN_LEN]));
        round_trip(Message::Spawn(Spawn {
            program: "pwsh".into(),
            args: vec!["-NoLogo".into(), "-Command".into(), "echo 你好".into()],
            cwd: Some(r"C:\Users\測試".into()),
            env: vec![("TERM".into(), "xterm-256color".into())],
            size: size(),
        }));
        round_trip(Message::Spawn(Spawn {
            program: "cmd".into(),
            args: vec![],
            cwd: None,
            env: vec![],
            size: size(),
        }));
        round_trip(Message::Input(b"\x1b[A dir\r".to_vec()));
        round_trip(Message::Input(Vec::new()));
        round_trip(Message::Started(4242));
        round_trip(Message::Resize(size()));
        round_trip(Message::Output("\x1b[31m紅\x1b[0m".as_bytes().to_vec()));
        round_trip(Message::Failed("找不到 pwsh".into()));
        round_trip(Message::Exited(None));
        round_trip(Message::Exited(Some(0)));
        round_trip(Message::Exited(Some(u32::MAX)));
    }

    #[test]
    fn messages_can_follow_each_other_on_one_stream() {
        let mut stream = Vec::new();
        write_message(&mut stream, &Message::Hello([1; TOKEN_LEN])).unwrap();
        write_message(&mut stream, &Message::Output(b"abc".to_vec())).unwrap();
        write_message(&mut stream, &Message::Exited(Some(3))).unwrap();
        let mut r = stream.as_slice();
        assert_eq!(
            read_message(&mut r).unwrap(),
            Some(Message::Hello([1; TOKEN_LEN]))
        );
        assert_eq!(
            read_message(&mut r).unwrap(),
            Some(Message::Output(b"abc".to_vec()))
        );
        assert_eq!(read_message(&mut r).unwrap(), Some(Message::Exited(Some(3))));
        assert_eq!(read_message(&mut r).unwrap(), None, "連線在訊框之間關閉不算錯");
    }

    #[test]
    fn a_connection_cut_in_the_middle_of_a_frame_is_an_error() {
        let bytes = Message::Output(b"hello".to_vec()).encode().unwrap();
        for cut in 1..bytes.len() {
            assert!(
                read_message(&mut &bytes[..cut]).is_err(),
                "在第 {cut} 個位元組斷線應該是錯誤"
            );
        }
    }

    #[test]
    fn oversized_unknown_and_malformed_frames_are_rejected() {
        // 宣告的長度超過上限：不配置那麼大的緩衝
        let mut huge = vec![T_OUTPUT];
        huge.extend_from_slice(&((MAX_PAYLOAD as u32) + 1).to_le_bytes());
        assert!(read_message(&mut huge.as_slice()).is_err());
        // 編碼端也不送超過上限的內容
        assert!(
            Message::Input(vec![0; MAX_PAYLOAD + 1])
                .encode()
                .is_err()
        );
        assert!(Message::Input(vec![0; MAX_PAYLOAD]).encode().is_ok());
        // 不認得的類型
        let unknown = [99u8, 0, 0, 0, 0];
        assert!(read_message(&mut unknown.as_slice()).is_err());
        // Hello 的代碼長度不對
        let short_hello = [T_HELLO, 3, 0, 0, 0, 1, 2, 3];
        assert!(read_message(&mut short_hello.as_slice()).is_err());
        // 內容後面多出資料
        let mut extra = Message::Resize(size()).encode().unwrap();
        extra.push(0);
        extra[1] += 1;
        assert!(read_message(&mut extra.as_slice()).is_err());
        // 參數個數宣稱很多、實際沒有：不能因此 panic 或配置巨大陣列
        let mut lie = Vec::new();
        put_str(&mut lie, "pwsh");
        lie.extend_from_slice(&u32::MAX.to_le_bytes());
        let mut frame = vec![T_SPAWN];
        frame.extend_from_slice(&(lie.len() as u32).to_le_bytes());
        frame.extend_from_slice(&lie);
        assert!(read_message(&mut frame.as_slice()).is_err());
    }

    #[test]
    fn tokens_compare_every_byte() {
        let a = [5u8; TOKEN_LEN];
        assert!(tokens_match(&a, &a));
        for i in 0..TOKEN_LEN {
            let mut b = a;
            b[i] ^= 1;
            assert!(!tokens_match(&a, &b), "第 {i} 個位元組不同要被認出來");
        }
    }
}
