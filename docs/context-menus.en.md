# Context menus: design and implementation

[繁體中文](context-menus.md)

The list of items for users is in the [Context menus section of the README](../README.en.md#context-menus); this page covers how each menu is wired in, the special cases, and the settings-file format.

## 1. Common approach

- Menu items do not change state themselves; they return an `Action` (`ui/src/main.rs`) that `App::handle` processes, the same path the toolbar and shortcuts use. The new actions are `EditorCut/Copy/Paste`, `EditorCommand`, `EditorTransform`, `UnwrapWith`, `FindInSelection`, `FindText`, `OpenWebLink`, `AddCustomWrap` / `UpdateCustomWrap` / `RemoveCustomWrap`, `CloseTabs`, `CopyTabPath`, `RevealTab`, `OpenTerminalAtTab`, `OpenTextInTab`, `CopyText`, `RevealPath` and `ExcludeHitFile`.
- Item labels go through `t("中文")`, with the English text in `core/src/i18n/en.rs`; the test `every_translatable_string_in_the_source_has_an_english_entry` scans the source and fails when an English entry is missing.
- Ordinary widgets use egui's `Response::context_menu`; two places do not (see §4 and §6).

## 2. Editor (`ui/src/editor_menu.rs`)

| File | Contents |
|---|---|
| `editor/transform.rs` | Pure text transforms: `change_case`, `sort_lines`, `dedupe_lines`, `reverse_lines`, and `find_wrapper` for finding the surrounding pair (a given prefix/suffix replaces the built-in list). Unit-tested |
| `editor/multi.rs` | `transform_selections`, `unwrap_selections`, `replace_selections`: applied to every selection (including multiple carets) as one undo step |
| `editor/lineops.rs` | `transform_lines`: works on the whole lines the selection covers |
| `editor_menu.rs` | The menu itself and `MenuInfo` (buffer, caret, macros, language, search-scope state, custom surround list) |

- Right-clicking outside the selection first moves the caret to the click (not with multiple carets or while composing).
- "Surround with" and "Remove surrounding" both have a submenu to type a prefix and suffix. It contains text inputs, so it uses `SubMenuButton` with `CloseOnClickOutside` and the items call `ui.close()` themselves; otherwise clicking an input would close the whole menu.
- Pressing "Edit" must focus the input at once: `Memory::request_focus` is retried for a few frames (`focus_prefix = 3`) because the input does not exist yet in the first frame.
- The editing state is cleared when the menu closes: `CustomText::expire(pass)` checks the pass in which the menu was last drawn each time the panes are drawn and clears it if it does not follow on.
- The menu width is `ui.min_rect().width()`, not `available_width()` (which stretches to the reserved maximum).

### Settings-file format of custom surround items

```
wrap_custom = prefix|suffix
```

- One per line, at most 30 (`MAX_CUSTOM_WRAPS`); pairs that are empty on both sides, and duplicates, are skipped.
- Escapes: `\\` backslash, `\n` newline, `\r`, `\t`, `\p` for the vertical bar `|`, `\s` for a space (so leading and trailing spaces survive).

## 3. Tabs (`ui/src/pane_ops.rs`)

- The menu hangs on the response of `tab_widget`; it does not open while a tab is being dragged.
- "Close others / left / right / all" use `CloseKeep { Only, UpTo, From, Nothing }` to decide which tabs stay. The closing itself goes through the queue `App.closing_tabs`: from the highest index down, stopping with a confirmation dialog at an unsaved tab or a running terminal; after the answer (`Then::CloseTab`, `Then::CloseRunningTerminal`) it continues with the next one, and Cancel clears the queue.
- "Reveal in the file manager": `explorer /select,` on Windows, `open -R` on macOS, `xdg-open` on the containing folder on Linux.

## 4. Terminal (`ui/src/terminal_pane.rs`)

- While the program asks for mouse reporting, the right-click events are encoded and sent to it, so FEditor opens no menu. The existing `mouse_goes_to_program` decides this; with Shift held `report` is false and the menu opens, the same rule as Shift bypassing mouse reporting to select text.
- Windows Terminal behaves differently (right-click copies or pastes directly, without a menu); this is deliberately not copied.
- `draw_body` returns `Option<Action>`, which `pane_ops` hands to `App`.
- "Open in the editor" uses `path_from_selection`: surrounding whitespace and quotes are stripped, a relative path is relative to the terminal's current folder, and nothing is shown if the file does not exist; a trailing `:line` or `:line:col` is understood (it only opens the file, it does not jump to the line).
- "Paste" sends `ViewportCommand::RequestPaste`; eframe reads the clipboard and returns it in the next frame as `Event::Paste`, so the terminal has to get focus first.
- While `term` still borrows `pane`, methods on the whole pane cannot be called (borrow conflict), so opening the search bar sets `pane.search` directly.

## 5. Search results (`result_menu` in `ui/src/main.rs`)

- The file table and the hit table share `result_menu(ui, folder, index, line, action)`; `line` is true for the hit table.
- A single click on a row already opens it, so the menu has no "Open".
- When the scope is the current document (`text_scope`) the results have no file path: the file table opens no menu and the hit table only has "Copy the text of this line".
- "Exclude from the results" calls `FolderSearch::exclude_path`: it removes all hits of that file and, when the selected hit is in another file, finds its new index again by content (path, line, range). It changes only the results on screen, not the file, and a new search brings the file back.

## 6. Markdown preview (`preview_menu` in `ui/src/preview_pane.rs`)

- The preview content is not a single widget: links must be clickable and text selectable, and a widget laid over the whole content to catch the right button would steal those interactions. So the right-click event is watched directly (`button_clicked(Secondary)` inside the content area), the position is stored in `ctx.data`, and `egui::Popup::new(...).open_memory(...)` opens the menu there.
- Finding the block: `y = pointer y − content top + scroll offset`, passed to `scroll_sync::block_at_offset(lines, tops, total_lines, y)`, which returns the block's line range in the source. The mapping is the one scroll sync uses (the second field of `Rendered::Markdown` and the block tops the preview reports). Markdown produced by a plugin has no mapping, so no menu opens.
- Diagrams and formulas have their own `context_menu`; when another popup is already open (`Popup::is_any_open`) this one does not open, so two menus never show at once.
- There is no "Copy the selected text": egui does not expose the content of a label selection, and faking a copy event would collide with the copy of the editor and the terminal. Use Ctrl+C after selecting.
- There is no "Locate in the editor": with scroll sync on, the editor already follows the preview.

## 7. Not done

- "Reload" and "Open on the other side" in the tab menu.
- The status bar, toolbar and settings panel have no context menus.
