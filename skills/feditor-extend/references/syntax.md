# Syntax file reference

A syntax file defines one language: coloring, comment toggling and (optionally) auto-indent. It is a `*.conf`
file in `syntax/`. **`feditor install syntax` reloads it immediately**, including open documents; no restart is
needed. Files copied into the folder by hand are loaded at the next FEditor start. A custom language wins over a
built-in one with the same extension, so this can also fix a built-in keyword list.

The built-in languages are written in this same format. To change one, start from its file in
<https://github.com/codemee/egui-kit/tree/main/crates/syntax/languages>
and keep its `name`, so the user's per-language settings still apply.

Format: `key = value`, one per line; a line starting with `#` is a comment. A broken file is skipped and the
reason is shown in the output panel.

| Key | Meaning |
|---|---|
| `name` | Language name (**required**) |
| `extensions` | File extensions separated by commas or spaces; a whole file name such as `makefile` also works, and a trailing `*` matches the start of the file name: `.env.*` (**required**) |
| `line_comment` | Line-comment markers, several allowed: `//, #` |
| `block_comment` | Block comment start and end: `/*, */` |
| `quotes` | String quote characters: `", '` (default `"` and `'`) |
| `keywords` | Keywords, comma or space separated; may be repeated on several lines (merged) |
| `capital_types` | `true`: identifiers starting with a capital letter are colored as types |
| `case_insensitive` | `true`: keywords ignore case (SQL) |
| `triple_quotes` / `backtick_strings` | Triple-quoted strings (Python) / backtick strings (JavaScript); may span lines |
| `char_literals` | `true`: single quotes are only for single characters such as `'a'` and `'\n'`; other single quotes do not start a string (Rust lifetimes) |
| `interpolation` | Start and end of an expression embedded in a string: `${, }` (JavaScript), `#{, }` (Ruby), `{, }` (Python f-string) |
| `interpolation_in` | Which strings have it, comma separated: `backtick`, `double`, `fstring` (strings with an `f` or `$` prefix; `{{` is an escape). Default `backtick, double` |
| `indent` | Auto-indent rule: `none` (default, copy the previous line), `brace` (by `{ ( [` and `} ) ]`), `python` (a trailing `:` opens a level) |
| `wrap` | How **Reformat** breaks long bracketed lists: `align` (default, align with the first argument) or `hang` (break after the bracket, one argument per line, indented) |
| `trailing_comma` | `true`: add a comma after the last argument of a `hang` break (default `false`) |
| `mode` | `code` (default), `markup` (HTML/XML), `markdown`, `css` (CSS/SCSS/Less), `config` (ini/toml: `[section]` and `key =`) |
| `embeds` | With `mode = markup`, `true`: color the contents of `<style>` and `<script>` as CSS, JavaScript or JSON (default `false`) |

## Example

```
name = Lua
extensions = lua
line_comment = --
quotes = ", '
keywords = and break do else elseif end false for function goto if in local nil not or
keywords = repeat return then true until while
indent = none
```

See [../examples/syntax/php.conf](../examples/syntax/php.conf).

The language name is the one that appears in the status bar language list. It is also what macros use in
`@lang` and what settings such as `tab_width.<name>` and `word_wrap.<name>` refer to.
