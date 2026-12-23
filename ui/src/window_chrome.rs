//! 主工具列兼任視窗標題列。
//!
//! - Windows：系統標題列拿掉自繪。最左邊是應用程式圖示，最右邊是最小化、最大化（還原）、關閉三顆鈕；
//!   視窗邊緣縮放自己處理（見 `win_frame`）。技術細節見 `docs/windows-titlebar.md`。
//! - macOS：保留系統的紅黃綠按鈕，標題列透明、內容延伸到它底下，工具列左邊空出按鈕的位置
//!   （按鈕的垂直對齊與全螢幕偵測見 `mac_titlebar`）。技術細節見 `docs/macos-titlebar.md`。
//! - Linux：和 Windows 一樣拿掉系統標題列、自繪三顆視窗按鈕與一圈 1 像素的邊框；
//!   視窗邊緣縮放由 `resize_edges` 處理（請視窗管理員接手縮放，X11 與 Wayland 都能用）。
//!
//! 工具列的空白處可以拖曳視窗，雙按切換最大化。
//! 視窗標題（工作列、Alt+Tab、Dock 看到的檔名）仍然照常設定，只是不畫在視窗裡。

use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, ViewportCommand, vec2,
};

use crate::icons::BUTTON_HEIGHT;
use feditor_core::i18n::t;

/// 這個平台是否自繪視窗按鈕（Windows、Linux）：系統標題列拿掉，最小化、最大化、關閉都自己畫。
pub const CUSTOM: bool = cfg!(any(windows, target_os = "linux"));

/// macOS：保留系統的紅黃綠按鈕，標題列改成透明，內容延伸到它底下，工具列兼任標題列。
pub const MAC: bool = cfg!(target_os = "macos");

/// 工具列是否兼任標題列（內容延伸到視窗最上緣）。
pub const EXTENDED: bool = CUSTOM || MAC;

/// macOS 工具列左邊留給紅黃綠按鈕的寬度（全螢幕時按鈕消失，不留）。
pub const MAC_LEFT_WIDTH: f32 = 78.0;

/// 記下目前是否全螢幕（原生查到的，egui 的全螢幕旗標在 macOS 的原生全螢幕不會更新）。回傳是否有變。
pub fn set_fullscreen(ctx: &egui::Context, fs: bool) -> bool {
    let id = egui::Id::unique("mac_fullscreen");
    let old = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    ctx.data_mut(|d| d.insert_temp(id, fs));
    old != fs
}

/// macOS 工具列上方的內縮：系統把紅黃綠按鈕放在離視窗上緣約 20pt 的中線上（`unifiedCompact` 標題列），
/// 工具列按鈕的中線是「內縮 + 工具列高的一半（19）」，所以內縮 1 才會對齊。
pub const MAC_TOP_PAD: i8 = 1;

/// 目前工具列左邊要留給系統按鈕的寬度。
pub fn left_inset(ctx: &egui::Context) -> f32 {
    if MAC
        && !ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::unique("mac_fullscreen"))
                .unwrap_or(false)
        })
    {
        MAC_LEFT_WIDTH
    } else {
        0.0
    }
}

/// macOS 圓角視窗的底部兩角會削到貼著邊的內容：狀態列左右要再往內縮這麼多（全螢幕沒有圓角，不縮）。
pub const MAC_BOTTOM_CORNER_INSET: i8 = 6;

/// 目前狀態列左右要額外內縮的寬度。
pub fn bottom_corner_inset(ctx: &egui::Context) -> i8 {
    let fullscreen = ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::unique("mac_fullscreen"))
            .unwrap_or(false)
    });
    if MAC && !fullscreen {
        MAC_BOTTOM_CORNER_INSET
    } else {
        0
    }
}

/// 視窗的最小寬度：放得下應用程式圖示、「更多」鈕、一點可拖曳的空白和三顆視窗按鈕。
/// 工具列放不下的按鈕會收進「更多」，所以不必寬到放下全部。
pub const MIN_WINDOW_WIDTH: f32 = if MAC { 480.0 + MAC_LEFT_WIDTH } else { 480.0 };

/// 工具列右邊固定留給三顆視窗按鈕的寬度（只有自繪標題列才有）。
pub const RIGHT_WIDTH: f32 = if CUSTOM {
    3.0 * BUTTON_WIDTH + 12.0
} else {
    0.0
};

/// 視窗按鈕的寬度（高度和工具列按鈕一樣）。
const BUTTON_WIDTH: f32 = 40.0;
/// 應用程式圖示的邊長。
const ICON_SIZE: f32 = 24.0;
/// 圖示上下各留的空白。
const ICON_MARGIN: f32 = 9.0;

/// 工具列（兼標題列）的高度：自繪標題列時由圖示加上下留白決定，其他按鈕在這個高度裡垂直置中。
pub const BAR_HEIGHT: f32 = if CUSTOM {
    ICON_SIZE + 2.0 * ICON_MARGIN
} else if MAC {
    BUTTON_HEIGHT + 4.0
} else {
    BUTTON_HEIGHT
};
/// 關閉鈕滑鼠移上去的底色（Windows 慣用的紅色）。
const CLOSE_HOVER: Color32 = Color32::from_rgb(232, 17, 35);

/// 工具列最左邊的應用程式圖示。
pub fn app_icon(ui: &mut Ui) {
    // 先配一個和工具列等高的格子，圖示再畫在正中央（直接 add 會貼著列的上緣）
    let (slot, _) = ui.allocate_exact_size(vec2(ICON_SIZE + 4.0, BAR_HEIGHT), Sense::hover());
    // 用 256 像素的大圖縮到這麼小，細線會糊掉；ico 裡有手工調過線條粗細的小尺寸，依實際像素數挑最接近的
    // （工作列、Alt+Tab 用的也是這些），而且圖放在整數像素的位置，才不會被插值弄糊
    let ppp = ui.ctx().pixels_per_point();
    let wanted = (ICON_SIZE * ppp).round();
    let source = if wanted <= 24.0 {
        egui::include_image!("../assets/icon-24.png")
    } else if wanted <= 32.0 {
        egui::include_image!("../assets/icon-32.png")
    } else {
        egui::include_image!("../assets/icon-48.png")
    };
    let snap = |v: f32| (v * ppp).round() / ppp;
    let size = wanted / ppp;
    let min = Pos2::new(
        snap(slot.center().x - size / 2.0),
        snap(slot.center().y - size / 2.0),
    );
    egui::Image::new(source).paint_at(ui, Rect::from_min_size(min, vec2(size, size)));
}

/// 視窗邊緣可以抓來縮放的寬度。
#[cfg(target_os = "linux")]
const RESIZE_EDGE: f32 = 5.0;

/// Linux：沒有系統標題列也就沒有系統的縮放邊框，所以自己在視窗四周與四角放一圈看不見的區域，
/// 按下去就請視窗管理員開始縮放（`BeginResize`），滑過去換成對應方向的游標；並畫一圈 1 像素的邊框。
/// 最大化、全螢幕時不需要，也不畫。
#[cfg(target_os = "linux")]
pub fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon, Id, LayerId, Order, ResizeDirection as Dir};
    let (maximized, fullscreen) =
        ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
    if maximized || fullscreen {
        return;
    }
    let rect = ctx.content_rect();
    let layer = LayerId::new(Order::Foreground, Id::new("window_resize_edges"));
    let color = ctx.global_style().visuals.widgets.noninteractive.bg_stroke.color;
    ctx.layer_painter(layer)
        .rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, color), egui::StrokeKind::Inside);
    let e = RESIZE_EDGE;
    let corner = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), vec2(e * 2.0, e * 2.0));
    // 先登記四邊，再登記四角：重疊的地方四角優先
    let zones = [
        (Rect::from_min_max(Pos2::new(rect.left() + e * 2.0, rect.top()), Pos2::new(rect.right() - e * 2.0, rect.top() + e)), Dir::North, CursorIcon::ResizeNorth),
        (Rect::from_min_max(Pos2::new(rect.left() + e * 2.0, rect.bottom() - e), Pos2::new(rect.right() - e * 2.0, rect.bottom())), Dir::South, CursorIcon::ResizeSouth),
        (Rect::from_min_max(Pos2::new(rect.left(), rect.top() + e * 2.0), Pos2::new(rect.left() + e, rect.bottom() - e * 2.0)), Dir::West, CursorIcon::ResizeWest),
        (Rect::from_min_max(Pos2::new(rect.right() - e, rect.top() + e * 2.0), Pos2::new(rect.right(), rect.bottom() - e * 2.0)), Dir::East, CursorIcon::ResizeEast),
        (corner(rect.left(), rect.top()), Dir::NorthWest, CursorIcon::ResizeNorthWest),
        (corner(rect.right() - e * 2.0, rect.top()), Dir::NorthEast, CursorIcon::ResizeNorthEast),
        (corner(rect.left(), rect.bottom() - e * 2.0), Dir::SouthWest, CursorIcon::ResizeSouthWest),
        (corner(rect.right() - e * 2.0, rect.bottom() - e * 2.0), Dir::SouthEast, CursorIcon::ResizeSouthEast),
    ];
    egui::Area::new(Id::new("window_resize_area"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            for (i, (zone, dir, cursor)) in zones.into_iter().enumerate() {
                let response = ui.interact(zone, Id::new(("window_resize", i)), Sense::drag());
                if response.hovered() || response.dragged() {
                    ctx.set_cursor_icon(cursor);
                }
                if response.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                }
            }
        });
}

#[cfg(not(target_os = "linux"))]
pub fn resize_edges(_: &egui::Context) {}

/// 把 `rect`（整條工具列）登記成拖曳視窗的區域。要在工具列的其他元件**之前**呼叫，
/// 這樣按鈕在它上面，點到按鈕不會變成拖曳視窗。
pub fn drag_area(ui: &mut Ui, rect: Rect) {
    let response = ui.interact(
        rect,
        ui.make_persistent_id("window_drag"),
        Sense::click_and_drag(),
    );
    let ctx = ui.ctx();
    if response.drag_started_by(egui::PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if response.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized(ctx)));
    }
}

fn is_maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// 最小化、最大化（還原）、關閉三顆鈕。放在由右往左排的版面裡：先放的在最右邊，所以先畫關閉鈕。
pub fn buttons(ui: &mut Ui) {
    // 三顆鈕緊貼在一起（滑過去的底色填滿整格）
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        buttons_inner(ui);
    });
}

fn buttons_inner(ui: &mut Ui) {
    let maximized = is_maximized(ui.ctx());
    if caption_button(ui, Kind::Close, t("關閉視窗")).clicked() {
        // 走一般的關閉流程：有未儲存的修改會先詢問
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    let (kind, tip) = if maximized {
        (Kind::Restore, t("還原視窗"))
    } else {
        (Kind::Maximize, t("最大化視窗"))
    };
    if caption_button(ui, kind, tip).clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if caption_button(ui, Kind::Minimize, t("最小化視窗")).clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

fn caption_button(ui: &mut Ui, kind: Kind, tip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(BUTTON_WIDTH, BAR_HEIGHT), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        // Windows：最大化鈕上的滑鼠訊息由系統接手（為了貼齊版面選單），egui 看不到懸停，要問原生那邊
        let is_max = matches!(kind, Kind::Maximize | Kind::Restore);
        #[cfg(windows)]
        let native_hover = is_max && {
            crate::win_frame::set_max_button(rect, ui.ctx().pixels_per_point());
            crate::win_frame::max_button_hovered()
        };
        #[cfg(not(windows))]
        let native_hover = {
            let _ = is_max;
            false
        };
        let hot = response.hovered() || response.is_pointer_button_down_on() || native_hover;
        let close_hot = kind == Kind::Close && hot;
        if hot {
            let fill = if close_hot {
                CLOSE_HOVER
            } else {
                visuals.weak_bg_fill
            };
            // 和 Windows 的標題列一樣：底色填滿整格，沒有圓角
            ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
        }
        let color = if close_hot {
            Color32::WHITE
        } else {
            visuals.fg_stroke.color
        };
        draw_glyph(ui, kind, rect.center(), Stroke::new(1.0, color));
    }
    response.on_hover_text(tip)
}

/// 在 `c` 為中心的 10×10 範圍畫出圖形。座標取整數再加 0.5，1 像素的線才不會糊掉。
fn draw_glyph(ui: &Ui, kind: Kind, c: Pos2, stroke: Stroke) {
    let c = Pos2::new(c.x.round() + 0.5, c.y.round() + 0.5);
    let p = |dx: f32, dy: f32| Pos2::new(c.x + dx, c.y + dy);
    let painter = ui.painter();
    match kind {
        Kind::Minimize => {
            painter.line_segment([p(-5.0, 0.0), p(5.0, 0.0)], stroke);
        }
        Kind::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(10.0, 10.0)),
                CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        Kind::Restore => {
            // 前面的方框，加上藏在它後面、露出右上角的那一個
            painter.rect_stroke(
                Rect::from_min_max(p(-5.0, -3.0), p(3.0, 5.0)),
                CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line(
                vec![
                    p(-3.0, -3.0),
                    p(-3.0, -5.0),
                    p(5.0, -5.0),
                    p(5.0, 3.0),
                    p(3.0, 3.0),
                ],
                stroke,
            );
        }
        Kind::Close => {
            painter.line_segment([p(-5.0, -5.0), p(5.0, 5.0)], stroke);
            painter.line_segment([p(-5.0, 5.0), p(5.0, -5.0)], stroke);
        }
    }
}
