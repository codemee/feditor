//! 管理員終端機的畫面端（Windows 專用）：讓 `alacritty_terminal` 的事件迴圈把 helper 當成一個偽終端機來用。
//!
//! 事件迴圈只認 [`EventedPty`]。系統內建的實作（開 ConPTY、讀寫匿名管道）把「在另一條執行緒上讀寫，
//! 有資料時通知事件迴圈」的部分藏在私有模組裡，沒辦法借來接別的資料來源，所以這裡照同樣的做法自己做一份：
//!
//! ```text
//! helper ──socket──▶ 讀取執行緒 ──▶ 佇列 ──(通知事件迴圈)──▶ 事件迴圈讀走
//! 事件迴圈寫入 ──▶ 佇列 ──▶ 寫入執行緒 ──socket──▶ helper
//! ```
//!
//! 通知用 `polling` 的 IOCP 擴充（`CompletionPacket`），和內建實作一樣。事件迴圈用的是水平觸發：
//! 讀取端「現在沒有資料」要回傳 0 個位元組（不是錯誤），有新資料時再通知一次。

use crate::elevated_proto::{self as proto, Message, Size, Spawn};
use feditor_core::i18n::t;
use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{
    ChildEvent, EventedPty, EventedReadWrite, PTY_CHILD_EVENT_TOKEN, PTY_READ_WRITE_TOKEN,
};
use polling::os::iocp::{CompletionPacket, PollerIocpExt};
use polling::{Event, PollMode, Poller};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::windows::process::ExitStatusExt;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use uds_windows::UnixStream;

/// 佇列裡最多放這麼多還沒被事件迴圈讀走的輸出；超過就讓讀取執行緒等，不再從 socket 收，
/// 避免程式狂噴輸出時佔用無限的記憶體（和內建實作的管道容量作用相同）。
const MAX_QUEUED: usize = 1 << 20;

/// 登記的興趣：事件迴圈要在什麼事件發生時被叫醒。
struct Interest {
    poller: Arc<Poller>,
    event: Event,
}

#[derive(Default)]
struct Shared {
    /// helper 送來、事件迴圈還沒讀走的輸出。
    queue: Mutex<VecDeque<u8>>,
    /// 佇列變空（被讀走）時通知讀取執行緒。
    drained: Condvar,
    /// 事件迴圈登記的興趣；沒登記（還沒或已取消）就是 `None`。
    interest: Mutex<Option<Interest>>,
    /// shell 已經結束（登記得比結束晚時，要補發通知）。
    exited: AtomicBool,
}

impl Shared {
    /// 叫醒事件迴圈：用登記時給的事件，但把代號換成 `key`。
    fn wake(&self, key: usize) {
        let guard = self.interest.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = guard.as_ref() {
            let mut event = i.event;
            event.key = key;
            i.poller.post(CompletionPacket::new(event)).ok();
        }
    }
}

/// 送給 helper 的東西，由寫入執行緒依序送出（輸入和調整大小要保持先後順序）。
enum Outgoing {
    Input(Vec<u8>),
    Resize(Size),
}

/// 偽終端機的讀取端：事件迴圈用 [`Read`] 把佇列裡的輸出拿走。
pub struct RemoteReader {
    shared: Arc<Shared>,
}

impl Read for RemoteReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        let n = buf.len().min(queue.len());
        for (slot, byte) in buf.iter_mut().zip(queue.drain(..n)) {
            *slot = byte;
        }
        if queue.len() < MAX_QUEUED {
            self.shared.drained.notify_all();
        }
        Ok(n) // 沒有資料就是 0：「現在沒有」，不是結束
    }
}

/// 偽終端機的寫入端：把要送給 shell 的資料交給寫入執行緒，永遠馬上收下。
pub struct RemoteWriter {
    tx: mpsc::Sender<Outgoing>,
}

impl Write for RemoteWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // 切成不超過訊框上限的小塊
        let n = buf.len().min(64 * 1024);
        self.tx
            .send(Outgoing::Input(buf[..n].to_vec()))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "helper 已經結束"))?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 連到 helper 的偽終端機。
pub struct RemotePty {
    shared: Arc<Shared>,
    reader: RemoteReader,
    writer: RemoteWriter,
    /// 回報 shell 結束的事件。
    child_events: mpsc::Receiver<ChildEvent>,
}

impl RemotePty {
    /// 在 helper 已經連上 `stream` 之後：驗證代碼、要求開 shell、等它回報開好了。
    /// 回傳偽終端機與 shell 的程序編號。通常很快（helper 一連上就會送出代碼）；
    /// 驗證失敗、helper 說開不了 shell、或連線在中途斷掉都回錯誤，錯誤訊息可以直接給使用者看。
    pub fn attach(
        mut stream: UnixStream,
        token: &[u8; proto::TOKEN_LEN],
        spawn: Spawn,
    ) -> io::Result<(Self, u32)> {
        match proto::read_message(&mut stream)? {
            Some(Message::Hello(theirs)) if proto::tokens_match(&theirs, token) => {}
            Some(Message::Hello(_)) => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    t("連上來的程式不是剛才啟動的 helper（代碼不符）"),
                ));
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    t("helper 沒有先送出代碼"),
                ));
            }
        }
        proto::write_message(&mut stream, &Message::Spawn(spawn))?;
        let pid = match proto::read_message(&mut stream)? {
            Some(Message::Started(pid)) => pid,
            Some(Message::Failed(why)) => return Err(io::Error::other(why)),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    t("helper 沒有回報 shell 開好了就斷線"),
                ));
            }
        };

        let shared = Arc::new(Shared::default());
        let (child_tx, child_events) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel::<Outgoing>();

        // 讀取執行緒：socket → 佇列
        {
            let shared = shared.clone();
            let mut stream = stream.try_clone()?;
            std::thread::spawn(move || {
                let exit = loop {
                    match proto::read_message(&mut stream) {
                        Ok(Some(Message::Output(bytes))) => {
                            let mut queue = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
                            // 佇列太滿就等事件迴圈讀走一些（不從 socket 收，helper 那邊的寫入就會自然變慢）
                            while queue.len() >= MAX_QUEUED {
                                queue = shared
                                    .drained
                                    .wait(queue)
                                    .unwrap_or_else(|e| e.into_inner());
                            }
                            queue.extend(bytes);
                            drop(queue);
                            shared.wake(PTY_READ_WRITE_TOKEN);
                        }
                        Ok(Some(Message::Exited(code))) => break code,
                        Ok(Some(_)) => {} // 這時候不該收到的類型：忽略
                        Ok(None) | Err(_) => break None, // 連線斷了：helper 已經不在，當成 shell 結束
                    }
                };
                // 先把剩下的輸出讀完（事件迴圈收到「結束」之後會再讀一次），再通知結束
                let status = exit.map(ExitStatus::from_raw);
                child_tx.send(ChildEvent::Exited(status)).ok();
                shared.exited.store(true, Ordering::SeqCst);
                shared.wake(PTY_CHILD_EVENT_TOKEN);
            });
        }

        // 寫入執行緒：事件迴圈的輸入與調整大小 → socket。事件迴圈那邊結束（丟掉 `RemotePty`）時
        // 通道關閉，這條執行緒跟著結束並關掉 socket，helper 讀到斷線就會結束、殺掉 shell
        std::thread::spawn(move || {
            while let Ok(item) = out_rx.recv() {
                let message = match item {
                    Outgoing::Input(bytes) => Message::Input(bytes),
                    Outgoing::Resize(size) => Message::Resize(size),
                };
                if proto::write_message(&mut stream, &message).is_err() {
                    break;
                }
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
        });

        Ok((
            Self {
                shared: shared.clone(),
                reader: RemoteReader { shared },
                writer: RemoteWriter { tx: out_tx },
                child_events,
            },
            pid,
        ))
    }
}

fn with_key(mut event: Event, key: usize) -> Event {
    event.key = key;
    event
}

impl EventedReadWrite for RemotePty {
    type Reader = RemoteReader;
    type Writer = RemoteWriter;

    unsafe fn register(&mut self, poller: &Arc<Poller>, event: Event, _: PollMode) -> io::Result<()> {
        self.set_interest(poller, event);
        Ok(())
    }

    fn reregister(&mut self, poller: &Arc<Poller>, event: Event, _: PollMode) -> io::Result<()> {
        self.set_interest(poller, event);
        Ok(())
    }

    fn deregister(&mut self, _: &Arc<Poller>) -> io::Result<()> {
        *self.shared.interest.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }

    fn reader(&mut self) -> &mut Self::Reader {
        &mut self.reader
    }

    fn writer(&mut self) -> &mut Self::Writer {
        &mut self.writer
    }
}

impl RemotePty {
    /// 記下事件迴圈的興趣，並補發該有的第一個通知（和內建實作一樣：登記時如果已經有資料、
    /// 或事件迴圈要寫入，就先叫醒它一次，不然它不知道要去讀／寫）。
    fn set_interest(&self, poller: &Arc<Poller>, event: Event) {
        let event = with_key(event, PTY_READ_WRITE_TOKEN);
        *self.shared.interest.lock().unwrap_or_else(|e| e.into_inner()) = Some(Interest {
            poller: poller.clone(),
            event,
        });
        let has_data = !self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        // 寫入永遠馬上收下，所以事件迴圈要寫就叫醒它
        if has_data || event.writable {
            poller.post(CompletionPacket::new(event)).ok();
        }
        // shell 在登記之前就結束了：當時沒有人可以通知，現在補上
        if self.shared.exited.load(Ordering::SeqCst) {
            poller
                .post(CompletionPacket::new(with_key(event, PTY_CHILD_EVENT_TOKEN)))
                .ok();
        }
    }
}

impl EventedPty for RemotePty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        match self.child_events.try_recv() {
            Ok(event) => Some(event),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(ChildEvent::Exited(None)),
        }
    }
}

impl OnResize for RemotePty {
    fn on_resize(&mut self, size: WindowSize) {
        let _ = self.writer.tx.send(Outgoing::Resize(Size {
            cols: size.num_cols,
            lines: size.num_lines,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        }));
    }
}
