//! 管理員終端機：向使用者要系統管理員權限，並把 helper 接起來。
//!
//! 做法（細節見 `docs/elevated-terminal.md`）：
//! 1. 在使用者的暫存資料夾開一個本機 socket，檔名帶一個隨機的一次性代碼；
//! 2. 用 `ShellExecuteExW` 的 `runas` 動詞以管理員身分啟動自己（`feditor.exe --elevated-host …`），
//!    這時 Windows 會彈出 UAC；
//! 3. helper 連回來之後驗證代碼、要求它開 shell（[`RemotePty::attach`]）。
//!
//! 整個過程在背景執行緒跑：等使用者按 UAC 可能要好幾秒，不能卡住畫面。畫面每一幀用 [`Request::poll`] 看結果。
//! 使用者按了「否」、helper 在連上之前就結束、或等太久都會回錯誤訊息（可以直接顯示給使用者）。
//! 非 Windows 沒有這個功能，[`Request::start`] 直接回錯誤。

use crate::elevated_proto::Spawn;
#[cfg(windows)]
use crate::remote_pty::RemotePty;
use eframe::egui;
use feditor_core::i18n::t;
use feditor_core::tf;
use std::sync::mpsc;

/// 開好的管理員終端機：偽終端機與 shell 的程序編號。非 Windows 不可能有，用一個放不進東西的型別表示。
#[cfg(windows)]
pub type Remote = (RemotePty, u32);
#[cfg(not(windows))]
pub type Remote = std::convert::Infallible;

/// 管理員終端機開好了，或是失敗的原因。
pub type Outcome = Result<Remote, String>;

/// 一個進行中的要求。
pub struct Request {
    rx: mpsc::Receiver<Outcome>,
}

impl Request {
    /// 開始要求：馬上回傳，結果之後用 [`Request::poll`] 取。完成時會請畫面重畫一次。
    pub fn start(ctx: &egui::Context, spawn: Spawn) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = run(spawn);
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        Self { rx }
    }

    /// 有結果了就回傳（只會回傳一次）；還在等就是 `None`。
    pub fn poll(&self) -> Option<Outcome> {
        match self.rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(t("要求管理員權限的執行緒意外結束").to_owned()))
            }
        }
    }
}

#[cfg(not(windows))]
fn run(_spawn: Spawn) -> Outcome {
    Err(t("只有 Windows 支援以系統管理員身分開啟終端機").to_owned())
}

/// 等使用者按 UAC 的最長時間。
#[cfg(windows)]
const UAC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

#[cfg(windows)]
fn run(spawn: Spawn) -> Outcome {
    use crate::elevated_proto as proto;
    use std::time::Instant;
    use uds_windows::{UnixListener, UnixStream};

    let mut token = [0u8; proto::TOKEN_LEN];
    getrandom::fill(&mut token).map_err(|e| tf!("取不到系統的亂數：{e}", e = e))?;
    let token_text = proto::token_hex(&token);
    let path = std::env::temp_dir().join(format!("feditor-admin-{token_text}.sock"));
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}：{e}", path.display()))?;
    // 不論成功失敗，離開時都把 socket 檔刪掉（連上之後就不再需要這個檔案了）
    struct RemoveOnDrop(std::path::PathBuf);
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = RemoveOnDrop(path.clone());

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let params = format!(
        "{} \"{}\" {token_text}",
        crate::elevated_host::FLAG,
        path.display()
    );
    let process = runas(&exe, &params)?;

    // 在另一條執行緒等連線，這條執行緒一邊等一邊看 helper 還活著沒、有沒有等太久
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(listener.accept().map(|(stream, _)| stream));
    });
    let started = Instant::now();
    let unblock_accept = || {
        // accept 還卡著：自己連一下讓它醒來結束
        let _ = UnixStream::connect(&path);
    };
    let stream = loop {
        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(Ok(stream)) => break stream,
            Ok(Err(e)) => return Err(tf!("等 helper 連線時出錯：{e}", e = e)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if process.has_exited() {
                    unblock_accept();
                    return Err(t("管理員權限的 helper 在連上之前就結束了").to_owned());
                }
                if started.elapsed() > UAC_TIMEOUT {
                    process.terminate();
                    unblock_accept();
                    return Err(t("等了兩分鐘還沒有取得系統管理員權限").to_owned());
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(t("等 helper 連線的執行緒意外結束").to_owned());
            }
        }
    };
    // 連上之後，helper 的壽命由連線決定（連線斷了它就結束），不需要再留著它的程序控制代碼
    drop(process);
    RemotePty::attach(stream, &token, spawn).map_err(|e| e.to_string())
}

/// helper 的程序控制代碼，離開時關掉。
#[cfg(windows)]
struct Process(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
// SAFETY: 控制代碼只是個數字，這個型別只在建立它的那條執行緒用
unsafe impl Send for Process {}

#[cfg(windows)]
impl Process {
    fn has_exited(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: `self.0` 是有效的程序控制代碼；等待 0 毫秒只是查詢狀態
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }

    fn terminate(&self) {
        // SAFETY: `self.0` 是有效的程序控制代碼
        unsafe { windows_sys::Win32::System::Threading::TerminateProcess(self.0, 1) };
    }
}

#[cfg(windows)]
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: 只在這裡關一次
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// 用 `runas` 動詞啟動 `exe`（會彈出 UAC），不顯示視窗。
#[cfg(windows)]
fn runas(exe: &std::path::Path, params: &str) -> Result<Process, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
    let verb = wide(std::ffi::OsStr::new("runas"));
    let file = wide(exe.as_os_str());
    let params = wide(std::ffi::OsStr::new(params));
    // SAFETY: 結構清零之後只填用到的欄位；字串都以 0 結尾，呼叫期間一直有效
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_HIDE;
    // SAFETY: `info` 已經填好
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let e = std::io::Error::last_os_error();
        // 1223 = ERROR_CANCELLED：使用者在 UAC 按了「否」
        return Err(if e.raw_os_error() == Some(1223) {
            t("已取消：沒有取得系統管理員權限").to_owned()
        } else {
            tf!("無法要求系統管理員權限：{e}", e = e)
        });
    }
    if info.hProcess.is_null() {
        return Err(t("無法取得 helper 的程序").to_owned());
    }
    Ok(Process(info.hProcess))
}
