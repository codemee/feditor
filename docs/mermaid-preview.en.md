[繁體中文](mermaid-preview.md) | **English**

# Mermaid and DOT preview

The Markdown preview draws ` ```mermaid ` code blocks as diagrams (Graphviz graphs in ` ```dot ` blocks are in [the last section](#dot-graphviz-graphs)). Standalone diagram files can be previewed too, see [Diagram files](#diagram-files). Other code blocks are unchanged.

## Usage

| Action | Result |
|---|---|
| Write a ` ```mermaid ` block in Markdown | The preview shows the diagram, updated as you type |
| Move the mouse over the diagram | Two buttons appear at the diagram's top-right corner: **Copy** (two stacked sheets) and **Save** (an arrow into a tray); click one to open its list. They sit just outside the top-right corner when there is room, and right above it when the diagram is as wide as the pane |
| Copy → Copy Mermaid source | Copies the Mermaid text of the block |
| Copy → Copy text | Copies only the text labels in the diagram, one per line |
| Copy → Copy image | Copies a bitmap (2× sampling) for pasting elsewhere |
| Copy → Copy SVG | Copies the SVG source |
| Save → Save as SVG / PNG | Opens a save dialog and writes a file (PNG is 2× sampled; it matches the light or dark look on screen) |
| Right-click the diagram | The same lists in one menu (copy and save together), so you do not have to find the buttons |
| Syntax error | Shows the source, with the reason in red below |

- Verified: flowchart, sequence, pie and state diagrams.
- Diagrams are drawn in the **editor font**, and text is measured with the same font, so labels never touch lines or overflow boxes. Chinese characters missing from the editor font come from Microsoft JhengHei on Windows and from a Traditional Chinese system font on macOS and Linux; on Linux they show as boxes if no Chinese font is installed (on Ubuntu, install `fonts-noto-cjk`).
- The width follows the preview pane; on resize the diagram is re-sampled to the displayed pixels instead of being scaled (no blur).
- **Follows the dark / light theme**: dark uses Mermaid's dark colors and the same background as the preview pane (the diagram blends in); switching theme redraws automatically. Pie charts use a brighter palette in dark mode.
- Conversion and sampling run on a **background thread**, so the UI never stalls; while a diagram is not ready it shows "Drawing…", and on resize or theme change the old image stays until the new one arrives.
- "Copy image" and "Copy SVG" copy what is on screen (a dark background in the dark theme).

## Diagram files

Open a diagram file and turn on the preview, and the whole file is drawn as one diagram, with no Markdown around it:

| Extension | Content |
|---|---|
| `.mmd` | Mermaid |
| `.dot`, `.gv` | DOT (Graphviz) |

- Everything in the table above applies; if the diagram cannot be drawn, the source and the reason are shown.
- Front matter between `---` lines at the top of a `.mmd` file: `title` is shown as a heading above the diagram, other settings (`config` and so on) are not applied. The copied Mermaid source does not include the front matter.
- The preview of a diagram file does not scroll together with the editor.

## Technical details

```mermaid
flowchart TD
    A["Mermaid text"] --> B["merman<br/>(pure Rust, measures text with the editor font)"]
    B --> C["SVG"]
    C --> D["resvg<br/>(font database holds only the editor font and a CJK fallback)"]
    D --> E["image sampled at the displayed pixels → egui texture"]
```

- egui cannot draw true vector graphics, so "vector" means **re-sampling at the actual display size** every time; the SVG itself is cached.
- `htmlLabels` is turned off: resvg cannot draw the default HTML labels (`foreignObject`).
- Edge-label backgrounds are made opaque (in the preview pane's background color) so lines do not cross the text.
- `data-look="neo"` is removed from the SVG: the new Mermaid look draws gradient borders that vanish on the right in dark mode; without it the plain solid borders are used.
- Work goes to one background thread (`mermaid`) that converts, parses and samples; the UI only collects results and builds textures. While resizing, only the newest size of a diagram is drawn.
- Changing the editor font re-converts the diagrams.
- Code is in `crates/markdown/src/mermaid.rs` in `egui-kit`; the merman and resvg dependencies make the binary bigger and the build slower.

## DOT (Graphviz) graphs

A ` ```dot ` code block (also ` ```graphviz ` and ` ```gv `) is drawn as a graph; Graphviz does not have to be installed. The actions, the copy and save buttons (copy DOT source, text, image, SVG; save as SVG, PNG), the right-click menu, background drawing and the dark / light theme work like Mermaid.

```dot
digraph G {
  rankdir=LR;
  a [label="Start"];
  b [shape=box, style=filled, fillcolor=lightblue, label="Work"];
  a -> b [label="send"];
  b -> c [style=dashed];
}
```

What it looks like (GitHub does not draw DOT and shows only the source above, so here is the graph as FEditor's preview draws it):

![The graph that the DOT above becomes in the FEditor preview](images/dot-example.en.svg)

- Layout is done by the pure-Rust [layout-rs](https://github.com/nadavrot/layout), so **less syntax is supported than in Graphviz**: nodes, edges, `rankdir`, `shape`, `style`, `label` and colors work; advanced features such as `subgraph cluster` (group boxes) are not drawn. A syntax error shows the source and the reason.
- The graph size **follows the preview font size** (original size at 14; it scales with Ctrl +/−; the range is about 0.57–3.4×); it shrinks if it does not fit the preview pane. Mermaid diagrams do the same, and likewise never grow wider than the pane.
- Dark theme: lines and text become light; fill colors you set yourself (such as `lightblue`) are mixed half and half with the background so light text stays readable.
- Code is in `crates/markdown/src/mermaid.rs` in `egui-kit` (`dot_to_svg`): DOT becomes SVG and then follows the same path as Mermaid (background thread, resvg, texture); the source text carries a marker (`DOT_PREFIX`) to tell the two kinds apart.