# Color scheme reference

A color scheme is a `*.conf` file in `themes/`, one scheme per file. The settings panel **re-reads the folder
whenever it opens**, then the scheme appears in the dark or light scheme list. Dark and light each remember
their own choice.

Format: `key = value`; a line starting with `#` is a comment; a color may be followed by `  # note`. Colors are
`#RRGGBB` or `#RGB`. A broken file (missing `name`, unknown key, bad color, `base` not found) is skipped and the
reason is shown in the output panel.

| Key | Meaning |
|---|---|
| `name` | Scheme name (**required**). Same name as a built-in one: the custom one wins |
| `mode` | `dark` or `light`: which list it appears in (default `dark`) |
| `base` | Optional: colors you do not write are inherited from this existing scheme (built-in or another custom one). Without it, the theme's default scheme fills the gaps |
| `editor_bg`, `panel_bg`, `popup_bg`, `faint_bg`, `code_bg` | Backgrounds: editor, panels, popups, faint (alternating rows), code |
| `text`, `text_strong`, `text_weak` | Normal, strong and secondary text |
| `button`, `button_hover`, `button_active`, `selection`, `line`, `line_hover` | Buttons (normal, hover, pressed), selection, borders (normal, hover) |
| `accent`, `cursor`, `link`, `warning`, `error` | Accent, caret, link, warning (also search highlight), error |
| `syn_comment`, `syn_string`, `syn_number`, `syn_keyword`, `syn_type`, `syn_function` | Syntax coloring |
| `term_black`, `term_red`, `term_green`, `term_yellow`, `term_blue`, `term_magenta`, `term_cyan`, `term_white`, and `term_bright_*` versions | The terminal's 16 ANSI colors. Terminal text uses `text` and its background uses `editor_bg` |

## Advice

- Use `base` and override only a few colors; a full scheme has 41 values.
- Keep contrast: normal text against each background should be at least 4.5:1 (the built-in schemes are checked
  for this).
- Built-in schemes: dark — EVA (default), Dracula, Monokai, Solarized Dark, One Dark, Nord, Gruvbox Dark, Tokyo
  Night, Catppuccin Mocha / Macchiato / Frappé; light — Default light, Solarized Light, GitHub Light, One Light,
  Gruvbox Light, VS Code Light+, Catppuccin Latte.
- The user can also build one in the settings panel (**Edit current scheme…**, then **Save as…**); a file you
  write is the same thing.

See [../examples/themes/midnight.conf](../examples/themes/midnight.conf).
