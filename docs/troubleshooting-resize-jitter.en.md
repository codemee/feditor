**English** | [繁體中文](troubleshooting-resize-jitter.md)

# Troubleshooting log: the window shakes while dragging its edge

> This analysis was done with eframe/egui 0.37. 0.31.0 moved to 0.38, and these findings have not been re-checked on it.

> Two rounds of user comparisons on `experiment/dx12-resize` confirm that **DX12/Visual stays stable while DX12/Hwnd jitters**, including after restoring stock wgpu-hal 30.0.1. The branch uses DirectComposition without OpenGL or a RESTART backport. See the [experiment record](dx12-resize-experiment.md) (Chinese). The OpenGL flow below records the original workaround.

> A technical write-up for whoever hits something similar: how it was found, how the search was narrowed, how it was fixed. For usage, see the [README](../README.en.md).

## Symptom

| Item | Detail |
|---|---|
| Trigger | Dragging the **bottom** edge of the window to change its height |
| Scope | The whole editor area (and the preview pane too, when open) |
| Stops | As soon as the mouse stops, everything settles |
| Conditions | Any document; happens without the preview open |
| Versions | The released 0.15.0 does it too, so it is not caused by new changes |

## First, rule out our own layout

The first suspect was sync scroll and the preview pushing the editor around (that did get fixed in the same round: see CHANGELOG 0.17.0). But logging 1677 frames showed that **the editor's layout numbers were identical on every frame**.

- Conclusion: what the program computes is stable; the shaking happens between "frame done" and "frame shown in the window".
- It matches the user's description: "it feels like every line moves while dragging the edge": the old frame is stretched, then replaced by the new one.

## Experiments

| What was tried | Result |
|---|---|
| Present mode `AutoNoVsync` (no vsync wait) | Better, still shaking |
| At most one frame queued (`desired_maximum_frame_latency = 1`) | About the same |
| Handling `WM_NCCALCSIZE`, extra repaints while resizing | About the same |
| Present mode `Mailbox` | Same shaking |
| **Vulkan** backend | Crashes on this machine at startup (0xC0000005) |
| **DX12** backend (the old default) | Shakes |
| **OpenGL** backend (`WGPU_BACKEND=gl`) | **No shaking at all** |

## Initial diagnosis (root cause not yet verified)

- The Windows/DX12 symptoms resembled an old frame being stretched and then replaced. Layout logs and backend comparisons implicated presentation, but did not directly measure swapchain or DWM timing.
- OpenGL avoided the symptom on the tested machine. This does not establish that DX12 must jitter or that OpenGL never does.

## 2026-12-10: upstream investigation and removal criteria

**The source investigation identified matching upstream mechanisms and fixes.** At that stage it checked source, history and reports without GUI reproduction. Subsequent user comparisons narrowed the difference to Hwnd versus Visual presentation; see the experiment record linked at the top.

The lockfile selects eframe/egui-wgpu 0.37.0, wgpu/wgpu-hal 30.0.1 and winit 0.30.13. Their local Cargo registry sources show:

| Component | Finding |
|---|---|
| winit, `src/platform_impl/windows/event_loop.rs` | Emits `Resized` from `WM_SIZE`; reacting immediately can still miss the earlier window-rectangle transition. |
| eframe, `src/native/wgpu_integration.rs::on_window_event` | Sets `repaint_asap` for a valid resize and returns `RepaintNow` when repaint is requested. A synchronous repaint path already exists. |
| wgpu-hal, `src/dx12/mod.rs` | Uses `DXGI_SCALING_STRETCH`; `Queue::present` does not use `DXGI_PRESENT_RESTART`. |
| wgpu-types, `src/backend.rs` | Defaults to `Dx12SwapchainKind::DxgiFromHwnd`; the previous DX12 comparison does not establish DirectComposition behavior. |

Two upstream changes explain why simply changing vsync or queue depth may not suffice:

1. [wgpu #10548](https://github.com/gfx-rs/wgpu/pull/10548), merged on 2026-11-14, discards queued frames of the old size on the first present after swapchain creation/resize. This fix ships in [wgpu 31.0.0](https://github.com/gfx-rs/wgpu/releases/tag/v31.0.0), but is absent from our 30.0.1. See also [Microsoft's flag documentation](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/dxgi-present).
2. [winit #4740](https://github.com/rust-windowing/winit/pull/4740) proposes delivering resize events synchronously inside `WM_NCCALCSIZE`, before Windows commits the new rectangle. A connected GitHub query on 2026-12-10 confirmed it remains open. The upstream experiment also uses DirectComposition; upgrading wgpu alone does not guarantee smooth resizing on every edge.

FEditor has an additional integration constraint: `ui/src/win_frame.rs::frame_proc` handles `WM_NCCALCSIZE` and returns without forwarding it to winit. A future early-resize fix must account for this interception. Simply calling the original procedure can overwrite our custom-frame geometry; size calculation and event delivery must be designed together.

Validate in this order before removing the OpenGL default:

1. Compare a minimal eframe window with native decorations against the custom frame, keeping DX12 fixed. Record GPU/driver, DPI, actual backend and presentation mode.
2. Compare wgpu 30.0.1 against the upstream fix using compatible eframe dependencies or an isolated backport. egui-wgpu 0.37 depends on `wgpu = "30.0"`; adding a separate wgpu 31 dependency will not replace that rendering path.
3. Compare `WGPU_DX12_PRESENTATION_SYSTEM=Hwnd` and `Visual`, then test early resize delivery. Include all edges and corners: left/top drags also move the origin.
4. Trace sizes/times across `WM_NCCALCSIZE`, `WM_SIZE`, configure and present, with slow-motion capture or presentation tracing. Establish that the same DX12 configuration jitters before the fix and stays stable after it.
5. Recheck maximize/restore, Snap, multiple monitors/DPI, auto-hidden taskbars and math/diagram textures. Evaluate the one-pixel exception in `maximized_area()` separately after validation; preserve correct work-area maximization.

OpenGL was retained during the source investigation; the subsequent experiment branch uses DX12/Visual. The Vulkan access violation still needs a faulting module/stack. Math color blocks were also reported with DX12 and cannot be attributed to switching to OpenGL. Likewise, observing `WM_DISPLAYCHANGE` alongside unwanted restore does not establish the driver's causal behavior.

## Current workaround

`wgpu_options()` in `ui/src/main.rs`:

```mermaid
flowchart TD
    A{"Is WGPU_BACKEND unset?"}
    A -- yes --> B{"Can OpenGL give an adapter?"}
    B -- yes --> C["Use OpenGL"]
    B -- no --> D["Fall back to DX12<br/>(Vulkan crashes on this machine)"]
    A -- no --> E["Do what the user said<br/>(dx12 / vulkan / gl)"]
```

- The present mode is also `AutoNoVsync` with at most one queued frame. egui only repaints on change, so this does not cost extra power.
- To go back to DX12 or pick another backend, set the `WGPU_BACKEND` environment variable (`dx12`, `vulkan`, `gl`) before starting.
- Windows only; macOS and Linux are unchanged.

## Pitfalls

- At first `main()` set `WGPU_BACKEND` to `dx12` right at the start (to dodge the Vulkan crash), so the later "choose OpenGL only if the variable is unset" check could never be true. The backend choice is now all in `wgpu_options()`, which sets `dx12` only when OpenGL is unusable.
- The quickest way to see which backend is running is to print `adapter.get_info()` when the window is created.
- Changing the backend changes texture behaviour, so re-check formulas and diagrams for color blocks afterwards; see [Troubleshooting log: color blocks on formulas](troubleshooting-math-color-blocks.en.md).
