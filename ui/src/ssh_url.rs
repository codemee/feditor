//! `ssh://` 網址（macOS：FEditor 是預設終端機時，系統把點選的 `ssh://` 連結交過來，見 `macos_open.rs`）。
//!
//! 網址可能來自任何網頁，所以**當成惡意輸入處理**：
//! - 主機與使用者名稱只收下面列的字元，其餘整個網址都不接受（不嘗試「修正」）。shell 的特殊字元、空白、換行、
//!   控制字元都進不來；這不只保護我們打進 shell 的那一行，使用者的 `~/.ssh/config` 有 `ProxyCommand %h`
//!   這類設定時，ssh 自己也會把主機名稱交給 shell（CVE-2023-51385）。
//! - 不能以 `-` 開頭，否則會被 ssh 當成選項（`-oProxyCommand=…` 可以執行任意程式）。
//! - 只取使用者、主機、連接埠。密碼、路徑等其他部分不用，也不會傳給 ssh。
//! - 連線之前一律先問（`App::ask_next_ssh`）。

#![cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]

/// 要連線的對象，內容都已經檢查過。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub user: Option<String>,
    /// 主機名稱、`~/.ssh/config` 裡的別名，或 IP 位址（IPv6 不含中括號）。
    pub host: String,
    pub port: Option<u16>,
}

impl Target {
    /// 解析 `ssh://[使用者@]主機[:連接埠][/…]`；有任何不該出現的內容就是 `None`。
    pub fn parse(url: &str) -> Option<Target> {
        let scheme = url.get(..6)?;
        if !scheme.eq_ignore_ascii_case("ssh://") {
            return None;
        }
        let authority = url[6..].split(['/', '?', '#']).next()?;
        let (userinfo, address) = match authority.rsplit_once('@') {
            Some((user, address)) => (Some(user), address),
            None => (None, authority),
        };
        // `使用者;參數` 是規格草案裡的連線參數，`使用者:密碼` 的密碼 ssh 不收：都只留使用者
        let user = match userinfo.and_then(|u| u.split([';', ':']).next()) {
            None | Some("") => None,
            Some(user) => Some(checked(percent_decode(user)?, "._-+@")?),
        };
        let (host, port) = if let Some(rest) = address.strip_prefix('[') {
            let (host, rest) = rest.split_once(']')?;
            let host = host.parse::<std::net::Ipv6Addr>().ok()?.to_string();
            let port = if rest.is_empty() { "" } else { rest.strip_prefix(':')? };
            (host, port)
        } else {
            let (host, port) = address.split_once(':').unwrap_or((address, ""));
            (checked(host.to_owned(), "._-")?, port)
        };
        let port = match port {
            "" => None,
            // `u16::from_str` 會收 `+22`，所以先確認都是數字
            p if p.bytes().all(|b| b.is_ascii_digit()) => {
                Some(p.parse().ok().filter(|p| *p != 0)?)
            }
            _ => return None,
        };
        Some(Target { user, host, port })
    }

    /// `ssh` 的參數。
    pub fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(port) = self.port {
            args.extend(["-p".to_owned(), port.to_string()]);
        }
        args.push("--".to_owned()); // 之後的不是選項（開頭是 `-` 的已經擋掉，這裡是第二道）
        args.push(match &self.user {
            Some(user) => format!("{user}@{}", self.host),
            None => self.host.clone(),
        });
        args
    }
}

/// 只含英數字與 `extra` 裡的字元、不是空的、不以 `-` 開頭、不會太長，才原樣傳回。
fn checked(text: String, extra: &str) -> Option<String> {
    let ok = !text.is_empty()
        && text.len() <= 253
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    ok.then_some(text)
}

/// 解開 `%40` 這種寫法；格式不對或解出來不是文字就是 `None`。
fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut digit = || (bytes.next()? as char).to_digit(16);
            let (high, low) = (digit()?, digit()?);
            out.push((high * 16 + low) as u8);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(url: &str) -> Option<String> {
        Target::parse(url).map(|t| t.args().join(" "))
    }

    #[test]
    fn user_host_and_port_are_taken_and_the_rest_is_ignored() {
        for (url, expected) in [
            ("ssh://example.com", "-- example.com"),
            ("SSH://my_server/", "-- my_server"),
            ("ssh://me@example.com:2222", "-p 2222 -- me@example.com"),
            ("ssh://me@example.com:/a/b?x=1#y", "-- me@example.com"),
            ("ssh://me%40corp@10.0.0.1", "-- me@corp@10.0.0.1"),
            ("ssh://me:secret@host", "-- me@host"),
            ("ssh://me;fingerprint=ssh-rsa-aa@host", "-- me@host"),
            ("ssh://@host", "-- host"),
            ("ssh://me@[2001:DB8::1]:22", "-p 22 -- me@2001:db8::1"),
            ("ssh://[::1]", "-- ::1"),
        ] {
            assert_eq!(args(url).as_deref(), Some(expected), "{url}");
        }
    }

    #[test]
    fn anything_that_could_be_an_option_or_shell_syntax_is_refused() {
        for url in [
            "",
            "ssh:",
            "ssh:host",
            "ssh://",
            "ssh:///path",
            "http://host",
            "中文網址",
            // 被當成 ssh 的選項
            "ssh://-oProxyCommand=id",
            "ssh://-oProxyCommand%3Did/x",
            "ssh://-l@host",
            "ssh://%2DoProxyCommand@host",
            // shell 的特殊字元、換行、控制字元
            "ssh://host;id",
            "ssh://host$(id)",
            "ssh://`id`@host",
            "ssh://$(id)@host",
            "ssh://%24%28id%29@host",
            "ssh://a%0Aid@host",
            "ssh://a%0D@host",
            "ssh://a%1b@host",
            "ssh://a%00@host",
            "ssh://a'b@host",
            "ssh://a b@host",
            "ssh://host%0Aid",
            "ssh://host\nid",
            "ssh://ho st",
            "ssh://h|id",
            "ssh://h&id",
            "ssh://{a,b}",
            "ssh://~root",
            // 壞掉的編碼、位址與連接埠
            "ssh://a%4@host",
            "ssh://a%zz@host",
            "ssh://a%ff@host",
            "ssh://h\u{00f6}st",
            "ssh://host:0",
            "ssh://host:+22",
            "ssh://host:65536",
            "ssh://host:22:33",
            "ssh://host:22a",
            "ssh://[::1",
            "ssh://[::1]22",
            "ssh://[host]",
            "ssh://[::1%25en0]",
        ] {
            assert_eq!(args(url), None, "{url:?}");
        }
        assert_eq!(args(&format!("ssh://{}", "a".repeat(254))), None);
    }
}
