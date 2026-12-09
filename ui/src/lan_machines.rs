//! 區網訊息的通訊錄：這台機器自己的識別碼，以及已經配對過的機器（識別碼、名稱、共用金鑰）。
//!
//! 存成設定資料夾裡的 `lan_machines.conf`（純文字，一行一筆，欄位用 Tab 隔開，權限 0600）：
//! ```text
//! self<TAB><這台的識別碼>
//! machine<TAB><識別碼><TAB><名稱><TAB><金鑰><TAB><配對時間（秒）>
//! ```
//! **不記位址**：送的時候用 `--host` 指定對方，連上去之後對方報上自己的識別碼，再用識別碼查金鑰（見 `lan.rs`）。
//! FEditor 執行中、命令列的 `feditor pair`／`feditor machines` 都直接讀寫這個檔案，所以每次用到都重新讀，
//! 命令列移除一台機器，下一個連線就立刻不通過。

use std::path::{Path, PathBuf};

/// 一台配對過的機器。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    /// 對方的識別碼（它第一次使用區網功能時產生的 16 個十六進位字元）。
    pub id: String,
    /// 這台替對方取的名稱（來源前綴與 `feditor machines` 用；不是位址）。
    pub name: String,
    /// 和這台機器共用的金鑰（配對時產生，20 個英數字）。
    pub secret: String,
    /// 配對的時間（Unix 秒）。
    pub paired_at: u64,
}

/// 通訊錄。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    /// 這台自己的識別碼；還沒產生過是空字串。
    pub self_id: String,
    pub machines: Vec<Machine>,
}

/// 名稱能用的長度（字元數）。
const MAX_NAME: usize = 40;

/// 名稱：去掉前後空白後 1 到 40 個字元，不含控制字元（Tab、換行…）。回傳整理過的名稱。
pub fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(format!(
            "機器名稱要 1 到 {MAX_NAME} 個字元，不能有 Tab 或換行：{name:?}"
        ));
    }
    Ok(name.to_owned())
}

/// 識別碼、金鑰的格式檢查（只收英數字，避免寫進檔案時破壞格式）。
fn token_ok(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl Book {
    /// 設定資料夾裡的預設位置；取不到使用者設定目錄時是 `None`。
    pub fn default_path() -> Option<PathBuf> {
        crate::settings::config_dir().map(|d| d.join("feditor").join("lan_machines.conf"))
    }

    pub fn parse(text: &str) -> Self {
        let mut book = Book::default();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["self", id] if token_ok(id) => book.self_id = (*id).to_owned(),
                ["machine", id, name, secret, at] if token_ok(id) && token_ok(secret) => {
                    if let Ok(name) = clean_name(name) {
                        book.machines.push(Machine {
                            id: (*id).to_owned(),
                            name,
                            secret: (*secret).to_owned(),
                            paired_at: at.parse().unwrap_or(0),
                        });
                    }
                }
                _ => {}
            }
        }
        book
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if !self.self_id.is_empty() {
            text.push_str(&format!("self\t{}\n", self.self_id));
        }
        for m in &self.machines {
            text.push_str(&format!(
                "machine\t{}\t{}\t{}\t{}\n",
                m.id, m.name, m.secret, m.paired_at
            ));
        }
        text
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// 先寫暫存檔再改名（讀的人不會讀到寫到一半的檔案），Unix 上權限 0600（裡面有金鑰）。
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}：{e}", dir.display()))?;
        }
        let tmp = path.with_extension("conf.tmp");
        std::fs::write(&tmp, self.to_text()).map_err(|e| format!("{}：{e}", tmp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, path).map_err(|e| format!("{}：{e}", path.display()))
    }

    pub fn find_by_id(&self, id: &str) -> Option<&Machine> {
        self.machines.iter().find(|m| m.id == id)
    }

    /// 用名稱找（不分大小寫）。
    pub fn find_by_name(&self, name: &str) -> Option<&Machine> {
        let name = name.trim();
        self.machines
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name) || m.name == name)
    }

    /// 這個名稱還沒人用，就原樣回傳；已經被**別的**機器用了就加 `-2`、`-3`…。
    pub fn free_name(&self, wanted: &str, except_id: &str) -> String {
        let taken = |n: &str| {
            self.machines
                .iter()
                .any(|m| m.id != except_id && m.name.eq_ignore_ascii_case(n))
        };
        if !taken(wanted) {
            return wanted.to_owned();
        }
        (2..)
            .map(|i| format!("{wanted}-{i}"))
            .find(|n| !taken(n))
            .expect("一定找得到沒人用的名稱")
    }

    /// 加入或更新（同識別碼就覆蓋，重新配對時用）。
    pub fn upsert(&mut self, machine: Machine) {
        match self.machines.iter_mut().find(|m| m.id == machine.id) {
            Some(slot) => *slot = machine,
            None => self.machines.push(machine),
        }
    }

    /// 移除名稱是 `name` 的機器；回傳有沒有移除。
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.machines.len();
        let name = name.trim().to_owned();
        self.machines
            .retain(|m| !(m.name == name || m.name.eq_ignore_ascii_case(&name)));
        self.machines.len() != before
    }

    /// 改名；新名稱已經被別台用了、舊名稱不存在都是錯誤。
    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = clean_name(new)?;
        let id = self
            .find_by_name(old)
            .map(|m| m.id.clone())
            .ok_or_else(|| format!("沒有配對過叫「{old}」的機器"))?;
        if self
            .machines
            .iter()
            .any(|m| m.id != id && m.name.eq_ignore_ascii_case(&new))
        {
            return Err(format!("已經有叫「{new}」的機器"));
        }
        if let Some(m) = self.machines.iter_mut().find(|m| m.id == id) {
            m.name = new;
        }
        Ok(())
    }
}

/// 新的隨機識別碼（16 個十六進位字元）。
pub fn new_id() -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("取不到系統的亂數");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 讀預設位置的通訊錄，沒有自己的識別碼就產生一個並存起來。取不到設定目錄時回傳錯誤。
pub fn load_with_identity() -> Result<(Book, PathBuf), String> {
    let path = Book::default_path().ok_or("找不到使用者設定目錄")?;
    let mut book = Book::load_from(&path);
    if book.self_id.is_empty() {
        book.self_id = new_id();
        book.save_to(&path)?;
    }
    Ok((book, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(id: &str, name: &str) -> Machine {
        Machine {
            id: id.to_owned(),
            name: name.to_owned(),
            secret: "ABCDE23456FGHJK23456".to_owned(),
            paired_at: 1_700_000_000,
        }
    }

    #[test]
    fn the_book_round_trips_through_text_and_ignores_broken_lines() {
        let mut book = Book {
            self_id: "0123456789abcdef".to_owned(),
            machines: vec![machine("aaaa1111", "辦公室 Windows"), machine("bbbb2222", "mac")],
        };
        let back = Book::parse(&book.to_text());
        assert_eq!(back, book);
        // 壞掉的行（欄位數不對、識別碼含怪字元、名稱含控制字元）直接略過
        let broken = "machine\tid\tname\n machine\tx\ty\tz\t1\nmachine\ta b\tn\tSECRET\t1\nmachine\tok1\tn\tt\u{7}\tSECRET\t1\nfoo\nmachine\tgood1\t好\tSEC123\t5\n";
        let parsed = Book::parse(broken);
        assert_eq!(parsed.machines.len(), 1);
        assert_eq!(parsed.machines[0].id, "good1");
        book.machines.clear();
        assert_eq!(Book::parse(&book.to_text()).machines.len(), 0);
    }

    #[test]
    fn names_are_cleaned_and_looked_up_without_regard_to_case() {
        assert_eq!(clean_name("  mac  ").unwrap(), "mac");
        assert!(clean_name("").is_err() && clean_name("  ").is_err());
        assert!(clean_name("a\tb").is_err() && clean_name("a\nb").is_err());
        assert!(clean_name(&"長".repeat(41)).is_err());
        assert!(clean_name(&"長".repeat(40)).is_ok());
        let book = Book {
            machines: vec![machine("a1", "Mac")],
            ..Default::default()
        };
        assert!(book.find_by_name("mac").is_some() && book.find_by_name(" MAC ").is_some());
        assert!(book.find_by_name("pc").is_none());
        assert!(book.find_by_id("a1").is_some() && book.find_by_id("zz").is_none());
    }

    #[test]
    fn a_taken_name_gets_a_suffix_but_the_same_machine_keeps_its_own_name() {
        let book = Book {
            machines: vec![machine("a1", "pc"), machine("a2", "pc-2")],
            ..Default::default()
        };
        assert_eq!(book.free_name("mac", "b1"), "mac");
        assert_eq!(book.free_name("pc", "b1"), "pc-3");
        assert_eq!(book.free_name("PC", "b1"), "PC-3", "不分大小寫");
        assert_eq!(book.free_name("pc", "a1"), "pc", "重新配對同一台，名稱沿用");
    }

    #[test]
    fn upsert_replaces_by_id_rename_checks_clashes_and_remove_by_name() {
        let mut book = Book::default();
        book.upsert(machine("a1", "pc"));
        book.upsert(machine("a2", "mac"));
        let mut again = machine("a1", "pc");
        again.secret = "NEWSECRET".to_owned();
        book.upsert(again);
        assert_eq!(book.machines.len(), 2, "同識別碼是覆蓋，不是新增");
        assert_eq!(book.find_by_id("a1").unwrap().secret, "NEWSECRET");
        assert!(book.rename("pc", "mac").unwrap_err().contains("已經有"));
        assert!(book.rename("nobody", "x").unwrap_err().contains("沒有配對過"));
        book.rename("pc", "工作站").unwrap();
        assert_eq!(book.find_by_id("a1").unwrap().name, "工作站");
        book.rename("工作站", "工作站").unwrap(); // 改成自己現在的名稱不算衝突
        assert!(book.remove("MAC") && !book.remove("mac"));
        assert_eq!(book.machines.len(), 1);
    }

    #[test]
    fn saving_is_atomic_private_and_creates_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep").join("lan_machines.conf");
        let book = Book {
            self_id: new_id(),
            machines: vec![machine("a1", "pc")],
        };
        assert_eq!(book.self_id.len(), 16);
        book.save_to(&path).unwrap();
        assert_eq!(Book::load_from(&path), book);
        assert!(!path.with_extension("conf.tmp").exists(), "暫存檔要改名掉");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(Book::load_from(&dir.path().join("nope.conf")), Book::default());
    }
}
