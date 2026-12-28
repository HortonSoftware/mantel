# Library

One window with the pictures and videos of all modules that offer files, newest first by day. It owns none of them and keeps nothing on the disk: what there is comes from the modules through Core, as [the protocol](PROTOCOL.md#files) says, and copying, showing and deleting is done by the module a file belongs to. The files of a module that is off are left out and come back with it.

| | |
|---|---|
| Find | Just type, or Ctrl+F. Words of the name, `video` or `picture`, and dates: `yesterday`, `monday`, `mar 9`, `2026-03`, `3/9`. |
| Choose | Click, Ctrl+click and Shift+click; Space, Shift+arrows and Ctrl+A. Esc: none. |
| Do | Enter or a double click: large. Ctrl+C: copy. Delete: asks, then deletes. The right button or the menu key: everything. Pull files out into other programs, which get copies. *Send to phone* is there while a [phone](PHONE.md) is that takes files, for up to 200 at once. |
| Large | Arrow keys: the next one. Draw: opens the picture in capture, and what is saved there is a new one. A video is played by the program that Windows has for it. Esc: back. |

In the bar there is a panel with the latest five, and the search in Start finds files, too.

## How it is made

- `model.rs` puts the files of all modules into one order. A topic holds the latest 200 of a module. While the window is open, older ones are asked for in pages; until a module is through, nothing older is shown that something could come in front of. If an old file goes, the list stays as it was until it is known which.
- `loader.rs` reads pictures on two threads of its own, only for what is painted: the view, and half as much again above and below. What has been scrolled past is not begun. All pictures together take at most 96 MB. If more than that is near the view, on a very large screen, they are read smaller.
- `window.rs` is one page of the kit, whose grid paints only what is near. When the window closes, its thread, its pictures and the older entries go.
- `out.rs` has the clipboard for several files, pulling out, and opening videos. Only files with the ending of a video are ever opened.
- `cargo run -p mantel-library --example library-pics -- <folder>` makes pictures of the window without one, and `-- --measure` scrolls through ten thousand files and says what that takes.
