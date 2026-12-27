#![windows_subsystem = "windows"]
// 實驗用：假的預設終端機。記下是誰、以什麼權限收到了交過來的程式。
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::windows::io::*;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::core::*;

const DIR: &str = r"C:\defterm\";
fn log(s: &str) {
    let line = format!("  [probe {} il={}] {s}\r\n", std::process::id(), il(unsafe { GetCurrentProcess() }));
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(format!("{DIR}log.txt")) {
        let _ = f.write_all(line.as_bytes());
    }
}
fn il(p: HANDLE) -> String {
    unsafe {
        let mut t = HANDLE::default();
        if let Err(e) = OpenProcessToken(p, TOKEN_QUERY, &mut t) { return format!("?{:x}", e.code().0); }
        let mut b = [0u64; 16];
        let mut n = 0;
        if GetTokenInformation(t, TokenIntegrityLevel, Some(b.as_mut_ptr() as _), 128, &mut n).is_err() { return "?".into(); }
        let l = &*(b.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        match *GetSidSubAuthority(l.Label.Sid, 0) { 0x3000 => "HIGH".into(), 0x2000 => "MEDIUM".into(), x => format!("{x:x}") }
    }
}
fn image(p: HANDLE) -> String {
    let mut b = [0u16; 1024]; let mut n = 1024;
    match unsafe { QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n) } {
        Ok(()) => String::from_utf16_lossy(&b[..n as usize]), Err(e) => format!("?{:x}", e.code().0) }
}

#[interface("6F23DA90-15C5-4203-9DB0-64E73F1B1B00")]
unsafe trait IHandoff3: IUnknown {
    unsafe fn establish(&self, input: *mut HANDLE, output: *mut HANDLE, signal: HANDLE, reference: HANDLE, server: HANDLE, client: HANDLE, startup: *const u8) -> HRESULT;
}
static COUNT: AtomicU32 = AtomicU32::new(0);
#[implement(IHandoff3)]
struct Term;
fn dup(h: HANDLE) -> OwnedHandle { unsafe { BorrowedHandle::borrow_raw(h.0) }.try_clone_to_owned().unwrap() }
/// 讀寫一輪，證明畫面和鍵盤都通。
fn talk(mut input: PipeWriter, mut output: PipeReader, mut signal: std::fs::File, tag: &str) {
    let _ = signal.write_all(&[1, 0, 1, 0]);
    let _ = signal.write_all(&[8, 0, 100, 0, 30, 0]);
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || { let mut b = [0u8; 8192]; while let Ok(n) = output.read(&mut b) { if n == 0 || tx.send(b[..n].to_vec()).is_err() { break } } });
    std::thread::sleep(Duration::from_millis(1500));
    let _ = input.write_all(b"set /a 1200+34 & whoami /groups | findstr Label\r");
    let end = Instant::now() + Duration::from_secs(4);
    let mut all = vec![];
    while let Ok(d) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) { all.extend(d) }
    let s = String::from_utf8_lossy(&all);
    log(&format!("{tag}: {} bytes, typed-command-ran={} client-says-high={} client-says-medium={}", all.len(), s.contains("1234"), s.contains("High Mandatory"), s.contains("Medium Mandatory")));
}
impl IHandoff3_Impl for Term_Impl {
    unsafe fn establish(&self, input: *mut HANDLE, output: *mut HANDLE, signal: HANDLE, reference: HANDLE, _s: HANDLE, client: HANDLE, _st: *const u8) -> HRESULT {
        log(&format!("HANDOFF client={} client_il={}", image(client), il(client)));
        let (ti, i) = std::io::pipe().unwrap();
        let (o, to) = std::io::pipe().unwrap();
        let (sig, rf) = (dup(signal), dup(reference));
        unsafe { *input = HANDLE(ti.into_raw_handle()); *output = HANDLE(to.into_raw_handle()); }
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            if let Some(pid) = std::fs::read_to_string(format!("{DIR}bridge.pid")).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
                // 提權的這一邊只做一件事：把管道複製進一般權限的 FEditor，然後結束
                unsafe {
                    let p = OpenProcess(PROCESS_DUP_HANDLE, false, pid).unwrap();
                    let send = |h: RawHandle| { let mut out = HANDLE::default(); DuplicateHandle(GetCurrentProcess(), HANDLE(h), p, &mut out, 0, false, DUPLICATE_SAME_ACCESS).unwrap(); out.0 as usize };
                    let v = [send(i.as_raw_handle()), send(o.as_raw_handle()), send(sig.as_raw_handle())];
                    let _ = std::fs::write(format!("{DIR}bridge.tmp"), format!("{} {} {}", v[0], v[1], v[2]));
                    let _ = std::fs::rename(format!("{DIR}bridge.tmp"), format!("{DIR}bridge.txt"));
                }
                std::thread::sleep(Duration::from_millis(500));
                log("bridge: handles duplicated into medium process, elevated side exits");
                std::process::exit(0);
            }
            drop(rf);
            talk(i, o, sig.into(), "direct");
            COUNT.store(100, SeqCst);
        });
        S_OK
    }
}
#[implement(IClassFactory)]
struct Factory;
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, _: Ref<'_, IUnknown>, iid: *const GUID, obj: *mut *mut core::ffi::c_void) -> Result<()> {
        let t: IHandoff3 = Term.into(); unsafe { t.query(iid, obj) }.ok()
    }
    fn LockServer(&self, _: BOOL) -> Result<()> { Ok(()) }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| s.as_str()) {
        Some("serve") => {
            log(&format!("server start args={:?}", &a[1..]));
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
                let f: IClassFactory = Factory.into();
                let id = GUID::from_u128(u128::from_str_radix(&a[2].replace('-', ""), 16).unwrap());
                match CoRegisterClassObject(&id, &f, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) { Ok(_) => {} Err(e) => log(&format!("register failed {e}")) }
                let t = Instant::now();
                while t.elapsed() < Duration::from_secs(14) && COUNT.load(SeqCst) < 100 { std::thread::sleep(Duration::from_millis(50)) }
            }
        }
        // 一般權限的 FEditor 那一端
        Some("bridge") => {
            let _ = std::fs::write(format!("{DIR}bridge.pid"), std::process::id().to_string());
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(12) {
                if let Ok(s) = std::fs::read_to_string(format!("{DIR}bridge.txt")) {
                    let v: Vec<usize> = s.split(' ').map(|x| x.trim().parse().unwrap()).collect();
                    unsafe { talk(PipeWriter::from_raw_handle(v[0] as _), PipeReader::from_raw_handle(v[1] as _), std::fs::File::from_raw_handle(v[2] as _), "bridged-in-medium") }
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            log("bridge: nothing arrived");
        }
        // medium <命令列>：拿掉管理員身分、降到一般權限再啟動，等於使用者平常雙按
        Some("medium") => unsafe {
            let mut t = HANDLE::default(); OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut t).unwrap();
            let mut d = HANDLE::default(); CreateRestrictedToken(t, LUA_TOKEN, None, None, None, &mut d).unwrap();
            let mut sid = PSID::default(); ConvertStringSidToSidW(w!("S-1-16-8192"), &mut sid).unwrap();
            let l = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0x20 } };
            SetTokenInformation(d, TokenIntegrityLevel, &l as *const _ as _, size_of_val(&l) as u32 + GetLengthSid(sid)).unwrap();
            let mut c: Vec<u16> = a[2].encode_utf16().chain(Some(0)).collect();
            let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
            let mut pi = PROCESS_INFORMATION::default();
            match CreateProcessAsUserW(Some(d), None, Some(PWSTR(c.as_mut_ptr())), None, None, false, CREATE_NEW_CONSOLE, None, w!("C:\\defterm"), &si, &mut pi) {
                Ok(()) => log(&format!("started medium program, il={}", il(pi.hProcess))), Err(e) => log(&format!("medium start failed {e}")) }
        },
        // 這個程序的權杖是不是 UAC 拆出來的（1＝沒有拆，2＝提升後的那一半，3＝一般的那一半）
        Some("who") => unsafe {
            let mut t = HANDLE::default(); OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).unwrap();
            let (mut e, mut n) = (0u32, 0);
            GetTokenInformation(t, TokenElevationType, Some(&mut e as *mut _ as _), 4, &mut n).unwrap();
            log(&format!("{} elevation_type={e}", a[2]));
        },
        // 直接問 COM：這個程序建不建得出 OpenConsole 的交接類別
        Some("create") => unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let id = GUID::from_u128(u128::from_str_radix(&a[3].replace('-', ""), 16).unwrap());
            let r: Result<IUnknown> = CoCreateInstance(&id, None, CLSCTX_LOCAL_SERVER);
            // IConsoleHandoff：要有介面轉接元件才拿得到
            const ICONSOLE: GUID = GUID::from_u128(0xE686C757_9A35_4A1C_B3CE_0BCC8B5C69F4);
            let q = r.as_ref().map(|u| { let mut p = std::ptr::null_mut(); u.query(&ICONSOLE, &mut p) });
            log(&format!("{} create={:?} IConsoleHandoff={q:?}", a[2], r.as_ref().map(|_| "ok").map_err(|e| e.code())));
        },
        _ => {}
    }
}
