//! `feditor --wait`：等檔案都關閉了才回覆對方，並決定結束碼。
//!
//! 結束碼給 `git commit` 這類呼叫編輯器的程式看（0 表示成功、非 0 表示放棄）：
//! - 0：檔案都關了（有改的也都存了，或根本沒改）。
//! - [`DISCARDED`]：有檔案帶著沒存的修改被關掉（選了「不儲存」）。
//!
//! 不去攔每一條關閉分頁的路徑（關分頁、關窗格、關視窗、各種對話框），改看檔案本身：
//! 每次看到某個檔案有未儲存的修改，就記下它在磁碟上的狀態（修改時間與大小）；
//! 分頁消失時，磁碟上的狀態還和記下的一樣，就是修改被丟掉了；變了就是在關閉前存了檔。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::SystemTime;

/// 帶著沒存的修改關掉檔案時的結束碼。
pub const DISCARDED: i32 = 1;

/// 檔案在磁碟上的狀態（修改時間、大小）；檔案不存在是 `None`。
type Stamp = Option<(SystemTime, u64)>;

pub fn disk_stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// 一個在等檔案關閉的要求。
pub struct Waiter {
    paths: Vec<PathBuf>,
    done: Sender<i32>,
    /// 最近一次看到時有未儲存修改的檔案，以及當時磁碟上的狀態；後來看到沒有修改了（存了或還原了）就拿掉。
    unsaved: HashMap<PathBuf, Stamp>,
    /// 已經回覆過了（`Drop` 就不用再補回覆）。
    replied: bool,
}

impl Waiter {
    pub fn new(paths: Vec<PathBuf>, done: Sender<i32>) -> Self {
        Self {
            paths,
            done,
            unsaved: HashMap::new(),
            replied: false,
        }
    }

    /// 依最近看到的狀況回覆：有沒存的修改、磁碟上的檔案還是當時的樣子，就是丟棄。
    fn reply(&mut self, stamp: impl Fn(&Path) -> Stamp) {
        let discarded = self
            .unsaved
            .iter()
            .any(|(path, seen)| *seen == stamp(path));
        // 對方不等了（丟掉接收端）也沒關係
        let _ = self.done.send(if discarded { DISCARDED } else { 0 });
        self.replied = true;
    }

    /// 看一次現在的狀況。`is_open` 問某個路徑還開在分頁裡嗎，`is_dirty` 問它有沒有未儲存的修改，`stamp` 讀磁碟上的狀態。
    /// 檔案都關了就回覆對方並傳回 `true`（這個 waiter 可以丟掉了）。
    pub fn poll(
        &mut self,
        is_open: impl Fn(&Path) -> bool,
        is_dirty: impl Fn(&Path) -> bool,
        stamp: impl Fn(&Path) -> Stamp,
    ) -> bool {
        let mut any_open = false;
        for path in &self.paths {
            if !is_open(path) {
                continue;
            }
            any_open = true;
            if is_dirty(path) {
                self.unsaved.insert(path.clone(), stamp(path));
            } else {
                self.unsaved.remove(path);
            }
        }
        if any_open {
            return false;
        }
        self.reply(stamp);
        true
    }
}

/// 整個視窗關掉（或程式結束）時，還沒回覆的要求也要有結果：不然對方只讀到連線中斷，當成 0，
/// 「關視窗並選不儲存」就會被誤判成沒事。
impl Drop for Waiter {
    fn drop(&mut self) {
        if self.replied {
            return;
        }
        self.reply(disk_stamp);
        // 行程馬上要結束了：給回覆的執行緒一點時間把結束碼寫給對方
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::mpsc;

    fn p(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn keeps_waiting_while_any_file_is_open_then_replies_zero() {
        let (tx, rx) = mpsc::channel();
        let mut w = Waiter::new(vec![p("a"), p("b")], tx);
        let b_open = Cell::new(true);
        let poll = |w: &mut Waiter| {
            w.poll(|f| f == Path::new("a") || b_open.get() && f == Path::new("b"), |_| false, |_| None)
        };
        assert!(!poll(&mut w));
        assert!(rx.try_recv().is_err());
        b_open.set(false);
        // a 也關了
        assert!(w.poll(|_| false, |_| false, |_| None));
        assert_eq!(rx.try_recv(), Ok(0));
    }

    #[test]
    fn closing_with_unsaved_changes_that_never_reached_the_disk_is_a_discard() {
        let (tx, rx) = mpsc::channel();
        let mut w = Waiter::new(vec![p("msg")], tx);
        let stamp = |_: &Path| Some((SystemTime::UNIX_EPOCH, 10));
        assert!(!w.poll(|_| true, |_| true, stamp));
        assert!(w.poll(|_| false, |_| false, stamp));
        assert_eq!(rx.try_recv(), Ok(DISCARDED));
    }

    #[test]
    fn saving_in_the_close_dialog_changes_the_disk_state_so_it_is_not_a_discard() {
        let (tx, rx) = mpsc::channel();
        let mut w = Waiter::new(vec![p("msg")], tx);
        let len = Cell::new(10);
        let stamp = |_: &Path| Some((SystemTime::UNIX_EPOCH, len.get()));
        assert!(!w.poll(|_| true, |_| true, stamp));
        // 按「儲存」：存檔與關閉發生在同一個畫面更新裡，中間沒機會看到「沒修改」
        len.set(42);
        assert!(w.poll(|_| false, |_| false, stamp));
        assert_eq!(rx.try_recv(), Ok(0));
    }

    #[test]
    fn saved_then_closed_without_further_edits_is_fine() {
        let (tx, rx) = mpsc::channel();
        let mut w = Waiter::new(vec![p("msg")], tx);
        let stamp = |_: &Path| Some((SystemTime::UNIX_EPOCH, 10));
        assert!(!w.poll(|_| true, |_| true, stamp));
        assert!(!w.poll(|_| true, |_| false, stamp), "存檔之後沒有修改了");
        assert!(w.poll(|_| false, |_| false, stamp));
        assert_eq!(rx.try_recv(), Ok(0));
    }

    #[test]
    fn closing_an_untouched_file_is_zero_even_if_it_never_opened() {
        let (tx, rx) = mpsc::channel();
        let mut w = Waiter::new(vec![p("x")], tx);
        assert!(w.poll(|_| false, |_| false, |_| None));
        assert_eq!(rx.try_recv(), Ok(0));
    }

    #[test]
    fn a_waiter_whose_peer_is_gone_still_finishes() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        let mut w = Waiter::new(vec![p("x")], tx);
        assert!(w.poll(|_| false, |_| false, |_| None));
    }

    #[test]
    fn dropping_a_waiter_with_unsaved_changes_replies_discarded() {
        let (tx, rx) = mpsc::channel();
        let mut w = Waiter::new(vec![p("/nonexistent/msg")], tx);
        // 關視窗：最後一次看到有修改，磁碟上的檔案不存在（和記下的一樣），然後整個 Waiter 被丟掉
        assert!(!w.poll(|_| true, |_| true, |_| None));
        drop(w);
        assert_eq!(rx.try_recv(), Ok(DISCARDED));
    }

    #[test]
    fn dropping_a_waiter_with_no_changes_replies_zero() {
        let (tx, rx) = mpsc::channel();
        let w = Waiter::new(vec![p("/nonexistent/msg")], tx);
        drop(w);
        assert_eq!(rx.try_recv(), Ok(0));
    }

    #[test]
    fn a_waiter_that_already_replied_does_not_reply_again() {
        let (tx, rx) = mpsc::channel();
        let mut w = Waiter::new(vec![p("x")], tx);
        assert!(w.poll(|_| false, |_| false, |_| None));
        drop(w);
        assert_eq!(rx.try_recv(), Ok(0));
        assert!(rx.try_recv().is_err());
    }
}
