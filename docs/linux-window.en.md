**English** | [繁體中文](linux-window.md)

[← Back to the README](../README.en.md)

# Linux: rounded window and window buttons

On Wayland, GNOME does not draw window frames for programs; the buttons, rounded corners and shadows of GTK programs are drawn by GTK itself. FEditor does not use GTK, so it draws the same look on its own.

![The window on Linux](images/linux-window.png)

| Part | How | Code |
|---|---|---|
| Rounded corners | The window is transparent and its background is a rounded rectangle with a 12-point radius; corners are square when maximized or full screen | `window_chrome::window_background` |
| Shadow | On Wayland, a subsurface below the main window that extends 28 points on each side; none on X11 | `window_shadow.rs` |
| Button icons | `window-*-symbolic` from the icon theme, otherwise drawn by FEditor | `system_buttons.rs` |
| Button placement | GNOME's `button-layout` setting; always on the right on other desktops | `system_buttons.rs` |
| Resizing | Invisible zones around the window, 5 points wide and 10×10 at the corners, that send `BeginResize` to the window manager | `window_chrome::resize_edges` |

The toolbar layout, dragging the window and the "more" list work as on Windows; see [Custom title bar and Windows 11 Snap Layouts](windows-titlebar.en.md). The switch is `ROUNDED` in `ui/src/window_chrome.rs`, which is `true` only on Linux.

## When changing the UI

- Panels that touch the window edge must not paint their own background, or they cover the rounded corners; pass their frame through `window_chrome::panel_frame`.
- `modal.rs` draws the dialog backdrop with rounded corners for the same reason; the one built into egui is square.
- As on macOS, the status bar is inset on both sides (`window_chrome::bottom_corner_inset`) so the corners do not cut off its content: 8 more points on Linux, which together with the existing 4 equals the corner radius. There is no extra inset when the window fills the screen. In a very narrow window, overflowing content is clipped so nothing is drawn outside the corners.
- The shadow's subsurface shares winit's Wayland connection and must be removed before the window closes (`App::on_exit`).

## Button placement and icons

`button-layout` has the form `left:right`; for example, `close,minimize:` puts close and minimize on the left. Buttons missing from the setting are not shown, and unknown names are ignored.

The placement and the icon theme are read when first needed; restart FEditor after changing them.

`/usr/bin/gsettings` is preferred: a separately installed `gsettings`, such as Homebrew's, cannot see the system's settings and only returns defaults.

## Known limitations

- There is no shadow on X11.
- winit does not report when a window is tiled to half the screen, so its corners stay rounded.
