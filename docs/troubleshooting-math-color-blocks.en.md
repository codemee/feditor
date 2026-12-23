**English** | [繁體中文](troubleshooting-math-color-blocks.md)

# Troubleshooting log: random color blocks on math formulas

> A technical write-up: how the search was narrowed, what did not help, and the workaround. For the feature itself, see [Math preview](math-preview.en.md).

## Symptom

| Item | Detail |
|---|---|
| What you see | Cyan, blue and dark-gray rectangles with black borders over a formula |
| Extent | The whole formula image |
| Trigger | Appears after zooming the preview |
| Pattern | Different position and color every time |

## First: is the data wrong?

Checked right before the pixels go to the GPU: every pixel was correct (zero bad pixels). **The problem is not in the image we draw but in the step where the GPU reads the texture.**

## What did not help

| What was tried | Result |
|---|---|
| Changing the texture size | Same |
| One shared atlas with partial updates | Same |
| Re-uploading the texture | Same |
| A different way of drawing | Same |
| Changing the backend (default, DX12) | Same |

## Narrowing down: a bisecting experiment

**Do not draw the texture and see whether the blocks are still there.** They disappeared, so it is tied to the texture. Then change the texture content around to find what triggers it.

- The blocks only showed up on small tiles that are **completely transparent**.
- Guess: the GPU reads the compression / fast-clear metadata wrongly for fully transparent tiles. (A guess; there is no driver-level evidence.)

## Fix

`upload` in `crates/markdown/src/math.rs` in `egui-kit`:

```mermaid
flowchart TD
    A["Texture pixels"] --> B["Add a 1px transparent border"]
    B --> C["On fully transparent pixels, every other one (checkerboard) gets alpha 1/255"]
    C --> D["Upload"]
```

- An opacity of 1/255 is invisible, yet it keeps the content of each small tile from being all identical.
- Small formulas share one 1024×1024 atlas; oversized ones get their own texture, treated the same way.
- The texture is drawn with a `RectShape` that carries the texture.

## Lessons

- When uploading raster textures with large transparent areas in egui and random color blocks appear, try this workaround first.
- Do not start by suspecting the texture lifetime or size; both were ruled out.
- For diagnosis, a bisecting test such as "do not draw the texture and see if the blocks remain" is the fastest.
- The workaround stays in place on both the DX12 and OpenGL backends; for the backend choice see [Troubleshooting log: shaking while dragging the edge](troubleshooting-resize-jitter.en.md).
