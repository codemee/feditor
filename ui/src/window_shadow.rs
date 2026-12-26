//! 視窗外圍的陰影。
//!
//! GNOME 不替程式畫陰影。主視窗的範圍由 winit 決定，不能往外留空間，
//! 所以在它底下另放一個子表面，四周各多出 [`MARGIN`]。X11 沒有子表面，不畫陰影。

use std::cell::RefCell;
use std::ffi::c_void;
use std::io::Write;
use std::os::fd::{AsFd, FromRawFd};
use std::ptr::NonNull;

use eframe::egui;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_subcompositor,
    wl_subsurface, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};

/// 陰影往視窗外延伸多遠。
const MARGIN: i32 = 28;
/// 陰影比視窗往下偏一點。
const DROP: f32 = 3.0;

/// 要畫的陰影；`None` 表示不顯示。
#[derive(Clone, Copy, PartialEq)]
struct Look {
    width: i32,
    height: i32,
    focused: bool,
}

struct Shadow {
    queue: EventQueue<Events>,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    subsurface: wl_subsurface::WlSubsurface,
    look: Option<Look>,
}

thread_local! {
    static SHADOW: RefCell<Option<Shadow>> = const { RefCell::new(None) };
}

/// `display` 與 `window` 是 winit 的連線與主視窗，在 [`stop`] 之前必須有效。
pub fn start(display: NonNull<c_void>, window: NonNull<c_void>) {
    SHADOW.set(create(display, window));
}

fn create(display: NonNull<c_void>, window: NonNull<c_void>) -> Option<Shadow> {
    // SAFETY: 視窗與連線關閉之前會呼叫 `stop`
    let connection =
        Connection::from_backend(unsafe { Backend::from_foreign_display(display.as_ptr().cast()) });
    // SAFETY: 主視窗的表面屬於同一條連線，在 `stop` 之前都有效
    let id =
        unsafe { ObjectId::from_ptr(wl_surface::WlSurface::interface(), window.as_ptr().cast()) };
    let window = wl_surface::WlSurface::from_id(&connection, id.ok()?).ok()?;
    let (globals, queue) = registry_queue_init::<Events>(&connection).ok()?;
    let handle = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&handle, 1..=4, ()).ok()?;
    let subcompositor: wl_subcompositor::WlSubcompositor = globals.bind(&handle, 1..=1, ()).ok()?;
    let shm = globals.bind(&handle, 1..=1, ()).ok()?;
    let surface = compositor.create_surface(&handle, ());
    let subsurface = subcompositor.get_subsurface(&surface, &window, &handle, ());
    subsurface.place_below(&window);
    subsurface.set_position(-MARGIN, -MARGIN);
    // 空的區域：滑鼠事件交給底下的視窗
    let region = compositor.create_region(&handle, ());
    surface.set_input_region(Some(&region));
    region.destroy();
    Some(Shadow {
        queue,
        shm,
        surface,
        subsurface,
        look: None,
    })
}

/// 每一幀呼叫；大小或焦點改變時重畫，和主視窗的下一個畫面同時生效。
pub fn update(ctx: &egui::Context, visible: bool) {
    let size = ctx.content_rect().size() * ctx.zoom_factor();
    let look = Look {
        width: size.x.round() as i32,
        height: size.y.round() as i32,
        focused: ctx.input(|i| i.focused),
    };
    let look = (visible && look.width > 0 && look.height > 0).then_some(look);
    SHADOW.with_borrow_mut(|shadow| {
        if let Some(shadow) = shadow {
            // 收回系統用完的緩衝區
            let _ = shadow.queue.dispatch_pending(&mut Events);
            if shadow.look != look && shadow.draw(look).is_some() {
                shadow.look = look;
            }
        }
    });
}

/// 視窗關閉之前呼叫。
pub fn stop() {
    if let Some(shadow) = SHADOW.take() {
        shadow.subsurface.destroy();
        shadow.surface.destroy();
        let _ = shadow.queue.flush();
    }
}

impl Shadow {
    fn draw(&self, look: Option<Look>) -> Option<()> {
        if let Some(look) = look {
            let (width, height) = (look.width + 2 * MARGIN, look.height + 2 * MARGIN);
            let pixels = pixels(look);
            // SAFETY: 名稱是有效的字串，成功時得到只有這裡使用的檔案
            let mut file = unsafe {
                let file = libc::memfd_create(c"feditor-shadow".as_ptr(), libc::MFD_CLOEXEC);
                (file >= 0).then(|| std::fs::File::from_raw_fd(file))?
            };
            file.write_all(&pixels).ok()?;
            let handle = self.queue.handle();
            let size = i32::try_from(pixels.len()).ok()?;
            let pool = self.shm.create_pool(file.as_fd(), size, &handle, ());
            let format = wl_shm::Format::Argb8888;
            let buffer = pool.create_buffer(0, width, height, width * 4, format, &handle, ());
            pool.destroy();
            self.surface.attach(Some(&buffer), 0, 0);
            self.surface.damage(0, 0, width, height);
        } else {
            self.surface.attach(None, 0, 0);
        }
        self.surface.commit();
        self.queue.flush().ok()
    }
}

/// 黑色、只有透明度不同的像素。
fn pixels(look: Look) -> Vec<u8> {
    let radius = crate::window_chrome::WINDOW_RADIUS;
    let (width, height) = (look.width + 2 * MARGIN, look.height + 2 * MARGIN);
    let strength = if look.focused { 0.42 } else { 0.25 };
    let half = egui::vec2(look.width as f32, look.height as f32) / 2.0;
    let mut pixels = vec![0; (width * height * 4) as usize];
    // 視窗蓋住的部分不必算，只留下圓角露出來的地方
    let covered = MARGIN + radius.ceil() as i32;
    for y in 0..height {
        let middle = (covered..height - covered).contains(&y);
        let mut x = 0;
        while x < width {
            if middle && x == covered && width > 2 * covered {
                x = width - covered;
            }
            // 到圓角矩形邊緣的距離
            let dx = (x as f32 + 0.5 - width as f32 / 2.0).abs() - half.x + radius;
            let dy = (y as f32 + 0.5 - height as f32 / 2.0 - DROP).abs() - half.y + radius;
            let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            let fade = (1.0 - distance.max(0.0) / (MARGIN as f32 - DROP)).max(0.0);
            pixels[((y * width + x) * 4 + 3) as usize] = (strength * fade.powi(3) * 255.0) as u8;
            x += 1;
        }
    }
    pixels
}

struct Events;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for Events {
    fn event(
        _: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            buffer.destroy();
        }
    }
}

delegate_noop!(Events: wl_compositor::WlCompositor);
delegate_noop!(Events: wl_region::WlRegion);
delegate_noop!(Events: wl_shm_pool::WlShmPool);
delegate_noop!(Events: wl_subcompositor::WlSubcompositor);
delegate_noop!(Events: wl_subsurface::WlSubsurface);
delegate_noop!(Events: ignore wl_shm::WlShm);
delegate_noop!(Events: ignore wl_surface::WlSurface);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_fades_outwards() {
        let look = |width, height, focused| Look {
            width,
            height,
            focused,
        };
        let drawn = pixels(look(300, 200, true));
        let row = 300 + 2 * MARGIN;
        let alpha = |x: i32, y: i32| drawn[((y * row + x) * 4 + 3) as usize];
        let middle = 100 + MARGIN;
        assert_eq!(alpha(0, middle), 0, "最外圈完全透明");
        assert!(alpha(MARGIN - 1, middle) > alpha(MARGIN / 2, middle));
        assert!(
            alpha(MARGIN + 1, MARGIN + 1) > 0,
            "圓角露出來的地方要有陰影"
        );
        let below = alpha(row / 2, MARGIN + 200 + 5);
        assert!(below > alpha(row / 2, MARGIN - 6), "陰影偏下");
        let faint = pixels(look(300, 200, false));
        assert!(faint.iter().max() < drawn.iter().max());
        // 比圓角還小的視窗也不能出錯
        assert_eq!(pixels(look(4, 4, true)).len(), (60 * 60 * 4) as usize);
    }
}
