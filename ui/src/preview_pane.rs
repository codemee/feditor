//! 預覽窗格：版面裡的一個葉子，顯示「目前有焦點的文件」的預覽。整個程式只有一個預覽窗格（所有文件共用），
//! 它和一般窗格一樣可以拖到版面的任何位置，也可以把分頁拖到它的左、右、下側把它切開。
//!
//! 預覽跟著有焦點的窗格：換窗格、換分頁、改文字都會更新。
//! 轉換（尤其是使用者的外掛）可能很慢，所以放在背景執行緒，文字改了之後停 0.3 秒才重新轉換。

use crate::panes::{self, PaneId, Side};
use crate::preview::{self, Rendered, Renderer};
use crate::{App, Document, LogKind};
use eframe::egui;
use feditor_core::i18n::t;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 文字改了之後，停多久才重新轉換。
const DEBOUNCE: Duration = Duration::from_millis(300);

/// 預覽內容的識別：這些都沒變，就不用重新轉換。
#[derive(Clone, Debug, PartialEq)]
struct Key {
    path: Option<PathBuf>,
    revision: u64,
    /// 文件是第幾次載入的：檔案被別的程式改了、重新載入之後，緩衝區的修訂編號會從頭算，要靠它分辨。
    load_id: u64,
    signature: String,
}

struct Shown {
    key: Key,
    rendered: Rendered,
}

struct Pending {
    key: Key,
    slot: Arc<Mutex<Option<Rendered>>>,
}

pub struct PreviewPane {
    /// 預覽哪個窗格：永遠是目前有焦點的一般窗格（每個畫面更新；存工作階段時也用它）。
    pub source: PaneId,
    shown: Option<Shown>,
    pending: Option<Pending>,
    /// 文字從什麼時候開始和畫面上的預覽不一致（用來延遲轉換）。
    dirty_since: Option<Instant>,
    /// 預覽上一幀的捲動狀態（位置、各區塊的位置），同步捲動要用。
    sync: crate::preview_ui::ScrollSync,
    /// 同步捲動的進度：上一幀兩邊各在哪裡。
    sync_state: crate::scroll_sync::SyncState,
}

impl PreviewPane {
    /// 測試用：預覽目前的捲動位置，以及它換算成原文的第幾行（帶小數）；還沒有可以同步的 Markdown 預覽就是 `None`。
    #[cfg(test)]
    pub(crate) fn synced_line(&self, total_lines: usize) -> Option<(f32, f32)> {
        let Some(Rendered::Markdown(_, lines)) = self.shown.as_ref().map(|s| &s.rendered) else {
            return None;
        };
        let tops = &self.sync.tops;
        if lines.is_empty() || tops.len() != lines.len() + 1 {
            return None;
        }
        Some((
            self.sync.offset,
            crate::scroll_sync::line_at_offset(lines, tops, total_lines, self.sync.offset),
        ))
    }
}

/// 預覽窗格的鍵盤瀏覽。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewNav {
    Home,
    End,
    PageUp,
    PageDown,
    LineUp,
    LineDown,
}

/// 這一幀有沒有按下瀏覽鍵：有就拿走（不讓別人再處理）並回傳。
/// Home／End（含 Ctrl）、PageUp／PageDown、↑／↓、空白鍵（Shift 往上）。
pub(crate) fn take_nav_key(input: &mut egui::InputState) -> Option<PreviewNav> {
    use egui::{Key, Modifiers};
    let table = [
        (Modifiers::NONE, Key::Home, PreviewNav::Home),
        (Modifiers::COMMAND, Key::Home, PreviewNav::Home),
        (Modifiers::NONE, Key::End, PreviewNav::End),
        (Modifiers::COMMAND, Key::End, PreviewNav::End),
        (Modifiers::NONE, Key::PageUp, PreviewNav::PageUp),
        (Modifiers::NONE, Key::PageDown, PreviewNav::PageDown),
        (Modifiers::NONE, Key::ArrowUp, PreviewNav::LineUp),
        (Modifiers::NONE, Key::ArrowDown, PreviewNav::LineDown),
        (Modifiers::NONE, Key::Space, PreviewNav::PageDown),
        (Modifiers::SHIFT, Key::Space, PreviewNav::PageUp),
    ];
    table
        .into_iter()
        .find(|(m, k, _)| input.consume_key(*m, *k))
        .map(|(_, _, nav)| nav)
}

/// 瀏覽鍵要把預覽捲到哪裡（像素，從內容頂端算起）。`offset` 是目前的位置，`viewport` 是可視區高度，
/// `content` 是整份內容的高度。結果一定落在真正能捲的範圍內：捲到超過底部的位置，
/// 預覽會先空白一陣子，同步捲動也會拿著不存在的位置去推編輯區，兩邊來回捲動。
pub(crate) fn nav_target(nav: PreviewNav, offset: f32, viewport: f32, content: f32) -> f32 {
    let bottom = (content - viewport).max(0.0);
    const LINE: f32 = 48.0;
    // 翻頁時留一點重疊，才接得起來
    let page = (viewport - 40.0).max(LINE);
    match nav {
        PreviewNav::Home => 0.0,
        PreviewNav::End => bottom,
        PreviewNav::PageUp => (offset - page).max(0.0),
        PreviewNav::PageDown => (offset + page).min(bottom),
        PreviewNav::LineUp => (offset - LINE).max(0.0),
        PreviewNav::LineDown => (offset + LINE).min(bottom),
    }
}

impl PreviewPane {
    pub fn new(source: PaneId) -> Self {
        Self {
            source,
            shown: None,
            pending: None,
            dirty_since: None,
            sync: Default::default(),
            sync_state: Default::default(),
        }
    }

    /// 目前畫面上的預覽內容。
    pub fn rendered(&self) -> Option<&Rendered> {
        self.shown.as_ref().map(|s| &s.rendered)
    }
}

/// 更新預覽之後的狀態。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// 這個檔案沒有可用的預覽（選的檔案類型、或自動時的副檔名，沒有對應的渲染器）。
    NoRenderer,
    /// 還沒有任何結果（第一次轉換中）。
    Working,
    /// 有結果可以畫（可能是上一版，新的還在轉換）。
    Ready(String),
}

impl App {
    pub(crate) fn is_preview(&self, id: PaneId) -> bool {
        self.previews.contains_key(&id)
    }

    /// 一般窗格（有分頁的窗格）的數量，預覽窗格不算。
    pub(crate) fn tab_pane_count(&self) -> usize {
        self.layout
            .root
            .leaves()
            .into_iter()
            .filter(|id| !self.is_preview(*id))
            .count()
    }

    /// 預覽窗格的編號（整個程式只有一個）。
    pub(crate) fn preview_id(&self) -> Option<PaneId> {
        self.previews.keys().min().copied()
    }

    fn source_doc(&self, source: PaneId) -> Option<&Document> {
        if source == self.layout.focus {
            Some(&self.doc)
        } else {
            self.layout
                .others
                .get(&source)
                .map(|s| s.active_doc_stashed())
        }
    }

    /// `near` 如果是預覽窗格，就改成版面裡第一個一般窗格（分頁只能搬進一般窗格）。
    pub(crate) fn nearest_tab_pane(&self, near: PaneId) -> PaneId {
        if !self.is_preview(near) {
            return near;
        }
        self.layout
            .root
            .leaves()
            .into_iter()
            .find(|id| !self.is_preview(*id))
            .unwrap_or(near)
    }

    /// 開始拖曳預覽窗格（拖它的標題）。
    pub(crate) fn begin_preview_drag(&mut self, id: PaneId) {
        if !self.previews.contains_key(&id) {
            return;
        }
        let name = self.doc.name();
        self.tab_drag = Some(crate::pane_ops::TabDrag {
            pane: id,
            index: 0,
            label: name,
            preview: true,
        });
    }

    /// 把預覽窗格 `id` 搬到一般窗格 `target` 的 `side` 側（預覽還是跟著有焦點的文件）。
    /// 目的地不是一般窗格、或來源不是預覽窗格時什麼都不做。
    pub(crate) fn move_preview(&mut self, id: PaneId, target: PaneId, side: Side) {
        if !self.is_preview(id)
            || self.is_preview(target)
            || !self.layout.others.contains_key(&target) && target != self.layout.focus
        {
            return;
        }
        self.layout.root.remove(id);
        if !self.layout.root.split(target, side, id) {
            self.previews.remove(&id); // 版面裡找不到目的窗格：不要留下懸空的預覽
        }
        self.save_session();
    }

    pub(crate) fn close_preview(&mut self, id: PaneId) {
        if self.previews.remove(&id).is_some() {
            self.layout.root.remove(id);
            self.preview_focused = false;
        }
    }

    /// 重新讀預覽資料夾裡的外掛（開啟設定面板、啟動時呼叫）。有問題的外掛放進輸出面板。
    pub(crate) fn refresh_preview_plugins(&mut self) {
        let (plugins, messages) = preview::load_plugins(preview::previews_dir().as_deref());
        self.preview_plugins = plugins;
        for m in messages {
            self.push(LogKind::Warn, m);
        }
    }

    /// 工具列的預覽鈕：已經有預覽窗格就關掉，沒有就在有焦點的窗格右邊開一個（整個程式只有一個預覽窗格）。
    /// 目前的文件沒有預覽也照開，預覽窗格會說明；之後切到有預覽的文件就會顯示。
    pub(crate) fn toggle_preview(&mut self) {
        let focus = self.layout.focus;
        if let Some(id) = self.preview_id() {
            self.close_preview(id);
            self.save_session();
            return;
        }
        let rect = self
            .pane_rects
            .iter()
            .find(|(id, _)| *id == focus)
            .map(|(_, r)| *r);
        if rect.is_some_and(|r| !panes::can_split(r, Side::Right)) {
            self.push(LogKind::Warn, t("窗格太窄，放不下預覽"));
            return;
        }
        let id = self.layout.alloc_id();
        if self.layout.root.split(focus, Side::Right, id) {
            self.previews.insert(id, PreviewPane::new(focus));
            self.save_session();
        }
    }

    /// 每個畫面呼叫一次：看來源文件有沒有變，需要的話在背景開始轉換，有結果就換上去。
    pub(crate) fn update_preview(&mut self, id: PaneId, ctx: &egui::Context) -> Status {
        // 預覽永遠是目前有焦點的文件
        let source = self.layout.focus;
        match self.previews.get_mut(&id) {
            Some(p) => p.source = source,
            None => return Status::NoRenderer,
        }
        let Some((renderer, path, revision, load_id, len)) = self.source_doc(source).map(|d| {
            let head = d.buffer.len_chars().min(preview::HEAD_CHARS);
            (
                preview::resolve(
                    d.lang,
                    crate::document_lang(d),
                    d.path.as_deref(),
                    &d.buffer.slice(0..head),
                    &self.preview_plugins,
                ),
                d.path.clone(),
                d.buffer.revision(),
                d.load_id,
                d.buffer.len_bytes(),
            )
        }) else {
            return Status::NoRenderer;
        };
        let Some(renderer) = renderer else {
            return Status::NoRenderer;
        };
        let key = Key {
            path: path.clone(),
            revision,
            load_id,
            signature: renderer.signature(),
        };

        // 1. 背景轉換有結果了嗎
        let (start, wait) = {
            let Some(state) = self.previews.get_mut(&id) else {
                return Status::NoRenderer;
            };
            if let Some(p) = &state.pending {
                let done = p.slot.lock().ok().and_then(|mut s| s.take());
                if let Some(rendered) = done {
                    let key = p.key.clone();
                    state.shown = Some(Shown { key, rendered });
                    state.pending = None;
                    // 內容換了，之前量到的各區塊位置作廢；下一幀重新對齊
                    state.sync.tops.clear();
                    state.sync_state.reset();
                }
            }
            // 2. 畫面上（或轉換中）的預覽還是這個版本嗎
            let current = state.shown.as_ref().is_some_and(|s| s.key == key)
                || state.pending.as_ref().is_some_and(|p| p.key == key);
            if current {
                state.dirty_since = None;
                (false, None)
            } else {
                // 換了檔案或渲染器：馬上轉；只是文字改了：等使用者停下來
                let switched = state.shown.as_ref().is_none_or(|s| {
                    s.key.path != key.path
                        || s.key.signature != key.signature
                        || s.key.load_id != key.load_id
                });
                let since = *state.dirty_since.get_or_insert_with(Instant::now);
                if switched || since.elapsed() >= DEBOUNCE {
                    (true, None)
                } else {
                    (false, Some(DEBOUNCE - since.elapsed()))
                }
            }
        };

        // 3. 開始轉換
        if start {
            let text = if len > preview::MAX_BYTES {
                None
            } else {
                self.source_doc(source).map(|d| d.buffer.text())
            };
            if let Some(state) = self.previews.get_mut(&id) {
                state.dirty_since = None;
                match text {
                    None => {
                        state.shown = Some(Shown {
                            key: key.clone(),
                            rendered: preview::too_big(),
                        });
                        state.pending = None;
                    }
                    Some(text) => {
                        let slot = Arc::new(Mutex::new(None));
                        state.pending = Some(Pending {
                            key: key.clone(),
                            slot: slot.clone(),
                        });
                        spawn_render(renderer.clone(), text, path, slot, ctx.clone());
                    }
                }
            }
        }
        if let Some(d) = wait {
            ctx.request_repaint_after(d);
        }
        if self.previews.get(&id).is_some_and(|p| p.pending.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        if self.previews.get(&id).is_some_and(|p| p.shown.is_some()) {
            Status::Ready(renderer.label())
        } else {
            Status::Working
        }
    }

    /// 預覽窗格的內容（標題列加預覽畫面）。
    pub(crate) fn show_preview_pane(
        &mut self,
        ui: &mut egui::Ui,
        id: PaneId,
        rect: egui::Rect,
    ) -> Option<crate::Action> {
        let ctx = ui.ctx().clone();
        let status = self.update_preview(id, &ctx);
        let source = self.previews.get(&id).map(|p| p.source)?;
        let (file_name, base_dir) = self
            .source_doc(source)
            .map(|d| {
                (
                    d.name(),
                    d.path
                        .as_ref()
                        .and_then(|p| p.parent().map(|d| d.to_path_buf())),
                )
            })
            .unwrap_or_default();
        let mut action = None;

        let title = match &status {
            Status::Ready(label) => format!("{label} · {file_name}"),
            _ => file_name,
        };
        let framed = egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 12,
                right: 8,
                top: 5,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(crate::pane_ops::TAB_HEIGHT);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::icons::small_button(
                            ui,
                            crate::Icon::ClosePane,
                            t("關閉預覽"),
                            true,
                        )
                        .clicked()
                        {
                            action = Some(crate::Action::ClosePreview(id));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            // 拖曳標題，可以像分頁一樣把預覽搬到別的窗格旁邊
                            let r = ui.add(
                                egui::Label::new(egui::RichText::new(&title).weak())
                                    .truncate()
                                    .selectable(false) // 拖曳時不要把標題文字反白
                                    .sense(egui::Sense::click_and_drag()),
                            );
                            let r = r
                                .on_hover_cursor(egui::CursorIcon::Grab)
                                .on_hover_text(t("拖曳標題，可以把預覽移到別的窗格旁邊"));
                            if r.drag_started() {
                                action = Some(crate::Action::BeginPreviewDrag(id));
                            }
                        });
                    });
                });
            });
        let bar_h = framed.response.rect.height();
        let inset = crate::pane_ops::CARD_INSET;
        let body = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + inset, rect.min.y + bar_h),
            egui::pos2(rect.max.x - inset, rect.max.y - inset),
        );
        let fill = ui.visuals().extreme_bg_color;
        ui.painter()
            .rect_filled(body, egui::CornerRadius::same(4), fill);
        // 右邊不留邊：預覽的捲軸要貼著卡片的右邊（和編輯窗格一樣），文字自己留右邊的空
        let content = egui::Rect::from_min_max(
            body.min + egui::vec2(8.0, 8.0),
            egui::pos2(body.max.x, body.max.y - 8.0),
        );
        let font_size = self.settings.preview_font_size;
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            ui.set_clip_rect(content.intersect(ui.clip_rect()));
            scale_text_styles(ui, font_size);
            match &status {
                Status::NoRenderer => {
                    ui.label(
                        egui::RichText::new(t(
                            "這份文件沒有預覽：內建支援 Markdown、CSV、TSV、JSON、TOML、YAML、SVG、Mermaid、DOT（依狀態列選的語言，選「自動」時看副檔名），也可以在預覽資料夾放外掛",
                        ))
                        .weak(),
                    );
                }
                Status::Working => {
                    ui.label(egui::RichText::new(t("正在產生預覽…")).weak());
                }
                Status::Ready(_) => {
                    // 同步捲動：決定這一幀要不要把預覽、或編輯區推到對應的位置
                    let (editor_line, at_bottom, total_lines) = (self.editor.top_line, self.editor.at_bottom, self.doc.buffer.line_count());
                    let sync_on = self.settings.preview_sync_scroll;
                    let preview_hovered = ui.rect_contains_pointer(ui.max_rect());
                    // 點了預覽窗格之後的瀏覽鍵（按鍵在畫面開始時就拿走了，見 `take_nav_key`）
                    let jump = self.preview_nav.take().map(|nav| {
                        let (offset, viewport, content) = self.previews.get(&id).map_or((0.0, 0.0, 0.0), |p| {
                            (p.sync.offset, p.sync.viewport_h, p.sync.tops.last().copied().unwrap_or(0.0))
                        });
                        nav_target(nav, offset, viewport, content)
                    });
                    let mut sync = crate::preview_ui::ScrollSync::default();
                    let mut editor_request = None;
                    if let Some(p) = self.previews.get_mut(&id) {
                        let PreviewPane { shown, sync: last, sync_state, .. } = p;
                        let lines: &[usize] = match shown.as_ref().map(|s| &s.rendered) {
                            Some(preview::Rendered::Markdown(_, lines)) if sync_on => lines,
                            _ => &[],
                        };
                        let plan = sync_state.step(&crate::scroll_sync::View {
                            lines,
                            tops: &last.tops,
                            total_lines,
                            editor_line,
                            editor_at_bottom: at_bottom,
                            preview_offset: last.offset,
                            preview_viewport_h: last.viewport_h,
                            editor_view_rows: self.editor.view_rows,
                            preview_hovered,
                        });
                        last.set_offset = jump.or(last.anchor_jump.take()).or(plan.preview_offset);
                        editor_request = plan.editor_line;
                        sync = std::mem::take(last);
                    }
                    if editor_request.is_some() {
                        self.editor.scroll_line_request = editor_request;
                    }
                    // 搜尋面板開著而且有搜尋字串：預覽裡符合的字也標上底色
                    let search = (self.folder.open && !self.find.query.is_empty())
                        .then_some((self.find.query.as_str(), self.find.opts));
                    let target = search.and_then(|(query, opts)| {
                        let current = self.find.current_chars.as_ref()?;
                        let Some(preview::Rendered::Markdown(_, lines)) =
                            self.previews.get(&id).and_then(PreviewPane::rendered)
                        else {
                            return None;
                        };
                        crate::preview_ui::hit_target(&self.doc.buffer, lines, current, query, opts)
                    });
                    crate::preview_ui::set_search_highlight(ui.ctx(), search, target);
                    if let Some(rendered) = self.previews.get(&id).and_then(PreviewPane::rendered) {
                        crate::preview_ui::show(ui, rendered, base_dir.as_deref(), id, &mut sync);
                    }
                    if let Some(p) = self.previews.get_mut(&id) {
                        p.sync = sync;
                    }
                    // 點了 ssh:// 連結：不交給瀏覽器，下一個畫面問要不要連線（`App::ask_next_ssh`）
                    let ssh = crate::open_url::take_ssh_urls(ui.ctx());
                    if !ssh.is_empty() {
                        self.queue_ssh(ssh);
                        ui.ctx().request_repaint();
                    }
                    // 點了指向本機檔案的連結：在編輯器開啟（其他連結已經交給瀏覽器了）
                    if let Some(url) = crate::preview_ui::take_clicked_link(ui.ctx()) {
                        if let crate::preview_ui::LinkTarget::File(path) = crate::preview_ui::classify_link(&url, base_dir.as_deref()) {
                            action = Some(crate::Action::OpenLocalFile(path));
                        }
                    }
                    if let Some(a) = self.preview_menu(ui, id, content) {
                        action = Some(a);
                    }
                }
            }
        });
        action
    }

    /// 預覽的右鍵功能表（Markdown 預覽）：以按下去的位置判斷是哪個區塊，可以複製那個區塊的原始碼
    /// （不放「在編輯器中定位」：同步捲動開著時編輯器本來就會跟著捲過去）。
    /// 文字選取的複製仍然用 Ctrl+C。預覽內容不是整片可以掛 `context_menu` 的單一元件（滑鼠要能點連結、選字），
    /// 所以這裡自己看右鍵事件，用 `Popup` 開在按下去的位置。
    fn preview_menu(
        &self,
        ui: &mut egui::Ui,
        id: PaneId,
        area: egui::Rect,
    ) -> Option<crate::Action> {
        use egui::{PopupKind, SetOpenCommand};
        let ctx = ui.ctx().clone();
        let preview = self.previews.get(&id)?;
        let Some(preview::Rendered::Markdown(_, lines)) = preview.rendered() else {
            return None;
        };
        let menu_id = egui::Id::unique(("preview_menu", id));
        let target_id = menu_id.with("target");
        let total_lines = self.doc.buffer.line_count();
        // 這一幀已經有別的選單開了（例如圖表、公式自己的右鍵功能表）就不要再開
        let busy = egui::Popup::is_any_open(&ctx) && !egui::Popup::is_id_open(&ctx, menu_id);
        let clicked = ctx
            .input(|i| {
                i.pointer
                    .button_clicked(egui::PointerButton::Secondary)
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            })
            .filter(|p| area.contains(*p) && !busy);
        let opened = clicked.and_then(|pos| {
            let y = pos.y - area.min.y + preview.sync.offset;
            let (start, end) =
                crate::scroll_sync::block_at_offset(lines, &preview.sync.tops, total_lines, y)?;
            ctx.data_mut(|d| d.insert_temp(target_id, (pos, start, end)));
            Some(())
        });
        let (pos, start, end) = ctx.data(|d| d.get_temp::<(egui::Pos2, usize, usize)>(target_id))?;
        let mut action = None;
        egui::Popup::new(menu_id, ctx.clone(), pos, ui.layer_id())
            .kind(PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style)
            .gap(0.0)
            .open_memory(opened.map(|_| SetOpenCommand::Bool(true)))
            .show(|ui| {
                if ui.button(t("複製這個區塊的 Markdown 原始碼")).clicked() {
                    let buf = &self.doc.buffer;
                    let from = buf.line_start(start.min(total_lines));
                    let to = if end >= total_lines { buf.len_chars() } else { buf.line_start(end) };
                    let text = buf.slice(from..to);
                    action = Some(crate::Action::CopyText(
                        text.trim_end_matches(['\r', '\n']).to_owned(),
                    ));
                    ui.close();
                }
            });
        action
    }
}


/// 預覽窗格內容用的字級：內文（與按鈕）用 `body`，其他依比例（標題、等寬字、小字）。
/// 只改這個區域的樣式，編輯區和其他介面不受影響。
fn scale_text_styles(ui: &mut egui::Ui, body: f32) {
    for (style, font) in ui.style_mut().text_styles.iter_mut() {
        font.size = match style {
            egui::TextStyle::Small => body * 0.85,
            egui::TextStyle::Heading => body * 1.4,
            egui::TextStyle::Monospace => body * 0.9,
            _ => body,
        };
    }
}

/// 在背景執行緒轉換，結果放進 `slot` 並叫畫面重畫。
fn spawn_render(
    renderer: Renderer,
    text: String,
    path: Option<PathBuf>,
    slot: Arc<Mutex<Option<Rendered>>>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let rendered = preview::render(&renderer, &text, path.as_deref());
        if let Ok(mut s) = slot.lock() {
            *s = Some(rendered);
        }
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod nav_tests {
    use super::*;

    #[test]
    fn navigation_keys_move_by_line_page_or_to_the_ends() {
        // 內容 2000、可視區 400：最多捲到 1600
        assert_eq!(nav_target(PreviewNav::Home, 500.0, 400.0, 2000.0), 0.0);
        assert_eq!(nav_target(PreviewNav::End, 500.0, 400.0, 2000.0), 1600.0, "End 是真正的最底，不是超過的位置");
        assert_eq!(nav_target(PreviewNav::PageDown, 100.0, 400.0, 2000.0), 460.0);
        assert_eq!(nav_target(PreviewNav::PageDown, 1500.0, 400.0, 2000.0), 1600.0, "翻頁不超過最底");
        assert_eq!(nav_target(PreviewNav::PageUp, 100.0, 400.0, 2000.0), 0.0, "不會捲到負的");
        assert_eq!(nav_target(PreviewNav::LineDown, 100.0, 400.0, 2000.0), 148.0);
        assert_eq!(nav_target(PreviewNav::LineDown, 1590.0, 400.0, 2000.0), 1600.0);
        assert_eq!(nav_target(PreviewNav::LineUp, 100.0, 400.0, 2000.0), 52.0);
        // 內容比可視區短：哪裡都不能捲
        assert_eq!(nav_target(PreviewNav::End, 0.0, 400.0, 300.0), 0.0);
        // 可視區很矮時，翻頁至少也要動一行
        assert!(nav_target(PreviewNav::PageDown, 0.0, 10.0, 2000.0) > 0.0);
    }
}
