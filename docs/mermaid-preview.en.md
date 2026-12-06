[繁體中文](mermaid-preview.md) | **English**

# Mermaid preview

The Markdown preview draws ` ```mermaid ` code blocks as diagrams. Other code blocks and other preview types are unchanged.

## Usage

| Action | Result |
|---|---|
| Write a ` ```mermaid ` block in Markdown | The preview shows the diagram, updated as you type |
| Right-click the diagram → Copy Mermaid source | Copies the Mermaid text of the block |
| Right-click → Copy text | Copies only the text labels in the diagram, one per line |
| Right-click → Copy image | Copies a bitmap (2× sampling) for pasting elsewhere |
| Right-click → Copy SVG | Copies the SVG source |
| Syntax error | Shows the source, with the reason in red below |

- Verified: flowchart, sequence, pie and state diagrams.
- Diagrams are drawn in the **editor font**, and text is measured with the same font, so labels never touch lines or overflow boxes.
- The width follows the preview pane; on resize the diagram is re-sampled to the displayed pixels instead of being scaled (no blur).
- **Follows the dark / light theme**: dark uses Mermaid's dark colors and the same background as the preview pane (the diagram blends in); switching theme redraws automatically. Pie charts use a brighter palette in dark mode.
- Conversion and sampling run on a **background thread**, so the UI never stalls; while a diagram is not ready it shows "Drawing…", and on resize or theme change the old image stays until the new one arrives.
- "Copy image" and "Copy SVG" copy what is on screen (a dark background in the dark theme).

## Technical details

```text
Mermaid text
  → merman (pure Rust, measures text with the editor font)
  → SVG
  → resvg (font database holds only the editor font and a CJK fallback)
  → image sampled at the displayed pixels → egui texture
```

- egui cannot draw true vector graphics, so "vector" means **re-sampling at the actual display size** every time; the SVG itself is cached.
- `htmlLabels` is turned off: resvg cannot draw the default HTML labels (`foreignObject`).
- Edge-label backgrounds are made opaque (in the preview pane's background color) so lines do not cross the text.
- `data-look="neo"` is removed from the SVG: the new Mermaid look draws gradient borders that vanish on the right in dark mode; without it the plain solid borders are used.
- Work goes to one background thread (`mermaid`) that converts, parses and samples; the UI only collects results and builds textures. While resizing, only the newest size of a diagram is drawn.
- Changing the editor font re-converts the diagrams.
- Code is in `ui/src/mermaid.rs`; the merman and resvg dependencies make the binary bigger and the build slower.