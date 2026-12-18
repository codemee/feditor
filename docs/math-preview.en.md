[繁體中文](math-preview.md) | **English**

# Math preview (LaTeX)

The Markdown preview draws LaTeX math between `$…$` (inline) and `$$…$$` (display, on its own line) as typeset formulas.

## Usage

| Write | Result |
|---|---|
| `Mass–energy $E = mc^2$ in a sentence` | Inline formula, its baseline aligned with the text beside it |
| `$$` newline `\int_0^\infty e^{-x^2}\,dx` newline `$$` | Display formula, centered; fractions and sum limits use the large layout |
| `## A heading with $x^2$` | Formulas work in headings and follow the heading size |
| `$…$` in table cells and quotes | Works there too |
| Move the mouse over a formula | **Copy** and **Save** buttons appear at its top-right corner (same placement rule as diagrams: just outside the corner when there is room, right above it otherwise; an inline formula is small, so the buttons are lifted a little) |
| Copy → Copy LaTeX source | Copies the formula's LaTeX text |
| Copy → Copy image, Copy SVG | Copies an image (black on white, 2× sampling) or an SVG (black, transparent background); they do not follow the light or dark preview, which is the most portable when pasting into a document |
| Save → Save as SVG / PNG | Opens a save dialog and writes a file with the same content as the copy items |
| Right-click a formula | The same lists in one menu (copy and save together) |
| Syntax error | An inline formula shows its source in red (hover for the reason); a display formula shows its source with the reason below in red |

- The color follows the preview text color, so formulas are readable in the **dark and light themes**; the size follows the preview font size (formulas scale with Ctrl +/−).
- A display formula that is too wide scrolls sideways.

## What you can write

RaTeX supports most of KaTeX's syntax:

| Kind | Write | Result |
|---|---|---|
| Inline formula | `$E = mc^2$` | $E = mc^2$ |
| Fractions, roots | `\frac{a}{b}`, `\sqrt{x^2+y^2}`, `\sqrt[3]{x}` | $\frac{a}{b}$, $\sqrt{x^2+y^2}$, $\sqrt[3]{x}$ |
| Scripts | `x^2`, `a_{i,j}`, `\sum_{i=1}^{n} i`, `\int_0^\infty` | $x^2$, $a_{i,j}$, $\sum_{i=1}^{n} i$, $\int_0^\infty$ |
| Greek letters | `\alpha \beta \Gamma \Omega` | $\alpha \beta \Gamma \Omega$ |
| Matrices | `\begin{pmatrix} a & b \\ c & d \end{pmatrix}` | $\begin{pmatrix} a & b \\ c & d \end{pmatrix}$ |
| Text | `\text{area} = \pi r^2` | $\text{area} = \pi r^2$ |

The "Result" column is drawn by GitHub, so its fonts and spacing differ slightly from FEditor's preview; open this page in FEditor and the preview draws the same formulas with its own layout.

A display formula is wrapped in `$$`, centered, with fractions and limits in the large layout:

```text
$$
\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}
$$
```

$$
\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}
$$

Commands that are not supported are treated as syntax errors, with the source and the reason shown.

## Technical details

```text
LaTeX
  → RaTeX (pure Rust: parse, layout)
  → SVG (glyphs are paths; the KaTeX fonts are embedded in the program)
  → resvg, sampled at the displayed pixel size
  → egui texture (shared atlas)
```

- Laying out one formula takes under 1 ms, so it is done on the UI thread and cached (up to 512 formulas); no background thread is needed.
- An inline formula joins the text on the same line, so besides the image we need the **baseline** inside it. Every item of a paragraph uses the same line height; when a formula is taller than a line, the whole paragraph's line height grows with it so the text does not shift.
- RaTeX writes the SVG size in `pt`, which resvg reads as 4/3 pixels, so the layout is scaled by 0.75 first to come out at the preview font size.
- Small formulas are packed into one shared large texture (updated partially), with a 1 px transparent border.
- **A graphics-card problem**: on some cards, texture blocks that are *entirely transparent* are read back as garbage colors, so rectangular colored blocks appear on formulas (only after zooming, at different places each time). The full diagnosis is in [Troubleshooting log: random color blocks on math formulas](troubleshooting-math-color-blocks.en.md). The workaround is to give every second fully transparent pixel 1/255 opacity so no block has identical content; it is invisible. See `upload` in `ui/src/math.rs`.
- Code is in `ui/src/math.rs`; drawing is in `ui/src/preview_ui.rs` (`inline_math`, `display_math`). The `ratex-*` crates embed the KaTeX fonts; see [Third-party notices](../THIRD-PARTY-NOTICES.md) for the license.