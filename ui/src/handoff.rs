//! 預設終端機（Windows）：接手系統交過來的主控台程式。
//!
//! FEditor 是系統的預設終端機時（登記見 `default_terminal.rs`），使用者雙按 `.bat`、從「執行」打 `cmd`……會這樣走：
//!
//! ```text
//! 程式 ──▶ conhost.exe（系統）──IConsoleHandoff──▶ OpenConsole.exe（Windows Terminal 附的）
//!                                                      │ ITerminalHandoff3（COM）
//!                                                      ▼
//!                                             FEditor：[`Handoff`] ──▶ 一個終端機分頁
//! ```
//!
//! 程式這時**已經在執行**了，所以不是我們開 shell，而是拿到一組控制代碼：我們建立兩條管道，把另一頭交給
//! OpenConsole（它從一條讀使用者的輸入、往另一條寫 VT 序列），再用它給的 `signal` 管道告訴它視窗大小。
//! 之後就和一般的 ConPTY 一樣，包成 `EventedPty` 的部分見 `remote_pty.rs`。
//!
//! 介面定義照微軟的 `ITerminalHandoff.idl`（MIT 授權，microsoft/terminal 的 `src/host/proxy`）。

use std::io::{PipeReader, PipeWriter};
use std::os::windows::io::{BorrowedHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::mpsc;

use feditor_core::tf;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HANDLE, S_OK};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoInitializeEx, CoRegisterClassObject,
    CoRevokeClassObject, CoUninitialize, IClassFactory, IClassFactory_Impl, REGCLS_MULTIPLEUSE,
};
use windows::core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Ref, implement, interface};

/// 這台電腦上代表「FEditor 終端機」的 COM 類別。
const CLSID: GUID = GUID::from_u128(0xd1935937_0244_4c06_a6f6_b9bf940cccc6);
pub const CLSID_TEXT: &str = "{D1935937-0244-4C06-A6F6-B9BF940CCCC6}";
/// `ITerminalHandoff3` 的識別碼。
pub const IID_TEXT: &str = "{6F23DA90-15C5-4203-9DB0-64E73F1B1B00}";
/// COM 啟動 FEditor 時的第一個參數（COM 會在後面再加上 `-Embedding`）。
pub const FLAG: &str = "--default-terminal-host";

/// `TERMINAL_STARTUP_INFO`：捷徑的標題、圖示與視窗位置。FEditor 用分頁顯示，都用不到，只是要讓介面的樣子正確。
#[repr(C)]
pub struct StartupInfo {
    title: *const u16,
    icon_path: *const u16,
    icon_index: i32,
    window: [u32; 8],
    show_window: u16,
}

#[interface("6F23DA90-15C5-4203-9DB0-64E73F1B1B00")]
unsafe trait ITerminalHandoff3: IUnknown {
    unsafe fn establish_pty_handoff(
        &self,
        input: *mut HANDLE,
        output: *mut HANDLE,
        signal: HANDLE,
        reference: HANDLE,
        server: HANDLE,
        client: HANDLE,
        startup: *const StartupInfo,
    ) -> HRESULT;
}

/// 系統交過來的一個主控台程式。丟掉它（或接上它的終端機）就等於關掉主控台視窗。
pub struct Handoff {
    /// 使用者的輸入往這裡寫。
    pub input: PipeWriter,
    /// 程式的輸出從這裡讀；所有程式都結束時會斷掉。
    pub output: PipeReader,
    /// 告訴 OpenConsole 視窗大小等等；關掉它，OpenConsole 就會結束並關閉裡面的程式。
    pub signal: OwnedHandle,
    /// 在我們準備好之前讓主控台活著；接上之後就要放掉，不然程式都結束了它還是不會走。
    pub reference: OwnedHandle,
    /// 使用者啟動的那個程式。
    pub client: OwnedHandle,
}

impl Handoff {
    /// 程式的程序編號；問不到是 0。
    pub fn pid(&self) -> u32 {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: `client` 是有效的程序控制代碼
        unsafe {
            windows_sys::Win32::System::Threading::GetProcessId(self.client.as_raw_handle())
        }
    }

    /// 程式的執行檔。
    pub fn program(&self) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        use std::os::windows::io::AsRawHandle;
        let mut buf = vec![0u16; 32 * 1024];
        let mut len = buf.len() as u32;
        // SAFETY: buf 的長度如實告訴系統；成功時 len 是寫進去的字數
        let ok = unsafe {
            windows_sys::Win32::System::Threading::QueryFullProcessImageNameW(
                self.client.as_raw_handle(),
                0,
                buf.as_mut_ptr(),
                &mut len,
            )
        };
        (ok != 0).then(|| std::ffi::OsString::from_wide(&buf[..len as usize]).into())
    }
}

/// 複製一份呼叫端的控制代碼：它給的那些在函式返回後就會被關掉。
fn duplicate(handle: HANDLE) -> std::io::Result<OwnedHandle> {
    if handle.is_invalid() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    // SAFETY: COM 保證參數裡的控制代碼在這次呼叫期間有效
    unsafe { BorrowedHandle::borrow_raw(handle.0) }.try_clone_to_owned()
}

/// 建立管道、複製控制代碼。回傳要留著的，以及要交給 OpenConsole 的（輸入的讀取端、輸出的寫入端）。
fn accept(
    signal: HANDLE,
    reference: HANDLE,
    client: HANDLE,
) -> std::io::Result<(Handoff, PipeReader, PipeWriter)> {
    let (their_input, input) = std::io::pipe()?;
    let (output, their_output) = std::io::pipe()?;
    let handoff = Handoff {
        input,
        output,
        signal: duplicate(signal)?,
        reference: duplicate(reference)?,
        client: duplicate(client)?,
    };
    Ok((handoff, their_input, their_output))
}

type Sink = std::sync::Arc<dyn Fn(Handoff) -> bool + Send + Sync>;

#[implement(ITerminalHandoff3)]
struct Terminal {
    sink: Sink,
}

impl ITerminalHandoff3_Impl for Terminal_Impl {
    unsafe fn establish_pty_handoff(
        &self,
        input: *mut HANDLE,
        output: *mut HANDLE,
        signal: HANDLE,
        reference: HANDLE,
        _server: HANDLE,
        client: HANDLE,
        _startup: *const StartupInfo,
    ) -> HRESULT {
        if input.is_null() || output.is_null() {
            return E_INVALIDARG;
        }
        let Ok((handoff, their_input, their_output)) = accept(signal, reference, client) else {
            return E_FAIL;
        };
        // 視窗已經關了、沒有人收：回失敗，系統會改用傳統的主控台視窗
        if !(self.sink)(handoff) {
            return E_FAIL;
        }
        // SAFETY: 兩個輸出指標剛檢查過不是空的；控制代碼的擁有權交給 COM（它傳過去之後會關掉）
        unsafe {
            *input = HANDLE(their_input.into_raw_handle());
            *output = HANDLE(their_output.into_raw_handle());
        }
        S_OK
    }
}

#[implement(IClassFactory)]
struct Factory {
    sink: Sink,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, IUnknown>,
        iid: *const GUID,
        object: *mut *mut core::ffi::c_void,
    ) -> windows::core::Result<()> {
        if !outer.is_null() {
            return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
        }
        let terminal: ITerminalHandoff3 = Terminal {
            sink: self.sink.clone(),
        }
        .into();
        // SAFETY: iid 與 object 由 COM 提供，在呼叫期間有效
        unsafe { terminal.query(iid, object) }.ok()
    }

    fn LockServer(&self, _: BOOL) -> windows::core::Result<()> {
        Ok(()) // FEditor 的壽命由視窗決定，不由 COM
    }
}

/// 正在等系統交程式過來；丟掉就停止。
pub struct Listening {
    incoming: mpsc::Receiver<Handoff>,
    _stop: mpsc::Sender<()>,
}

impl Listening {
    /// 開始等。`wake` 在收到時呼叫（從 COM 的執行緒），用來請畫面重畫。
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let (tx, incoming) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready_tx, ready) = mpsc::channel();
        let sink: Sink = std::sync::Arc::new(move |handoff| {
            let sent = tx.send(handoff).is_ok();
            wake();
            sent
        });
        // 自己一條多執行緒 apartment 的執行緒：不經過視窗的訊息迴圈，畫面再忙也接得到
        std::thread::spawn(move || {
            // SAFETY: 這條執行緒自己初始化、自己收尾；登記的物件在撤銷之前一直有效
            unsafe {
                if let Err(e) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
                let factory: IClassFactory = Factory { sink }.into();
                match CoRegisterClassObject(
                    &CLSID,
                    &factory,
                    CLSCTX_LOCAL_SERVER,
                    REGCLS_MULTIPLEUSE,
                ) {
                    Ok(cookie) => {
                        let _ = ready_tx.send(Ok(()));
                        let _ = stopped.recv(); // 等到 `Listening` 被丟掉
                        let _ = CoRevokeClassObject(cookie);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
                drop(factory);
                CoUninitialize();
            }
        });
        match ready.recv() {
            Ok(Ok(())) => Ok(Self {
                incoming,
                _stop: stop,
            }),
            Ok(Err(e)) => Err(tf!("無法設定預設終端機：{}", e)),
            Err(e) => Err(tf!("無法設定預設終端機：{}", e)),
        }
    }

    /// 取走一個交過來的程式。
    pub fn take(&self) -> Option<Handoff> {
        self.incoming.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;

    #[test]
    fn the_text_ids_match_the_binary_ones() {
        let braces = |id: &GUID| format!("{{{id:?}}}");
        assert_eq!(braces(&CLSID), CLSID_TEXT);
        assert_eq!(braces(&ITerminalHandoff3::IID), IID_TEXT);
    }

    /// 自己扮演 OpenConsole：透過 COM 的類別工廠拿到物件、交接一個程式，再從管道讀寫。
    #[test]
    fn a_handed_over_program_becomes_a_terminal_that_can_be_typed_into_resized_and_closed() {
        use crate::terminal::{GridSize, Terminal};
        use std::io::{Read, Write};

        let (tx, incoming) = mpsc::channel();
        let factory: IClassFactory = Factory {
            sink: std::sync::Arc::new(move |h| tx.send(h).is_ok()),
        }
        .into();
        // SAFETY: 同一個程序裡直接呼叫，沒有經過轉接
        let com: ITerminalHandoff3 = unsafe { factory.CreateInstance(None) }.unwrap();

        // 真的程式：等到標準輸入關閉才結束，結束碼 7
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "set /p x= & exit 7"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (mut signal_read, signal_write) = std::io::pipe().unwrap();
        let (reference, _reference_other) = std::io::pipe().unwrap();
        let raw = |h: &dyn AsRawHandle| HANDLE(h.as_raw_handle());
        let (mut their_input, mut their_output) = (HANDLE::default(), HANDLE::default());
        let startup = StartupInfo {
            title: std::ptr::null(),
            icon_path: std::ptr::null(),
            icon_index: 0,
            window: [0; 8],
            show_window: 1,
        };
        // SAFETY: 所有控制代碼與指標在呼叫期間都有效
        let hr = unsafe {
            com.establish_pty_handoff(
                &mut their_input,
                &mut their_output,
                raw(&signal_write),
                raw(&reference),
                raw(&child),
                raw(&child),
                &startup,
            )
        };
        assert_eq!(hr, S_OK);
        drop(signal_write); // COM 呼叫結束後，呼叫端的那一份會關掉：我們手上的必須是複製的
        drop(reference);
        // SAFETY: 擁有權剛交給我們
        let (mut typed, mut screen) = unsafe {
            (
                PipeReader::from_raw_handle(their_input.0),
                PipeWriter::from_raw_handle(their_output.0),
            )
        };

        let handoff = incoming.try_recv().unwrap();
        assert_eq!(handoff.pid(), child.id());
        assert!(
            handoff
                .program()
                .unwrap()
                .ends_with("cmd.exe")
        );
        let ctx = eframe::egui::Context::default();
        let size = GridSize {
            cols: 100,
            lines: 30,
        };
        let mut terminal = Terminal::adopt(&ctx, size, (8, 16), handoff).unwrap();

        // 一接上就告訴 OpenConsole「看得見」與大小
        let mut packets = [0u8; 10];
        signal_read.read_exact(&mut packets).unwrap();
        let words: Vec<u16> = packets
            .chunks(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(words, [1, 1, 8, 100, 30]);
        terminal.resize(
            GridSize {
                cols: 90,
                lines: 20,
            },
            (8, 16),
        );
        let mut packet = [0u8; 6];
        signal_read.read_exact(&mut packet).unwrap();
        assert_eq!(packet, [8, 0, 90, 0, 20, 0]);

        // 使用者打的字傳得過去，程式的輸出出現在畫面上
        terminal.write(b"hi".to_vec());
        let mut got = [0u8; 2];
        typed.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"hi");
        screen.write_all(b"handed over").unwrap();
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let start = std::time::Instant::now();
            while !done() {
                assert!(start.elapsed().as_secs() < 10, "等太久：{what}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        wait("輸出出現在畫面上", &|| {
            let term = terminal.term.lock();
            let row = &term.grid()[alacritty_terminal::index::Line(0)];
            let text: String = (0..11)
                .map(|c| row[alacritty_terminal::index::Column(c)].c)
                .collect();
            text == "handed over"
        });
        assert!(!terminal.exited());

        // 程式結束、OpenConsole 關掉輸出：終端機跟著結束
        drop(child.stdin.take());
        child.wait().unwrap();
        drop(screen);
        wait("終端機結束", &|| terminal.exited());

        // 關掉分頁：signal 管道要斷掉，OpenConsole 才會結束
        drop(terminal);
        assert_eq!(signal_read.read(&mut packet).unwrap(), 0);
    }

    #[test]
    fn when_nobody_can_take_the_program_the_system_is_told_so() {
        let factory: IClassFactory = Factory {
            sink: std::sync::Arc::new(|_| false),
        }
        .into();
        // SAFETY: 同上
        let com: ITerminalHandoff3 = unsafe { factory.CreateInstance(None) }.unwrap();
        let (a, _b) = std::io::pipe().unwrap();
        let handle = HANDLE(a.as_raw_handle());
        let (mut input, mut output) = (HANDLE::default(), HANDLE::default());
        // SAFETY: 控制代碼有效；`startup` 沒有用到
        let hr = unsafe {
            com.establish_pty_handoff(
                &mut input,
                &mut output,
                handle,
                handle,
                handle,
                handle,
                std::ptr::null(),
            )
        };
        assert_eq!(hr, E_FAIL);
        assert_eq!((input, output), (HANDLE::default(), HANDLE::default()));
    }
}
