//! 系統的選檔交談窗（開啟、另存、選資料夾）。
//!
//! Linux 的交談窗由另一個程式（桌面入口 xdg-desktop-portal，或 zenity）顯示，`rfd` 的同步函式只是等它的結果。
//! 在介面執行緒上等的話，事件迴圈停住，回不了視窗管理員「還活著嗎」的詢問，過幾秒就跳出「程式沒有回應」。
//! 所以 Linux 在背景執行緒等，選完再叫醒介面（見 `App::pick_paths`）。
//! Windows 與 macOS 的交談窗自己會處理視窗事件（macOS 還規定要在主執行緒開），照舊直接呼叫。

use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

pub enum Kind {
    /// 開啟檔案，可以多選。
    OpenFiles,
    /// 選一個檔案，只列出這種副檔名：（說明，副檔名）。
    OpenFile(&'static str, &'static str),
    /// 另存新檔，預填這個檔名。
    SaveFile(String),
    Folder,
}

pub struct Request {
    pub title: String,
    /// 一開始顯示的資料夾；`None` 由系統決定。
    pub dir: Option<PathBuf>,
    pub kind: Kind,
}

/// 顯示交談窗並等使用者選好；取消回傳空清單。
fn run(request: Request) -> Vec<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(request.title);
    if let Some(dir) = request.dir {
        dialog = dialog.set_directory(dir);
    }
    match request.kind {
        Kind::OpenFiles => dialog.pick_files().unwrap_or_default(),
        Kind::OpenFile(name, ext) => dialog
            .add_filter(name, &[ext])
            .pick_file()
            .into_iter()
            .collect(),
        Kind::SaveFile(name) => dialog.set_file_name(name).save_file().into_iter().collect(),
        Kind::Folder => dialog.pick_folder().into_iter().collect(),
    }
}

/// 怎麼顯示交談窗（測試時換掉）。
#[derive(Clone, Copy)]
pub struct Backend {
    pub run: fn(Request) -> Vec<PathBuf>,
    /// 在背景執行緒等結果，介面照常運作。
    pub background: bool,
}

impl Default for Backend {
    fn default() -> Self {
        Backend {
            run,
            background: cfg!(target_os = "linux"),
        }
    }
}

/// 在背景等著的交談窗。
pub struct Waiting(Receiver<Vec<PathBuf>>);

impl Waiting {
    /// 在背景執行緒顯示交談窗，有結果時叫醒介面。
    pub fn start(run: fn(Request) -> Vec<PathBuf>, request: Request, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(run(request)); // 介面已經不等了（使用者按了取消）就丟掉
            ctx.request_repaint();
        });
        Waiting(rx)
    }

    /// 還沒選好是 `None`；取消（或背景執行緒意外結束）是空清單。
    pub fn poll(&self) -> Option<Vec<PathBuf>> {
        match self.0.try_recv() {
            Ok(paths) => Some(paths),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Vec::new()),
        }
    }
}
