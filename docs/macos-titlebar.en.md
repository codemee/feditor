**English** | [繁體中文](macos-titlebar.md)

[← Back to README](../README.md)

# macOS: the toolbar doubles as the title bar

On macOS the **main toolbar and the system title bar are one**, in the same style as VSCode: the native red/yellow/green buttons stay at the top left, the toolbar starts to their right, and empty toolbar space drags the window. This page is written as a recipe so other apps built on eframe (egui) can copy it and end up looking the same.

The difference from the [Windows version](windows-titlebar.en.md): on macOS the system title bar is **not removed**, only made transparent with the content extended underneath it. The window buttons, edge resizing, full screen and double-click behavior all stay native, so none of it has to be handled by hand.

| Platform | Title bar | Window buttons | Edge resizing |
|---|---|---|---|
| macOS | System title bar made transparent, toolbar on top of it (this page) | Native red/yellow/green | Handled by the system |
| Windows | Custom drawn (see [windows-titlebar.en.md](windows-titlebar.en.md)) | Custom drawn | Intercepts `WM_NCHITTEST` |
| Linux | Native | Native | Handled by the system |

## Overview

1. Turn on three macOS-only window options when creating the window: content extends under the title bar, the title bar has no background of its own, and no title text is drawn.
2. Give the toolbar no padding at the top, and leave room at the left for the red/yellow/green buttons.
3. Use `objc2-app-kit` to adjust the container the system puts the buttons in, so they are vertically centered with the toolbar.
4. Detect native full screen and give the room at the left back when entering it.

## Step 1: window options

`ViewportBuilder` in eframe 0.37 (winit 0.30) already has these; no AppKit calls are needed:

```rust
egui::ViewportBuilder::default()
    .with_fullsize_content_view(true) // content extends under the title bar
    .with_titlebar_shown(false)       // transparent title bar (despite the name, it means "draw no title bar background")
    .with_title_shown(false)          // no title text
```

- The window title (what the Dock, Mission Control and the Window menu show) is still set as usual; it just isn't drawn in the window.
- `with_titlebar_buttons_shown` is not used: the buttons are shown by default.
- `with_titlebar_transparent` does **not exist**; the transparent title bar is `with_titlebar_shown(false)`.
- These options only take effect on macOS and are ignored elsewhere, but this project still wraps them in `window_chrome::MAC` to make the intent explicit.

## Step 2: toolbar layout

`ui/src/window_chrome.rs` splits "toolbar doubles as title bar" and "custom drawn window buttons" into two concepts:

| Constant | Meaning | Windows | macOS |
|---|---|---|---|
| `CUSTOM` | Custom window buttons, system title bar removed | yes | no |
| `MAC` | macOS | no | yes |
| `EXTENDED` | Toolbar doubles as title bar (content reaches the top edge) | yes | yes |

Values:

| Item | Value | Notes |
|---|---|---|
| `MAC_LEFT_WIDTH` | 78 points | Width reserved at the left for the red/yellow/green buttons; enough in practice |
| `BAR_HEIGHT` | button height + 4 (38 points) | Toolbar content height |
| Toolbar top padding | 3 points | Makes the space above and below the toolbar look equal, and lines the toolbar buttons up with the red/yellow/green buttons |
| `MIN_WINDOW_WIDTH` | 480 + 78 | The minimum width has to include the room at the left |

How the toolbar panel (`egui::Panel::top`) is set up:

- Top inner margin 3 (0 on Windows); the other sides keep their defaults.
- The toolbar starts with `ui.add_space(left_inset)` before the first button. `left_inset()` returns 0 in full screen.
- The whole toolbar registers a drag area (`window_chrome::drag_area`), **before the other buttons**, so buttons sit on top and clicking one does not drag the window. The drag area starts at the far left of the padding, covering the reserved room too, so that room drags the window as well.
- macOS draws no app icon (the Dock has it); that spot goes to the red/yellow/green buttons.

## Step 3: vertically aligning the buttons with the toolbar

With content extended under the title bar, the system still places the buttons at the center of the original 28-point title bar. The toolbar is taller, so the buttons look too high. AppKit has no public API to move the three buttons; the trick is to **make the container they live in taller**:

```
NSWindow
 └ close button's superview.superview = NSTitlebarContainerView   ← adjust its frame
     └ NSTitlebarView
         └ the red, yellow and green buttons
```

`sync(handle, bar_height)` in `ui/src/mac_titlebar.rs`:

1. Get the `NSView` through `raw-window-handle`, then the `NSWindow`.
2. Take `standardWindowButton(.closeButton)`; two levels up is the title bar container.
3. Set the container's frame to "height = `bar_height`, flush with the top of the content area".
4. If the frame is already right, do nothing. The system restores the container on resize and when entering or leaving full screen, so **call it every frame** and only set when different; it costs almost nothing.
5. The `NUDGE_UP` constant moves everything up or down; it is 0 now (alignment comes from the 3-point top padding of the toolbar).

Dependencies: `objc2-app-kit` (only `NSWindow`, `NSView`, `NSButton`, `NSControl`, `NSResponder` and `NSApplication`) and `NSGeometry` on `objc2-foundation`, added for the macOS target only.

It is called at the very top of `App::ui`, once per frame.

### Tuning the alignment

Other apps have other toolbar heights, so alignment has to be checked by eye:

- Buttons look **too low**: increase the toolbar top padding, or increase `NUDGE_UP`.
- Buttons look **too high**: decrease the toolbar top padding.
- First make the space above and below the toolbar look equal, then fine tune the buttons with `NUDGE_UP`, not the other way around.

## Step 4: full screen

In native full screen (the green button) the red/yellow/green buttons disappear, so the room at the left of the toolbar has to be given back.

- **Do not** read egui's `viewport().fullscreen`: macOS native full screen does not always update that flag, and in testing the room at the left did not go away.
- Query `NSWindow.styleMask` for `FullScreen` directly instead (the return value of `mac_titlebar::sync`).
- The result is stored in egui's temporary data by `window_chrome::set_fullscreen`; when it changes, `request_repaint()` is called and the next frame's `left_inset()` returns 0.
- In full screen `sync` returns early and leaves the title bar container alone.

## Porting to another eframe app

1. Copy `ui/src/mac_titlebar.rs` (about 60 lines) and the two macOS-only dependencies in `Cargo.toml`.
2. Set up `ViewportBuilder` as in step 1.
3. Toolbar panel: top padding 3, 78 points of room at the start (0 in full screen), a drag area over the whole bar.
4. At the start of every frame call `mac_titlebar::sync(frame, toolbar height)` and store the returned full-screen state for step 3's use.
5. Check the alignment by eye and tune the top padding and `NUDGE_UP`.

For a consistent look across apps, copy these values as they are: 78 points of room at the left, 3 points of top padding, 34-point toolbar buttons.

## Known limitations

- The horizontal position of the red/yellow/green buttons is up to the system; only the vertical position is adjusted here.
- Double-clicking empty space sends `Maximized(!current)`; it does not follow "System Settings → Desktop & Dock → Double-click a window's title bar to" (zoom, minimize, do nothing).
- The container height is checked every frame, so while the user is dragging the window edge, if the system happens to restore it, the buttons can be off for at most one frame.
