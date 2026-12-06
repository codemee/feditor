**English** | [繁體中文](troubleshooting-resize-jitter.md)

# Troubleshooting log: the window shakes while dragging its edge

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

## Cause

- eframe 0.37 uses wgpu. On Windows, while the window is being resized, the DX12 swap chain first stretches the old frame to the new window size and only swaps in the new frame on the next one, so the whole content keeps shaking.
- The OpenGL backend does not behave that way.

## Fix

`wgpu_options()` in `ui/src/main.rs`:

```text
Is WGPU_BACKEND set?
 ├─ no  → try to get an adapter from OpenGL
 │        ├─ got one → use OpenGL
 │        └─ none    → fall back to DX12 (Vulkan crashes on this machine)
 └─ yes → do what the user said (dx12 / vulkan / gl)
```

- The present mode is also `AutoNoVsync` with at most one queued frame. egui only repaints on change, so this does not cost extra power.
- To go back to DX12 or pick another backend, set the `WGPU_BACKEND` environment variable (`dx12`, `vulkan`, `gl`) before starting.
- Windows only; macOS and Linux are unchanged.

## Pitfalls

- At first `main()` set `WGPU_BACKEND` to `dx12` right at the start (to dodge the Vulkan crash), so the later "choose OpenGL only if the variable is unset" check could never be true. The backend choice is now all in `wgpu_options()`, which sets `dx12` only when OpenGL is unusable.
- The quickest way to see which backend is running is to print `adapter.get_info()` when the window is created.
- Changing the backend changes texture behaviour, so re-check formulas and diagrams for color blocks afterwards; see [Troubleshooting log: color blocks on formulas](troubleshooting-math-color-blocks.en.md).
