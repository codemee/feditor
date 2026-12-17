//! 管理員終端機的 helper（Windows 專用）。
//!
//! FEditor 用 UAC 以系統管理員身分啟動自己（`feditor.exe --elevated-host <socket 路徑> <一次性代碼>`），
//! 這個程序不開視窗：它連回 FEditor 開好的本機 socket，證明自己是剛才被啟動的那個 helper（送出一次性代碼），
//! 收到要開的 shell 之後，在**自己這邊**開 ConPTY 和 shell（所以 shell 是管理員權限），
//! 再把輸入、視窗大小從 socket 轉給 shell，把 shell 的輸出原樣轉回去。傳輸格式見 [`crate::elevated_proto`]。
//!
//! 這個程序只做這件事：只連一次、不聽任何連線、不接受命令字串以外的要求。連線斷了（FEditor 關掉、
//! 終端機被關閉）就結束；shell 放在 Job 物件裡，設了「Job 關閉就殺掉裡面所有程序」，所以 helper 一結束，
//! shell 和它開的程式都會跟著結束，不會留下沒有人管的管理員程序。

use crate::elevated_proto::{self as proto, Message, Size, Spawn};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::mem;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use uds_windows::UnixStream;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, S_OK};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::{s, w};

/// 命令列上用來認出「這是 helper 模式」的參數。不寫進說明：使用者不會自己打它。
pub const FLAG: &str = "--elevated-host";

/// `feditor.exe --elevated-host <socket 路徑> <一次性代碼（32 個十六進位字元）>` 的進入點。回傳程式的結束碼。
pub fn run(mut args: impl Iterator<Item = OsString>) -> i32 {
    let (Some(path), Some(token), None) = (args.next(), args.next(), args.next()) else {
        return 2;
    };
    let Some(token) = token.to_str().and_then(proto::parse_token_hex) else {
        return 2;
    };
    let stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(_) => return 3,
    };
    match serve(stream, token) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// 一個 shell 的整個生命：握手、開 shell、轉送，到 shell 結束或連線斷掉為止。
pub fn serve(mut stream: UnixStream, token: [u8; proto::TOKEN_LEN]) -> io::Result<()> {
    proto::write_message(&mut stream, &Message::Hello(token))?;
    let spawn = match proto::read_message(&mut stream)? {
        Some(Message::Spawn(s)) => s,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "第一個訊息應該是 Spawn",
            ));
        }
    };
    let child = match Child::spawn(&spawn) {
        Ok(c) => c,
        Err(e) => {
            let _ = proto::write_message(&mut stream, &Message::Failed(e.to_string()));
            return Err(e);
        }
    };
    let Child {
        hpc,
        api,
        process,
        pid,
        job: _job,
        mut input,
        mut output,
    } = child;
    // shell 開好了：把它的程序編號告訴 FEditor（FEditor 要查它底下有沒有程式在跑）
    proto::write_message(&mut stream, &Message::Started(pid))?;

    // 等 shell 結束：先把結束碼交出去，再關偽終端機（關的時候輸出管道一定要有人在讀，讀取執行緒一直在讀）
    let (code_tx, code_rx) = mpsc::channel::<u32>();
    {
        let hpc = hpc.clone();
        std::thread::spawn(move || {
            let mut code = 0u32;
            // SAFETY: `process` 是這個執行緒獨自擁有的有效程序控制代碼，用完就關
            unsafe {
                let handle = process.get();
                WaitForSingleObject(handle, INFINITE);
                GetExitCodeProcess(handle, &mut code);
                CloseHandle(handle);
            }
            let _ = code_tx.send(code);
            let handle = hpc.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(h) = handle {
                // SAFETY: `h` 是還沒關過的偽終端機（拿出來之後別的地方就看不到它了）
                unsafe { (api.close)(h) };
            }
        });
    }

    // shell 的輸出 → FEditor。連線斷了還是要一直讀（不讀，關偽終端機會卡住）
    // 兩條執行緒（輸出、輸入）誰先結束都通知 `serve`，不靠 socket 的 shutdown 去叫醒另一條：
    // 在 Windows 的 AF_UNIX 上，從複製出來的控制代碼關閉，不保證能叫醒另一條正在讀的執行緒
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let finished = Arc::new(AtomicBool::new(false));
    let reader = {
        let mut writer = stream.try_clone()?;
        let finished = finished.clone();
        let done_tx = done_tx.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            let mut connected = true;
            loop {
                match output.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if connected
                            && proto::write_message(&mut writer, &Message::Output(buf[..n].to_vec()))
                                .is_err()
                        {
                            connected = false;
                        }
                    }
                }
            }
            let code = code_rx.recv().ok();
            let _ = proto::write_message(&mut writer, &Message::Exited(code));
            finished.store(true, Ordering::SeqCst);
            let _ = done_tx.send(());
        })
    };

    // FEditor → shell：在自己的執行緒讀。連線斷了、或寫不進 shell，就通知 `serve` 可以結束了
    std::thread::spawn(move || {
        loop {
            match proto::read_message(&mut stream) {
                Ok(Some(Message::Input(bytes))) => {
                    if input.write_all(&bytes).is_err() {
                        break;
                    }
                }
                Ok(Some(Message::Resize(size))) => {
                    if let Some(h) = *hpc.lock().unwrap_or_else(|e| e.into_inner()) {
                        // SAFETY: 持有鎖的時候，偽終端機不會被別的執行緒關掉
                        unsafe { (api.resize)(h, coord(size)) };
                    }
                }
                Ok(Some(_)) => {} // helper 不該收到的類型：忽略
                Ok(None) | Err(_) => break,
            }
        }
        let _ = done_tx.send(());
    });

    let _ = done_rx.recv();
    // 輸出那邊已經送完結束訊息就等它收尾；連線先斷掉的話直接返回：
    // 程序結束時 Job 物件關閉，shell 跟著被殺
    if finished.load(Ordering::SeqCst) {
        let _ = reader.join();
    }
    Ok(())
}

fn coord(size: Size) -> COORD {
    COORD {
        X: size.cols.clamp(1, i16::MAX as u16) as i16,
        Y: size.lines.clamp(1, i16::MAX as u16) as i16,
    }
}

type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> i32;
type CloseFn = unsafe extern "system" fn(HPCON);

/// 偽終端機的函式：優先用隨附的新版 `conpty.dll`（見 [`crate::conpty`]），沒有就用系統內建的。
#[derive(Clone, Copy)]
struct Api {
    create: CreateFn,
    resize: ResizeFn,
    close: CloseFn,
}

impl Api {
    fn load() -> Self {
        crate::conpty::ensure_installed();
        type Loaded = unsafe extern "system" fn() -> isize;
        // SAFETY: 只用 `GetProcAddress` 取得的函式，簽章和 ConPTY 的文件一致
        unsafe {
            let module = LoadLibraryW(w!("conpty.dll"));
            if !module.is_null() {
                if let (Some(create), Some(resize), Some(close)) = (
                    GetProcAddress(module, s!("CreatePseudoConsole")),
                    GetProcAddress(module, s!("ResizePseudoConsole")),
                    GetProcAddress(module, s!("ClosePseudoConsole")),
                ) {
                    return Self {
                        create: mem::transmute::<Loaded, CreateFn>(create),
                        resize: mem::transmute::<Loaded, ResizeFn>(resize),
                        close: mem::transmute::<Loaded, CloseFn>(close),
                    };
                }
            }
            Self {
                create: mem::transmute::<*const (), CreateFn>(CreatePseudoConsole as *const ()),
                resize: mem::transmute::<*const (), ResizeFn>(ResizePseudoConsole as *const ()),
                close: mem::transmute::<*const (), CloseFn>(ClosePseudoConsole as *const ()),
            }
        }
    }
}

/// 可以在執行緒間搬動的控制代碼。
#[derive(Clone, Copy)]
struct SendHandle(HANDLE);
// SAFETY: 控制代碼只是個數字，誰拿著都不會有執行緒安全的問題；何時關閉由擁有者負責
unsafe impl Send for SendHandle {}
impl SendHandle {
    /// 取出控制代碼。一定要經過這個方法：閉包直接用 `.0` 只會搬走裡面的指標，而指標不能跨執行緒。
    fn get(self) -> HANDLE {
        self.0
    }
}

struct Child {
    /// 偽終端機；被關掉（shell 結束）之後是 `None`。
    hpc: Arc<Mutex<Option<HPCON>>>,
    api: Api,
    process: SendHandle,
    pid: u32,
    /// 關閉時殺掉裡面所有程序的 Job 物件：這個 helper 結束，shell 就跟著結束。
    job: JobHandle,
    input: std::io::PipeWriter,
    output: std::io::PipeReader,
}

struct JobHandle(HANDLE);
impl Drop for JobHandle {
    fn drop(&mut self) {
        // SAFETY: 只在這裡關一次；Job 設了 KILL_ON_JOB_CLOSE，關掉就殺掉裡面的程序
        unsafe { CloseHandle(self.0) };
    }
}

impl Child {
    fn spawn(spawn: &Spawn) -> io::Result<Self> {
        let api = Api::load();
        let (in_read, input) = std::io::pipe()?;
        let (output, out_write) = std::io::pipe()?;
        let mut hpc: HPCON = 0;
        // SAFETY: 兩個控制代碼都有效；偽終端機建好之後它自己會複製，這裡的副本可以關
        let result = unsafe {
            (api.create)(
                coord(spawn.size),
                in_read.as_raw_handle() as HANDLE,
                out_write.as_raw_handle() as HANDLE,
                0,
                &mut hpc,
            )
        };
        drop(in_read);
        drop(out_write);
        if result != S_OK {
            return Err(io::Error::other(format!(
                "CreatePseudoConsole 失敗（0x{:08x}）",
                result as u32
            )));
        }
        match Self::start_process(spawn, hpc, api, input, output) {
            Ok(child) => Ok(child),
            Err(e) => {
                // SAFETY: 偽終端機剛建好，沒有程序連在上面
                unsafe { (api.close)(hpc) };
                Err(e)
            }
        }
    }

    fn start_process(
        spawn: &Spawn,
        hpc: HPCON,
        api: Api,
        input: std::io::PipeWriter,
        output: std::io::PipeReader,
    ) -> io::Result<Self> {
        // 屬性清單：只有一項，把偽終端機交給新的程序
        let mut size = 0usize;
        // SAFETY: 第一次呼叫只是問需要多大的緩衝，照文件會失敗並回報大小
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size) };
        // 用 usize 陣列確保對齊
        let mut attr = vec![0usize; size.div_ceil(mem::size_of::<usize>())];
        let attr_list = attr.as_mut_ptr() as *mut std::ffi::c_void;
        // SAFETY: `attr` 夠大且活到 `DeleteProcThreadAttributeList` 之後
        unsafe {
            if InitializeProcThreadAttributeList(attr_list, 1, 0, &mut size) == 0 {
                return Err(io::Error::last_os_error());
            }
            if UpdateProcThreadAttribute(
                attr_list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                hpc as *mut std::ffi::c_void,
                mem::size_of::<HPCON>(),
                ptr::null_mut(),
                ptr::null_mut(),
            ) == 0
            {
                let e = io::Error::last_os_error();
                DeleteProcThreadAttributeList(attr_list);
                return Err(e);
            }
        }

        let mut startup: STARTUPINFOEXW = unsafe { mem::zeroed() };
        startup.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
        // 不讓新程序繼承這個程序的標準控制代碼
        startup.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
        startup.lpAttributeList = attr_list;

        // 命令列：程式加參數，參數原樣接上（和一般終端機開 shell 的方式一致）
        let mut cmdline = wide(&command_line(spawn));
        let cwd = spawn.cwd.as_deref().map(wide);
        let env = env_block(&spawn.env);
        let mut info: PROCESS_INFORMATION = unsafe { mem::zeroed() };
        // 先暫停，放進 Job 之後才讓它跑：它還沒開出別的程序，不會有漏網的
        // SAFETY: 所有指標都指向呼叫期間有效的資料
        let created = unsafe {
            CreateProcessW(
                ptr::null(),
                cmdline.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                env.as_ptr() as *const _,
                cwd.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
                &startup.StartupInfo as *const STARTUPINFOW,
                &mut info,
            )
        };
        let create_error = (created == 0).then(io::Error::last_os_error);
        // SAFETY: 屬性清單已經不需要了
        unsafe { DeleteProcThreadAttributeList(attr_list) };
        if let Some(e) = create_error {
            return Err(e);
        }

        let job = match make_job(info.hProcess) {
            Ok(job) => job,
            Err(e) => {
                // SAFETY: 程序還在暫停狀態，直接結束它並關掉控制代碼
                unsafe {
                    windows_sys::Win32::System::Threading::TerminateProcess(info.hProcess, 1);
                    CloseHandle(info.hThread);
                    CloseHandle(info.hProcess);
                }
                return Err(e);
            }
        };
        // SAFETY: `hThread` 是剛建好、還暫停的主執行緒
        unsafe {
            ResumeThread(info.hThread);
            CloseHandle(info.hThread);
        }
        Ok(Self {
            hpc: Arc::new(Mutex::new(Some(hpc))),
            api,
            process: SendHandle(info.hProcess),
            pid: info.dwProcessId,
            job,
            input,
            output,
        })
    }
}

/// 建立「關閉就殺掉裡面所有程序」的 Job，並把 `process` 放進去。
fn make_job(process: HANDLE) -> io::Result<JobHandle> {
    // SAFETY: 標準的 Job 物件用法；失敗時關掉剛建的 Job
    unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = JobHandle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const _,
            mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
            || AssignProcessToJobObject(job.0, process) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain(Some(0)).collect()
}

fn command_line(spawn: &Spawn) -> String {
    // 程式路徑有空白（C:\Program Files\…）又沒有自己加引號時補上，不然會被當成程式加參數
    let program = &spawn.program;
    let mut line = if program.contains([' ', '\t']) && !program.starts_with('"') {
        format!("\"{program}\"")
    } else {
        program.clone()
    };
    for arg in &spawn.args {
        line.push(' ');
        line.push_str(arg);
    }
    line
}

/// 環境變數區塊：要求裡指定的優先，其餘沿用這個程序的環境。名稱不分大小寫，重複的只留第一個。
fn env_block(custom: &[(String, String)]) -> Vec<u16> {
    let mut block = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |key: &OsStr, value: &OsStr| {
        if seen.insert(key.to_ascii_uppercase()) {
            block.extend(key.encode_wide());
            block.push('=' as u16);
            block.extend(value.encode_wide());
            block.push(0);
        }
    };
    for (k, v) in custom {
        add(OsStr::new(k), OsStr::new(v));
    }
    for (k, v) in std::env::vars_os() {
        add(&k, &v);
    }
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use uds_windows::UnixListener;

    fn size() -> Size {
        Size {
            cols: 100,
            lines: 30,
            cell_width: 8,
            cell_height: 16,
        }
    }

    /// 當 FEditor 那一端：開 socket、等 helper（在另一條執行緒跑）連上、驗證代碼。
    fn start_host() -> (UnixStream, std::thread::JoinHandle<io::Result<()>>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let token = [9u8; proto::TOKEN_LEN];
        let host = std::thread::spawn(move || serve(UnixStream::connect(&path).unwrap(), token));
        let (mut conn, _) = listener.accept().unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        match proto::read_message(&mut conn).unwrap() {
            Some(Message::Hello(t)) => assert!(proto::tokens_match(&t, &token)),
            other => panic!("第一個訊息應該是 Hello：{other:?}"),
        }
        (conn, host, dir)
    }

    fn spawn_msg(program: &str, args: &[&str]) -> Message {
        Message::Spawn(Spawn {
            program: program.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            cwd: None,
            env: vec![("FEDITOR_HOST_TEST".into(), "yes".into())],
            size: size(),
        })
    }

    /// 一直讀到 `Exited` 或 `Failed`：回傳收到的全部輸出，與最後那個訊息。
    fn collect(conn: &mut UnixStream) -> (String, Message) {
        let mut out = Vec::new();
        loop {
            match proto::read_message(conn).expect("讀訊息") {
                Some(Message::Output(b)) => out.extend(b),
                Some(Message::Started(pid)) => assert_ne!(pid, 0),
                Some(last @ (Message::Exited(_) | Message::Failed(_))) => {
                    return (String::from_utf8_lossy(&out).into_owned(), last);
                }
                other => panic!("不該收到：{other:?}"),
            }
        }
    }

    #[test]
    fn a_command_runs_and_its_output_and_exit_code_come_back() {
        let (mut conn, host, _dir) = start_host();
        proto::write_message(&mut conn, &spawn_msg("cmd", &["/c", "echo", "host-ok-1", "&", "exit", "7"]))
            .unwrap();
        let (out, last) = collect(&mut conn);
        assert!(out.contains("host-ok-1"), "輸出：{out:?}");
        assert_eq!(last, Message::Exited(Some(7)));
        host.join().unwrap().unwrap();
    }

    #[test]
    fn typed_input_reaches_the_shell_and_the_environment_is_passed() {
        let (mut conn, host, _dir) = start_host();
        proto::write_message(&mut conn, &spawn_msg("cmd", &[])).unwrap();
        proto::write_message(&mut conn, &Message::Resize(Size { cols: 90, ..size() })).unwrap();
        proto::write_message(
            &mut conn,
            &Message::Input(b"echo typed-%FEDITOR_HOST_TEST%-2\r".to_vec()),
        )
        .unwrap();
        proto::write_message(&mut conn, &Message::Input(b"exit\r".to_vec())).unwrap();
        let (out, last) = collect(&mut conn);
        assert!(out.contains("typed-yes-2"), "輸出：{out:?}");
        assert_eq!(last, Message::Exited(Some(0)));
        host.join().unwrap().unwrap();
    }

    #[test]
    fn a_program_that_cannot_start_is_reported_as_failed() {
        let (mut conn, host, _dir) = start_host();
        proto::write_message(&mut conn, &spawn_msg("no-such-program-feditor-xyz", &[])).unwrap();
        let (_, last) = collect(&mut conn);
        assert!(matches!(last, Message::Failed(why) if !why.is_empty()));
        assert!(host.join().unwrap().is_err());
    }

    #[test]
    fn closing_the_connection_ends_the_helper_and_its_shell() {
        let (mut conn, host, _dir) = start_host();
        proto::write_message(&mut conn, &spawn_msg("cmd", &[])).unwrap();
        // 等它開始輸出（shell 真的起來了）
        loop {
            if let Some(Message::Output(_)) = proto::read_message(&mut conn).unwrap() {
                break;
            }
        }
        drop(conn);
        host.join().unwrap().unwrap();
    }

    #[test]
    fn a_program_path_with_spaces_is_quoted_once() {
        let line = |program: &str, args: &[&str]| {
            command_line(&Spawn {
                program: program.into(),
                args: args.iter().map(|a| (*a).to_owned()).collect(),
                cwd: None,
                env: vec![],
                size: size(),
            })
        };
        assert_eq!(line("pwsh.exe", &["-NoLogo"]), "pwsh.exe -NoLogo");
        assert_eq!(
            line(r"C:\Program Files\PowerShell\7\pwsh.exe", &["-NoLogo"]),
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo"#
        );
        assert_eq!(
            line(r#""C:\a b\x.exe""#, &[]),
            r#""C:\a b\x.exe""#,
            "已經有引號就不再加"
        );
    }

    #[test]
    fn the_command_line_arguments_are_checked() {
        assert_eq!(run(std::iter::empty()), 2);
        let two = ["x", "y"].map(OsString::from);
        assert_eq!(run(two.into_iter()), 2, "代碼格式不對");
        let token = proto::token_hex(&[1; proto::TOKEN_LEN]);
        let missing = ["Z:\\no\\such\\feditor.sock".to_owned(), token.clone()].map(OsString::from);
        assert_eq!(run(missing.into_iter()), 3, "連不上 socket");
        let extra = ["a".to_owned(), token, "extra".to_owned()].map(OsString::from);
        assert_eq!(run(extra.into_iter()), 2, "多出參數");
    }
}
