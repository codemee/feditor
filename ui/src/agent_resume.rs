//! AI Agent 復原：關掉程式時，終端機裡還在跑的 Agent（Claude Code、Codex…）記進工作階段，
//! 下次開啟時在還原的終端機裡自動執行「接續上次對話」的命令。
//!
//! 對應表存在設定資料夾的 `agents.conf`（沒有這個檔就用內建的），一行一筆，欄位用 Tab 隔開，`#` 開頭是註解：
//!
//! ```text
//! # 代號<Tab>程式名稱<Tab>復原命令
//! claude<Tab>claude|claude-code<Tab>claude --continue
//! ```
//!
//! - 程式名稱可以有好幾個，用 `|` 隔開，不分大小寫。比對的是行程的程式檔名（去掉 `.exe`、`.cmd`…），
//!   如果行程是 `node`、`python` 這類直譯器，就比對它執行的那支程式：`node_modules` 底下的套件名稱（含 `@範圍/`），
//!   或程式檔自己的檔名。所以 `node …\@openai\codex\bin\codex.js` 認得出是 codex，
//!   而 `python C:\專案\claude\a.py` 不會被誤認。
//! - 代號和內建的相同就取代內建的；復原命令留空表示停用那個內建的 Agent。
//! - 修改後要重開 FEditor 才會生效。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 對應表的一筆。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// 代號（記進工作階段檔裡的就是這個）。
    pub id: String,
    /// 要比對的程式名稱（小寫）。
    pub names: Vec<String>,
    /// 復原命令；空的表示停用。
    pub command: String,
}

/// 內建的對應表。
const BUILTIN: &str = "\
claude\tclaude|claude-code\tclaude --continue
codex\tcodex|codex-cli\tcodex resume --last
gemini\tgemini|gemini-cli\tgemini --resume
";

/// 會去執行別的程式檔的直譯器：它們自己的名字不算，要看它執行的是哪支程式。
const INTERPRETERS: &[&str] = &[
    "node", "bun", "deno", "npx", "pnpx", "bunx", "python", "python3", "pythonw", "py",
];

/// 解析對應表；格式不對的行略過。
pub fn parse(text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim_start().starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let (Some(id), Some(names), command) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let id = id.trim();
        let names: Vec<String> = names
            .split('|')
            .map(|n| n.trim().to_lowercase())
            .filter(|n| !n.is_empty())
            .collect();
        if id.is_empty() || names.is_empty() || id.chars().any(char::is_control) {
            continue;
        }
        out.push(Entry {
            id: id.to_owned(),
            names,
            command: command.unwrap_or("").trim().to_owned(),
        });
    }
    out
}

/// 內建加上使用者的：使用者的同代號取代內建的，順序是使用者的在前（先比對）。
/// 復原命令是空的（停用）不放進結果。
pub fn merge(user: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = user.clone();
    for e in parse(BUILTIN) {
        if !user.iter().any(|u| u.id == e.id) {
            out.push(e);
        }
    }
    out.retain(|e| !e.command.is_empty());
    out
}

/// 對應表檔案的位置。
pub fn path() -> Option<PathBuf> {
    crate::settings::config_dir().map(|d| d.join("feditor").join("agents.conf"))
}

/// 內建對應表的說明檔內容：`agents.conf` 不存在時，用它建立，讓使用者看得到格式與內建的項目。
fn template() -> String {
    format!(
        "# AI Agent 對應表：每行 代號<Tab>程式名稱<Tab>復原命令\n\
         # 程式名稱可用 | 隔開多個；代號和內建的相同就取代內建的，復原命令留空就是停用。\n\
         # 修改後要重新啟動 FEditor 才會生效。\n\
         #\n\
         # 下面是內建的項目（刪掉 # 號再修改就會取代內建的）：\n{}",
        BUILTIN
            .lines()
            .map(|l| format!("# {l}\n"))
            .collect::<String>()
    )
}

/// 確保 `agents.conf` 存在（沒有就建立說明用的範本），回傳它的路徑。
pub fn ensure_file() -> Result<PathBuf, String> {
    let path = path().ok_or("找不到設定資料夾")?;
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}：{e}", dir.display()))?;
        }
        std::fs::write(&path, template()).map_err(|e| format!("{}：{e}", path.display()))?;
    }
    Ok(path)
}

/// 讀取目前的對應表（內建加使用者的）。
pub fn load() -> Vec<Entry> {
    let user = path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse(&t))
        .unwrap_or_default();
    merge(user)
}

static TABLE: Mutex<Option<Arc<Vec<Entry>>>> = Mutex::new(None);

/// 目前使用的對應表（第一次用到才讀檔，之後沿用，所以修改 `agents.conf` 後要重開才生效）。
pub fn table() -> Arc<Vec<Entry>> {
    let mut guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(|| Arc::new(load())).clone()
}

/// 代號對應的復原命令。
pub fn command_for(id: &str) -> Option<String> {
    table()
        .iter()
        .find(|e| e.id == id)
        .map(|e| e.command.clone())
}

// ── 比對 ────────────────────────────────────────────

/// 把命令列切成字（雙引號、單引號內的空白不切）。
fn split_args(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in cmd.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            None => cur.push(c),
        }
    }
    if started || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 路徑的最後一段。
fn last_segment(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// 去掉副檔名（`.exe`、`.cmd`、`.js`…，可以疊好幾層）並轉小寫。
fn stem(name: &str) -> String {
    let mut s = name.to_lowercase();
    loop {
        let Some((base, ext)) = s.rsplit_once('.') else {
            return s;
        };
        if base.is_empty()
            || !matches!(
                ext,
                "exe" | "cmd" | "bat" | "ps1" | "js" | "mjs" | "cjs" | "sh" | "py" | "com"
            )
        {
            return s;
        }
        s = base.to_owned();
    }
}

/// 直譯器執行的程式檔會用到的名字：`node_modules` 底下的套件名稱（含 `@範圍/`），沒有的話是檔案自己的名字。
/// 也處理 `npx` 的套件參數（`@anthropic-ai/claude-code@latest`）。
fn script_names(arg: &str) -> Vec<String> {
    let segments: Vec<&str> = arg.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    let mut out = Vec::new();
    if let Some(i) = segments
        .iter()
        .rposition(|s| s.eq_ignore_ascii_case("node_modules"))
        && let Some(first) = segments.get(i + 1)
    {
        let pkg = if first.starts_with('@') {
            segments.get(i + 2).copied()
        } else {
            Some(*first)
        };
        if let Some(pkg) = pkg {
            out.push(pkg.to_lowercase());
        }
    }
    let last = last_segment(arg);
    out.push(stem(last));
    // `套件@版本`（npx 用的）：去掉版本再比一次
    if let Some((name, _)) = last.rsplit_once('@')
        && !name.is_empty()
    {
        out.push(name.to_lowercase());
    }
    out
}

/// 這個行程的命令列（`cmdline`；拿不到就用程式檔名 `name`）符合對應表的哪一筆。
pub fn match_process<'a>(table: &'a [Entry], name: &str, cmdline: Option<&str>) -> Option<&'a Entry> {
    let args = cmdline.map(split_args).unwrap_or_default();
    let program = args
        .first()
        .map(|a| stem(last_segment(a)))
        .unwrap_or_else(|| stem(last_segment(name)));
    let script = if INTERPRETERS.contains(&program.as_str()) {
        args.iter().skip(1).find(|a| !a.starts_with('-')).cloned()
    } else {
        None
    };
    let script_names = script.as_deref().map(script_names).unwrap_or_default();
    table.iter().find(|e| {
        e.names.contains(&program) || script_names.iter().any(|n| e.names.contains(n))
    })
}

/// 在程序清單 `procs`（程序編號、父程序編號、小寫檔名）裡，找 `root` 底下（不含它自己）有沒有對應表上的 Agent；
/// 由近到遠找，回傳第一個比對到的代號。`cmdline` 查一個程序的命令列。
pub fn find_agent(
    table: &[Entry],
    procs: &[(u32, u32, String)],
    root: u32,
    cmdline: impl Fn(u32) -> Option<String>,
) -> Option<String> {
    let mut level = vec![root];
    for _ in 0..8 {
        let mut next = Vec::new();
        for (pid, parent, name) in procs {
            if level.contains(parent) && *pid != root {
                if let Some(e) = match_process(table, name, cmdline(*pid).as_deref()) {
                    return Some(e.id.clone());
                }
                next.push(*pid);
            }
        }
        if next.is_empty() {
            return None;
        }
        level = next;
    }
    None
}

/// shell（程序 `shell_pid`）底下正在執行的 Agent 的代號；沒有就是 `None`。
pub fn detect(shell_pid: u32) -> Option<String> {
    if shell_pid == 0 {
        return None;
    }
    let table = table();
    if table.is_empty() {
        return None;
    }
    detect_in(&table, shell_pid)
}

#[cfg(windows)]
fn detect_in(table: &[Entry], shell_pid: u32) -> Option<String> {
    let procs = crate::terminal::process_list();
    find_agent(table, &procs, shell_pid, windows_cmdline)
}

/// Windows：問作業系統某個程序的命令列（`ProcessCommandLineInformation`，Windows 8.1 以後；只能看自己的程序）。
#[cfg(windows)]
fn windows_cmdline(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: *mut std::ffi::c_void,
            class: u32,
            info: *mut std::ffi::c_void,
            len: u32,
            returned: *mut u32,
        ) -> i32;
    }
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    // SAFETY: 控制代碼用完就關；緩衝區用 u64 陣列保證對齊，大小是系統第一次呼叫告訴我們的；
    // 開頭是 UNICODE_STRING（長度、最大長度、指向同一個緩衝區裡字串的指標），讀字串前檢查長度沒超出緩衝區。
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut needed = 0u32;
        NtQueryInformationProcess(
            handle,
            PROCESS_COMMAND_LINE_INFORMATION,
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
        let result = if needed == 0 || needed > 1 << 20 {
            None
        } else {
            let mut buf = vec![0u64; (needed as usize).div_ceil(8) + 1];
            let status = NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut needed,
            );
            if status < 0 {
                None
            } else {
                let length = *buf.as_ptr().cast::<u16>() as usize; // 位元組數
                let ptr = *buf.as_ptr().cast::<*const u16>().add(1);
                let start = buf.as_ptr() as usize;
                let end = start + buf.len() * 8;
                if ptr.is_null() || (ptr as usize) < start || (ptr as usize) + length > end {
                    None
                } else {
                    let units = std::slice::from_raw_parts(ptr, length / 2);
                    Some(String::from_utf16_lossy(units))
                }
            }
        };
        CloseHandle(handle);
        result
    }
}

/// Unix：`ps` 一次問出所有程序的（編號、父程序、命令列）。
#[cfg(unix)]
fn detect_in(table: &[Entry], shell_pid: u32) -> Option<String> {
    use std::collections::HashMap;
    let output = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,args="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut procs = Vec::new();
    let mut args: HashMap<u32, String> = HashMap::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(pid), Some(ppid)) = (
            it.next().and_then(|v| v.parse::<u32>().ok()),
            it.next().and_then(|v| v.parse::<u32>().ok()),
        ) else {
            continue;
        };
        let rest = line
            .trim_start()
            .splitn(3, char::is_whitespace)
            .nth(2)
            .unwrap_or("")
            .trim()
            .to_owned();
        let name = rest.split_whitespace().next().unwrap_or("").to_lowercase();
        procs.push((pid, ppid, name));
        args.insert(pid, rest);
    }
    find_agent(table, &procs, shell_pid, |pid| args.get(&pid).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Vec<Entry> {
        merge(Vec::new())
    }

    fn id_of(name: &str, cmdline: Option<&str>) -> Option<String> {
        match_process(&table(), name, cmdline).map(|e| e.id.clone())
    }

    #[test]
    fn native_programs_match_by_file_name() {
        assert_eq!(id_of("claude.exe", None).as_deref(), Some("claude"));
        assert_eq!(
            id_of(
                "claude.exe",
                Some(r#""C:\Users\me\.local\bin\claude.exe" --foo"#)
            )
            .as_deref(),
            Some("claude")
        );
        assert_eq!(id_of("CODEX.EXE", None).as_deref(), Some("codex"));
        assert_eq!(id_of("pwsh.exe", None), None);
        assert_eq!(id_of("claudette.exe", None), None, "只比整個名字");
    }

    #[test]
    fn interpreters_match_by_the_script_they_run() {
        let codex = r#"node C:\Users\me\AppData\Roaming\npm\node_modules\@openai\codex\bin\codex.js resume"#;
        assert_eq!(id_of("node.exe", Some(codex)).as_deref(), Some("codex"));
        let claude = r#""C:\Program Files\nodejs\node.exe" C:\npm\node_modules\@anthropic-ai\claude-code\cli.js"#;
        assert_eq!(id_of("node.exe", Some(claude)).as_deref(), Some("claude"));
        let gemini = "/usr/bin/node /usr/lib/node_modules/@google/gemini-cli/dist/index.js";
        assert_eq!(id_of("node", Some(gemini)).as_deref(), Some("gemini"));
        let npx = "npx -y @anthropic-ai/claude-code@latest";
        assert_eq!(id_of("npx.cmd", Some(npx)).as_deref(), Some("claude"));
    }

    #[test]
    fn a_folder_that_happens_to_be_named_after_an_agent_is_not_an_agent() {
        assert_eq!(id_of("python.exe", Some(r"python C:\專案\claude\a.py")), None);
        assert_eq!(id_of("node.exe", Some("node /home/me/codex/server.js")), None);
        assert_eq!(id_of("vim", Some("vim claude.txt")), None);
    }

    #[test]
    fn the_tree_is_searched_from_the_shell_down() {
        let procs = vec![
            (1, 0, "feditor.exe".to_owned()),
            (10, 1, "pwsh.exe".to_owned()),
            (11, 10, "conhost.exe".to_owned()),
            (12, 10, "node.exe".to_owned()),
            (13, 12, "claude.exe".to_owned()),
            (20, 1, "pwsh.exe".to_owned()),
            (21, 20, "codex.exe".to_owned()),
        ];
        let table = table();
        let none = |_| None;
        assert_eq!(find_agent(&table, &procs, 10, none).as_deref(), Some("claude"));
        assert_eq!(find_agent(&table, &procs, 20, none).as_deref(), Some("codex"));
        assert_eq!(find_agent(&table, &procs, 11, none), None);
        assert_eq!(find_agent(&table, &procs, 99, none), None);
    }

    #[test]
    fn the_shell_itself_is_never_an_agent() {
        let procs = vec![(10, 1, "claude.exe".to_owned())];
        assert_eq!(find_agent(&table(), &procs, 10, |_| None), None);
    }

    #[test]
    fn a_user_entry_replaces_a_builtin_one_and_an_empty_command_disables_it() {
        let user = parse(
            "# 註解\nclaude\tclaude\tclaude --resume\ncodex\tcodex\t\nmine\tmytool|my-tool\tmytool again\nbad line\n",
        );
        let merged = merge(user);
        let by = |id: &str| merged.iter().find(|e| e.id == id);
        assert_eq!(by("claude").unwrap().command, "claude --resume");
        assert!(by("codex").is_none(), "命令留空就是停用");
        assert_eq!(by("mine").unwrap().names, vec!["mytool", "my-tool"]);
        assert!(by("gemini").is_some(), "沒提到的內建項目保留");
    }

    /// 真的向作業系統問：測試程式自己的命令列、子程序的命令列，以及從 shell 往下找得到 Agent。
    #[cfg(windows)]
    #[test]
    fn the_real_command_line_of_a_child_process_is_readable_and_matched() {
        // 用 `cmd /c` 當 shell，底下跑一支叫 claude.exe 的程式（複製 ping.exe 改名）
        let dir = std::env::temp_dir().join(format!("feditor-agent-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("claude.exe");
        let ping = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap())
            .join("System32")
            .join("PING.EXE");
        std::fs::copy(ping, &fake).unwrap();
        use std::os::windows::process::CommandExt;
        let mut shell = std::process::Command::new("cmd")
            .raw_arg(format!("/c \"\"{}\" -n 20 127.0.0.1 >nul\"", fake.display()))
            .spawn()
            .unwrap();
        let mut found = None;
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            found = detect_in(&super::table(), shell.id());
            if found.is_some() {
                break;
            }
        }
        let own = windows_cmdline(std::process::id());
        let _ = shell.kill();
        let _ = shell.wait();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(own.is_some_and(|c| !c.is_empty()), "讀得到自己的命令列");
        assert_eq!(found.as_deref(), Some("claude"));
    }

    #[test]
    fn quoted_arguments_stay_in_one_piece() {
        assert_eq!(
            split_args(r#""C:\Program Files\a b.exe" x 'y z' """#),
            vec![r"C:\Program Files\a b.exe", "x", "y z", ""]
        );
    }
}
