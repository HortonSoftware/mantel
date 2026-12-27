# Files

A window for files and folders, the first step towards using our own in place of Explorer's. It only looks: no file of the person is renamed, moved, deleted, created or written, and nothing is registered with Windows. Win+E and other programs still open Explorer.

| | |
|---|---|
| Go | A double click or Enter opens. Ctrl+Enter opens a folder in a window of its own. Backspace or Alt+Up: one up. Alt+Left and Alt+Right, or the side buttons of the mouse: back and forward, to where one was. |
| Path | Click a part of it, or beside the parts, or press Ctrl+L or Alt+D, to write one. Quotes, `%variables%`, `~`, `/` and paths from the open folder are understood. A file is shown in its folder, a hidden one too. |
| Find | Ctrl+F leaves what fits in the open folder; Esc brings everything back, with what was chosen in view. Typing letters goes to the name that begins so. |
| Choose | Click, Ctrl+click and Shift+click; arrows, Shift+arrows, Ctrl+arrows with Ctrl+Space, Ctrl+A. |
| Do | Ctrl+C: copy the files. Ctrl+Shift+C: copy the paths. The right button or the menu key: everything there is. Pull files out into other programs, which get copies or links. |
| View | List or grid, the order by a click on a heading, Ctrl+H for hidden files, F5 to read again, Ctrl+N for another window, Ctrl+W to close this one. |

Not there yet: marking with a frame drawn by the mouse, and a middle click for another window.

In Start, "Files", the names of folders and drives, and a typed path open a window. There is nothing in the bar. View, order, hidden files and size of the window are kept for the next one, in `window.json` in the folder of the module.

## How it is made

- `seen.rs` says what the parts tell each other. `disk.rs` reads and watches folders, `places.rs` knows the folders and drives, `pictures.rs` has icons and thumbnails, `order.rs` sorts and filters, all away from the drawing thread.
- `page.rs` is what happens in a window. Items are known by their names and not by their rows, so choice, focus and scrolling stay when a folder changes. If the one with the focus goes, Enter only chooses its neighbour at first. A file that is renamed elsewhere counts as gone, and is not chosen any more. The old view stays for 100 ms while the next folder is read. If the open folder goes, the nearest one above that is there opens.
- `view.rs` is how it looks. Only what is near the view is painted, and names that had to be cut are remembered. Nothing walks through all items for a painting; a press or a change may.
- `window.rs` gives each window a thread, which ends with it. Without a window the module only waits for Core.
- `out.rs` is what leaves the window. Files are opened by a second start of the program outside of Core's job, with `ShellExecuteEx`, so Windows asks about files from the web as it does in Explorer. That one gets the paths on its standard input and goes when it has handed them over. More than ten at once are asked about first. Windows is told the place of a file as the shell knows it and no path, because for `plain` it would also find `plain.bat`. A name that ends in a dot or a space is handed to nobody: as a path it is that of another file.
- `work.rs` says what can be done to files, and `work/` does it, with `IFileOperation`. Each job is the program once more with `--work`, outside of Core's job, so a shell extension that crashes takes only that job along, and a copy goes on to its end when the window closes or Core stops the module. Only its undo is lost then.
  - Before anything is touched, everything named has to be there. It is remembered by its number on the disk and compared again right before Windows changes it. A path that Windows would take for another one is refused. Links are changed themselves and never what they lead to.
  - Windows asks its own questions. It does not ask if the bin is turned off for a drive, or if a file is only in the cloud, and deletes for good; it cannot say what is wrong if several things are too large for the bin only together. Those cases are ours, in `work/bin.rs`.
  - Undo goes by what Windows has reported. Copies go into the bin, never away for good; what has changed since stays; nothing is replaced without a question. What was replaced itself, or erased, does not come back. The last 50 are kept until the program ends, and Explorer has its own list.
  - Windows drops a space at the beginning of a name when it copies or moves the file. So such names are not given here.
  - After something cut was pasted, its source is told that nothing is left to be done. It is not told "moved": the shell's objects then delete what is at the old place.
- `tests/work.rs` does all of that to scratch files, on a window station that nobody sees. It answers the questions of Windows there, and takes its own things out of the real Recycle Bin again. It never puts anything large into it that would fit, since that could push out what is of the person.
- Icons and thumbnails come from a process of their own, which is the program once more with `--pictures`. The handlers of other programs run in there; one that hangs or crashes takes only that process along. It goes when nothing was wanted for a while. Files that are not on this PC, or on a server, are never opened for a picture.
- `made.rs` has made-up folders for tests and pictures.
- `cargo run -p mantel-files --example files-pics -- <folder>` makes pictures of the window without one, `-- --real <folder>` does so with folders and icons of this PC, and `-- --measure` scrolls through a hundred thousand files and says what that takes.
- `cargo run --release -p mantel-files --example files-time -- <folder for scratch files>` measures how long a folder takes, ours and Explorer's view in turn, on a desktop that nobody sees.
