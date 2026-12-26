**English** | [繁體中文](macos-titlebar.md)

[← Back to README](../README.md)

# macOS: the toolbar doubles as the title bar

On macOS the **main toolbar and the system title bar are one**, in the same style as VSCode: the native red/yellow/green buttons stay at the top left, the toolbar starts to their right, and empty toolbar space drags the window. This page is written as a recipe so other apps built on eframe (egui) can copy it and end up looking the same.

The difference from the [Windows version](windows-titlebar.en.md): on macOS the system title bar is **not removed**, only made transparent with the content extended underneath it. The window buttons, edge resizing, full screen and double-click behavior all stay native, so none of it has to be handled by hand.

| Platform | Title bar | Window buttons | Edge resizing |
|---|---|---|---|
| macOS | System title bar made transparent, toolbar on top of it (this page) | Native red/yellow/green | Handled by the system |
| Windows | Custom drawn (see [windows-titlebar.en.md](windows-titlebar.en.md)) | Custom drawn | Intercepts `WM_NCHITTEST` |
| Linux | Custom (see [linux-window.en.md](linux-window.en.md)) | Custom drawn | Handled by FEditor |

## Overview

1. Turn on three macOS-only window options when creating the window: content extends under the title bar, the title bar has no background of its own, and no title text is drawn.
2. Give the toolbar no padding at the top, and leave room at the left for the red/yellow/green buttons.
3. Use `objc2-app-kit` to attach an empty `NSToolbar` (`unifiedCompact` style) to the window, so the system vertically centers the buttons itself.
4. Detect native full screen and give the room at the left back when entering it.

## Step 1: window options

`ViewportBuilder` in eframe 0.38 (winit 0.30) already has these; no AppKit calls are needed:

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
| `MAC_TOP_PAD` | 1 point | Toolbar top padding. The system puts the red/yellow/green buttons on a center line about 20 points below the top edge of the window; the toolbar buttons' center line is "padding + `BAR_HEIGHT` / 2 (19)", so a padding of 1 lines them up |
| `MIN_WINDOW_WIDTH` | 480 + 78 | The minimum width has to include the room at the left |

How the toolbar panel (`egui::Panel::top`) is set up:

- Top inner margin `MAC_TOP_PAD` (0 on Windows); the other sides keep their defaults.
- The toolbar starts with `ui.add_space(left_inset)` before the first button. `left_inset()` returns 0 in full screen.
- The whole toolbar registers a drag area (`window_chrome::drag_area`), **before the other buttons**, so buttons sit on top and clicking one does not drag the window. The drag area starts at the far left of the padding, covering the reserved room too, so that room drags the window as well.
- macOS draws no app icon (the Dock has it); that spot goes to the red/yellow/green buttons.

## Step 3: vertically aligning the buttons with the toolbar

With content extended under the title bar, the system still places the buttons at the center of the original 28-point title bar. The toolbar is taller, so the buttons look too high. **The fix is to attach an empty `NSToolbar` to the window, in the `unifiedCompact` style**: the system makes the title bar taller and centers the buttons itself, and keeps doing so whatever relayout happens afterwards.

`sync(handle)` in `ui/src/mac_titlebar.rs` does two things:

1. On the first call it creates the `NSToolbar` (`NSToolbar::initWithIdentifier`, no items), calls `setShowsBaselineSeparator(false)`, `window.setToolbar(...)` and `window.setToolbarStyle(.UnifiedCompact)`.
2. Every call returns whether the window is in full screen (see step 4).

Dependency: `objc2-app-kit` (`NSWindow`, `NSView`, `NSToolbar`, `NSToolbarItem` and friends, added for the macOS target only). `NSToolbar` can only be created on the main thread, through `MainThreadMarker::alloc`. It is called at the very top of `App::ui`.

With a `unifiedCompact` title bar the buttons' center line is about 20 points below the top edge of the window. That number is up to the system and cannot be changed, so **alignment is tuned on the toolbar side**: `MAC_TOP_PAD` puts the toolbar buttons' center line at 20 points as well (padding + half the toolbar height). With a different toolbar height it has to be recalculated; for example a 36-point toolbar needs a padding of 2.

### A dead end: moving the buttons by hand

The first idea is to fetch the three buttons with `standardWindowButton(...)`, go two levels up to the title bar container, and set frames to put the buttons where you want them. **This does not work; do not repeat it**:

- When the window title changes, on resize and on entering or leaving full screen, the system relays the title bar out and puts the buttons back at the default position. A terminal program that keeps updating a tab label keeps changing the window title, so the buttons are relaid out all the time and visibly jump.
- The relayout computes positions from **the container's height at that moment**, so making the container taller or shifting it does nothing: with another container size the position after relayout is the same absolute position.
- Observing `NSViewFrameDidChangeNotification` on the buttons and the container and putting them back at once: the relayout sets red, yellow and green one after another, and when we correct halfway through, the later buttons are set back by the system again. Red and yellow stay put, green jumps.
- Scheduling one more correction with `DispatchQueue::main().exec_async`: a display pass slips in between and the jump is still visible.

With the system's own `NSToolbar` all of this goes away.

## Step 4: full screen

In native full screen (the green button) the red/yellow/green buttons disappear, so the room at the left of the toolbar has to be given back.

- **Do not** read egui's `viewport().fullscreen`: macOS native full screen does not always update that flag, and in testing the room at the left did not go away.
- Query `NSWindow.styleMask` for `FullScreen` directly instead (the return value of `mac_titlebar::sync`).
- The result is stored in egui's temporary data by `window_chrome::set_fullscreen`; when it changes, `request_repaint()` is called and the next frame's `left_inset()` returns 0.

## Porting to another eframe app

1. Copy `ui/src/mac_titlebar.rs` (about 50 lines) and the macOS-only `objc2`, `objc2-app-kit` and `objc2-foundation` dependencies in `Cargo.toml`.
2. Set up `ViewportBuilder` as in step 1.
3. Toolbar panel: top padding 1, 78 points of room at the start (0 in full screen), a drag area over the whole bar.
4. At the start of every frame call `mac_titlebar::sync(frame)` (the first call attaches the empty toolbar) and store the returned full-screen state for step 4's use.
5. Check the alignment by eye and tune `MAC_TOP_PAD`.

For a consistent look across apps, copy these values as they are: 78 points of room at the left, 1 point of top padding, a 38-point toolbar content height, 34-point toolbar buttons.

## Known limitations

- The position of the red/yellow/green buttons, horizontal and vertical, is entirely up to the system; the only thing to tune here is the toolbar, to match it.
- Double-clicking empty space sends `Maximized(!current)`; it does not follow "System Settings → Desktop & Dock → Double-click a window's title bar to" (zoom, minimize, do nothing).
- The title bar height (buttons' center line at about 20 points) comes from the system's `unifiedCompact` style; if a later macOS changes that number, `MAC_TOP_PAD` has to be tuned again.
