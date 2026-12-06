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
- The background is always white (also in the dark theme).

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
- Edge-label backgrounds are made opaque so lines do not cross the text.
- Changing the editor font re-converts the diagrams.
- Code is in `ui/src/mermaid.rs`; the merman and resvg dependencies make the binary bigger and the build slower.