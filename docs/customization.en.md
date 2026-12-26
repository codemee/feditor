**English** | [繁體中文](customization.md)

[← Back to the README](../README.en.md)

# Customization and settings file

Rule files for project commands have their own page: [Project command rules](project-command-rules.en.md).

## Interface language

The **interface language** is a three-state button in the settings panel: "Follow system" (globe), "中文" (Chinese, a "中" icon), or "English" (an "En" icon); each click cycles to the next one and takes effect immediately without a restart. "Follow system" decides by the operating system's language: Chinese on a Chinese system, English otherwise. It is stored as `language` (`system` / `zh` / `en`) in the settings file. What is translated is the interface text, tooltips, and messages; documents such as the README, and the comment inside recorded macro files, are not affected.

## Color schemes

- **Appearance**: a single three-state button; its icon changes with the current state (◐ follow system, ☀ light, ☾ dark) and each click advances to the next one (follow system → light → dark → follow system).
- **Color scheme**: **light and dark each get their own scheme**, independent of each other (for example GitHub Light for light and Dracula for dark); the one for the current appearance is used, also when following the system. Your choice is remembered. Built-in schemes:
  - Dark: EVA (the default, the *Neon Genesis Evangelion* palette: purple-tinted near-black, Unit-01 purple, neon green, NERV orange), Dracula, Monokai, Solarized Dark, One Dark, Nord, Gruvbox Dark, Tokyo Night, Catppuccin Mocha / Macchiato / Frappé.
  - Light: Default Light (the original look), Solarized Light, GitHub Light, One Light, Gruvbox Light, VS Code Light+, Catppuccin Latte.
  - The built-in schemes are adapted from these well-known palettes, with the contrast between text and every background checked (at least 4.5:1 for body text), so they are not necessarily identical to the originals.

## Custom color schemes

- **Custom schemes**: "Edit current scheme…" in the settings panel opens an editor for the scheme selected for the **appearance currently in use** (dark or light; switch the appearance first to edit the other one). Every color (background, text, buttons and lines, accents and status, syntax coloring, the 16 terminal colors; 41 in all) has a swatch, changes preview immediately, and "Revert" discards them. Built-in schemes cannot be overwritten: use "Save as…" to give it a name and store it as a custom scheme (it is also selected for that appearance); a custom scheme can be saved in place.
  Custom schemes live in the `themes` folder inside the settings folder (Windows `%APPDATA%\feditor\themes\`; the "Scheme folder" button in the settings panel opens it), one `*.conf` file per scheme, and **they are re-read whenever the settings panel opens**, so you can also write one in a text editor or drop in one from someone else. The format is `key = value` (whole lines starting with `#` are comments, and a color may be followed by `  # note`):

  | Key | Meaning |
  |---|---|
  | `name` | Scheme name (required). A custom scheme overrides a built-in one with the same name |
  | `mode` | `dark` or `light`: which list the scheme appears in (default `dark`) |
  | `base` | Optional: colors you leave out are inherited from this existing scheme (built-in or another custom one); without `base` the default scheme of that mode fills the gaps |
  | `editor_bg`, `panel_bg`, `popup_bg`, `faint_bg`, `code_bg` | Backgrounds: editor, panels, popups, faint (striping), code |
  | `text`, `text_strong`, `text_weak` | Normal, strong, and secondary text |
  | `button`, `button_hover`, `button_active`, `selection`, `line`, `line_hover` | Buttons (normal, hovered, pressed), selection, lines (normal, hovered) |
  | `accent`, `cursor`, `link`, `warning`, `error` | Accent, caret, hyperlinks, warnings (also search-result highlights), errors |
  | `syn_comment`, `syn_string`, `syn_number`, `syn_keyword`, `syn_type`, `syn_function` | Syntax coloring: comments, strings, numbers, keywords, types, functions |
  | `term_black`, `term_red`, `term_green`, `term_yellow`, `term_blue`, `term_magenta`, `term_cyan`, `term_white`, and the `bright_` variants (e.g. `term_bright_red`) | The 16 colors of the terminal pane (ANSI 0–15); its default text uses `text` and its background `editor_bg` |

  Write colors as `#RRGGBB` (or `#RGB`). Broken files (missing `name`, unknown keys, bad colors, an unknown `base`) are skipped and the reason is shown in the output panel. See `examples/themes/midnight.conf`. If the scheme named in the settings no longer exists (for example the file was deleted), the default scheme of that mode is used.

## Fonts

- **Font**: lists **monospace fonts only**. A font counts as monospace when `i`, `m`, `W`, `.`, etc. all have the same advance width; the monospace flag inside font files is not used because it is often wrong. The default is the **operating system's default monospace font** (queried from the OS, not hard-coded; Consolas on Windows).
  Fonts whose Latin letters cannot be drawn (for example colored bitmap glyphs) are left out of the list; if the settings file names one, the editor falls back to the system default and the panel shows the font that is actually in effect. Fonts with embedded monochrome bitmaps, such as MingLiU and MS Gothic, work.
  Building the list means opening every font file, so it is scanned in the background; until it finishes the panel shows "Finding monospace fonts on the system…". Chinese glyphs come from Microsoft JhengHei. egui puts Latin letters and Chinese characters on the same baseline (fallback glyphs follow the primary font); tests verify this for every font in the list.
- **Terminal font**: "Terminal font" in the "Terminal" group of the settings panel, "Same as the editor" by default; pick another monospace font and the terminal uses it, with the editor's font chain behind it as fallback (Chinese and symbols still show). The setting file key is `terminal_font_family`; without the line it follows the editor, and a font that is not in the list also falls back to following.
- **Font size**: the size field in the panel and the shortcuts share one setting, so they are always in sync. Shortcuts: **Ctrl +/−** to enlarge/shrink, **Ctrl+mouse wheel**, and **Ctrl+0** to reset (range 8–48 pt). SVG, Mermaid and DOT diagrams in the preview scale with it too (font size ÷ 14). This replaces egui's built-in "Ctrl +/− zooms the whole UI".

## Settings file

- **Settings file** location: Windows `%APPDATA%\feditor\settings.conf`, macOS `~/Library/Application Support/feditor/settings.conf`, Linux `$XDG_CONFIG_HOME/feditor/settings.conf` (`~/.config/feditor/settings.conf` when unset). It is plain `key = value`: `theme` (`system`/`light`/`dark`), `font_family` (no line means the system default), `terminal_font_family` (the terminal's font; no line means it follows the editor), `pane_nav` (the modifier used with the arrow keys to move the pane focus: `Alt` (default), `Ctrl+Alt`, `Ctrl+Shift`, `Alt+Shift` or `off`), `ruler` (whether the margin guide is enabled, `true` / `false`, default `true`), `ruler_column` (the margin guide column, 1 to 500, default 80; remembered while the guide is off; an older 0 counts as off), `tab_width` (the Tab width in columns, 1 to 16, default 4), `tab_width.<language>` (the Tab width of one file type, for example `tab_width.Python = 4`; the language name is the one syntax highlighting uses), `tab_spaces` (whether typing Tab inserts spaces instead, `true` / `false`, default `false`, shared by every file type), `font_size` (editor), `preview_font_size` (preview), `terminal_font_size` (terminal), `terminal_min_contrast` (the minimum contrast between terminal text and its background; 1 means no adjustment, the maximum is 7, the default 3), `terminal_ctrl_w_closes` (whether Ctrl+W closes the tab while a terminal has the focus, `true`/`false`, default `true`; when off, Ctrl+W goes to the shell), `terminal_title_spinner` (`true` / `false`: whether a terminal tab shows the spinner at the start of a program's title; the default is `true`), `terminal_shell` (the default terminal: the program and arguments the toolbar's terminal button runs; choosing from the list in the settings panel writes the command here, for example `pwsh -NoLogo`; wrap a path containing spaces in double quotes; no such line means the system default), and `show_line_numbers` / `highlight_line` / `show_whitespace` / `syntax` / `word_wrap` (`true`/`false`; `word_wrap` is the default for word wrap), and `word_wrap.<language>` (word wrap for one file type, for example `word_wrap.Markdown = true`; plain text files use `word_wrap.Plain text = true`; types without their own line use the value of `word_wrap`), `show_output` (whether the output panel is expanded), and `output_pane` (whether there is an output panel at all, `true` / `false`, default `true`; when off even the collapsed title bar is hidden, and output is still recorded), and `preview_sync_scroll` (scroll the preview and the editor together, `true` / `false`, default `true`; for now only the preview of Markdown files is affected). A missing or corrupt file, or an unreasonable value, falls back to the default and never prevents startup. While the font size is changing continuously the file is written only after 0.4 s of inactivity, and always on close.

## Custom syntax

- **Custom languages**: put `*.conf` files in the `syntax` folder under the config directory (Windows `%APPDATA%\feditor\syntax\`), one language per file; a file installed with `feditor install syntax FILE` takes effect **immediately** (files that are already open pick it up), while a file you copy into the folder by hand needs a **restart of FEditor** to be loaded; they take priority over the built-in languages (so you can override a built-in keyword list). Broken files are skipped and the reason is shown in the output panel. See `examples/syntax/php.conf`. The built-in languages use the same format and [each has its own file](https://github.com/codemee/egui-kit/tree/main/crates/syntax/languages); copy one and edit it to replace the built-in version. The format is `key = value`; whole lines starting with `#` are comments:

  | Key | Meaning |
  |---|---|
  | `name` | Language name (required) |
  | `extensions` | File extensions separated by commas or spaces; a full file name such as `makefile` also works, and a trailing `*` matches the start of the file name, e.g. `.env.*` (required) |
  | `line_comment` | Line comment markers, possibly several, e.g. `//, #` |
  | `block_comment` | Start and end of a block comment, e.g. `/*, */` |
  | `quotes` | String quote characters, e.g. `", '` (default: `"` and `'`) |
  | `keywords` | Keywords separated by commas or spaces; may appear on several lines (merged) |
  | `capital_types` | `true` colors identifiers starting with a capital letter as types |
  | `case_insensitive` | `true` makes keywords case-insensitive (SQL) |
  | `triple_quotes` / `backtick_strings` | Triple-quoted strings (Python) and backtick strings (JavaScript); they can span lines |
  | `char_literals` | `true` uses single quotes only for single characters such as `'a'` and `'\n'`; other single quotes do not start a string (Rust lifetimes such as `'a`) |
  | `interpolation` | Start and end of an embedded expression in a string, e.g. `${, }` (JavaScript), `#{, }` (Ruby), `{, }` (Python f-string) |
  | `interpolation_in` | Which strings contain embedded expressions, comma-separated: `backtick` (backtick strings), `double` (double-quoted strings), `fstring` (strings with an `f` or `$` prefix; `{{` is an escape). Default: `backtick, double` |
  | `indent` | Indentation rule (used by auto indent on Enter and by Reformat): `none` (default; just copy the previous line's indent), `brace` (by `{ ( [` and `} ) ]`), `python` (a trailing `:` also opens a level) |
  | `wrap` | How the next line lines up when Reformat breaks a long bracket group: `align` (default; line up with the first argument after the opening bracket) or `hang` (break after the opening bracket, one argument per line indented one level) |
  | `trailing_comma` | `true` adds a comma after the last argument when `hang` breaks a group (default `false`) |
  | `mode` | `code` (default), `markup` (HTML/XML), `markdown`, `css` (CSS, SCSS, Less), `config` (`[section]` and `key =` in ini/toml) |
  | `embeds` | For `mode = markup`: `true` colors the contents of `<style>` and `<script>` as CSS, JavaScript or JSON (default `false`) |
