**English** | [繁體中文](voice-input.md)

# Voice input (technical notes)

Voice input tools such as Claude's Quick Write use Windows accessibility (UI Automation) to find the text input under the caret, then type the recognized text into it. If they cannot find one, the text stays on the clipboard and you have to paste it yourself with `Ctrl+V`.

## What FEditor does

| Where | How |
| --- | --- |
| Search box, replace box, settings panel, dialogs | egui's built-in `TextEdit` already reports accessibility information, so nothing extra is needed |
| Editor (`ui/src/editor/view.rs`) | Custom-drawn, so it reports itself as a multi-line text input and handles `ReplaceSelectedText`: it inserts the text at the caret, just like typing |
| Terminal (`ui/src/terminal_pane.rs`) | Custom-drawn, reports itself the same way and handles `ReplaceSelectedText` by sending the text to the shell |

## Notes

- Text sent to the terminal has control characters such as newlines removed, so dictated text never runs a command by itself; pressing Enter is up to you.
- The whole document text is not reported, so large files do not get slower.
- Quick Write may not work in other custom-drawn terminals such as Windows Terminal; that is a limit of those programs.
