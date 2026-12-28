# Files

A window for files and folders, the first step towards using our own in place of Explorer's. It looks, and it renames, moves, copies, deletes and makes folders, always through Windows' own file operation. Nothing is registered with Windows: Win+E and other programs still open Explorer.

| | |
|---|---|
| Go | A double click or Enter opens. Ctrl+Enter opens a folder in a window of its own. Backspace or Alt+Up: one up. Alt+Left and Alt+Right, or the side buttons of the mouse: back and forward, to where one was. |
| Path | Click a part of it, or beside the parts, or press Ctrl+L or Alt+D, to write one. Quotes, `%variables%`, `~`, `/` and paths from the open folder are understood. A file is shown in its folder, a hidden one too. |
| Find | Ctrl+F leaves what fits in the open folder; Esc brings everything back, with what was chosen in view. Typing letters goes to the name that begins so. |
| Choose | Click, Ctrl+click and Shift+click; arrows, Shift+arrows, Ctrl+arrows with Ctrl+Space, Ctrl+A. A frame drawn from empty space, which is also what is beside a name in the list; with Ctrl it adds. |
| Do | Ctrl+C: copy the files. Ctrl+Shift+C: copy the paths. The right button or the menu key: everything there is, with *Send to phone* for up to 200 files, not folders, while a [phone](PHONE.md) is there that takes them. A middle click opens a folder in another window. |
| Name | F2: a field in place of the name. Enter or a click elsewhere does it, Esc leaves it. Another ending is asked about. Ctrl+Shift+N makes a folder and opens its name. |
| Move | Ctrl+X and Ctrl+V, into the open folder, or into another through its menu. What is cut is paler; Esc takes the cut back. Or pull it onto a folder, a part of the path or a place at the left, also from and to other programs: on the same drive it moves, to another it copies, with Ctrl it copies, with Shift it moves. Folders open when one stays over them. |
| Delete | Delete puts it into the Recycle Bin, with "Undo" for a few seconds. Shift+Delete asks and then deletes for good. Ctrl+Z takes back the last thing. |
| View | List or grid, the order by a click on a heading, Ctrl+H for hidden files, F5 to read again, Ctrl+N for another window, Ctrl+W to close this one. |

Not there: pulling with the right button, making links by pulling, and taking files that another program does not have as files yet, such as those in a mail.

It is an app like any other: Start finds it as "Files", and just below File Explorer by "explorer", "folder" and the like. It can be pinned to the bar or in Start, and has a line in the menu of the bar. For that it only says in its manifest that it has a [`window`](PROTOCOL.md#modules). In Start the names of folders and drives and a typed path open a window as well. View, order, hidden files and size of the window are kept for the next one, in `window.json` in the folder of the module.

## How it is made

- `seen.rs` says what the parts tell each other. `disk.rs` reads and watches folders, `places.rs` knows the folders and drives, `pictures.rs` has icons and thumbnails, `order.rs` sorts and filters, all away from the drawing thread.
- `page.rs` is what happens in a window. Items are known by their names and not by their rows, so choice, focus and scrolling stay when a folder changes. If the one with the focus goes, Enter only chooses its neighbour at first. A file that is renamed elsewhere counts as gone, and is not chosen any more. The old view stays for 100 ms while the next folder is read. If the open folder goes, the nearest one above that is there opens.
- `deed.rs` is what happens in a window that changes files. It only says what is wanted; `work.rs` does it. The rules:
  - Every job names its files in full at the moment of the press. A field for a name belongs to one file by its exact name: if the folder changes, scrolls or is left, what was typed stays with that file, and no other can get it. If it is gone, that is said.
  - Only what is chosen and can be seen is cut, renamed or deleted, never what only has the focus, and never what the search hides. Nothing is done while the next folder is on its way and the last one is still seen. A key that is held down counts once.
  - After deleting, the next item has the focus, or the one before if there is none, and nothing is chosen. So another Delete does nothing, and Enter first only chooses it.
  - What was pasted, dropped or taken back is chosen once the folder lists all of it, unless the person has chosen something else, writes in the path or the search, or opened a menu or a question in the meantime. What did not go into the bin after all is chosen again.
  - Letters that come between Ctrl+Shift+N and the field for the name are kept for it, and Enter and Delete with them. Esc ends that. Delete, F2 and Ctrl+X do nothing while a place at the left has the focus.
  - A folder that springs open under the pointer takes what is held itself. Something that lies there now is meant only once the pointer has moved.
  - If less was done than was asked for, the line says how much: "Moved 1 of 3 items".
  - A program that lends files is told when they are not needed any more, if it knows of that (`IDataObjectAsyncCapability`), and is kept waiting otherwise. It never hears "moved", because we move the files ourselves.
  - The button "Undo" beside a line takes back only what the line tells of. It goes when something else was done since, in whichever window. Each thing that can be taken back has a number, so neither the button nor a line in an open menu ever takes back something newer. Ctrl+Z does nothing while a job of this window is under way.
  - What was cut leaves the clipboard only when all of it has been moved, and only if it is still the same.
  - Something let go where it already is, or a folder over itself or something in it, does nothing.
  - A program that gives files away and could delete them afterwards is never told that they were moved. If we moved them, they are gone.
  - A job that takes less than 0.4 seconds shows no progress. What failed stays as one line until it is dismissed or the folder is left. Jobs go on when the window closes.
- `view.rs` is how it looks. Only what is near the view is painted, and names that had to be cut are remembered. Nothing walks through all items for a painting; a press or a change may.
- `window.rs` gives each window a thread, which ends with it. Without a window the module only waits for Core.
- `out.rs` is what leaves the window. Files are opened by a second start of the program outside of Core's job, with `ShellExecuteEx`, so Windows asks about files from the web as it does in Explorer. That one gets the paths on its standard input and goes when it has handed them over. More than ten at once are asked about first. Windows is told the place of a file as the shell knows it and no path, because for `plain` it would also find `plain.bat`. A name that ends in a dot or a space is handed to nobody: as a path it is that of another file.
- `work.rs` says what can be done to files, and `work/` does it, with `IFileOperation`. Each job is the program once more with `--work`, outside of Core's job, so a shell extension that crashes takes only that job along, and a copy goes on to its end when the window closes or Core stops the module. Only its undo is lost then.
  - Before anything is touched, everything named has to be there. It is remembered by its number on the disk and compared again right before Windows begins with it. While Windows asks a question, another file may come to that place; that is seen afterwards, said, and can be taken back. Before something is deleted for good, it is compared with what the question in the window was about. A path that Windows would take for another one is refused. Links are changed themselves and never what they lead to.
  - Windows asks its own questions. It does not ask if the bin is turned off for a drive, or if a file is only in the cloud, and deletes for good; it cannot say what is wrong if several things are too large for the bin only together. Those cases are ours, in `work/bin.rs`.
  - Undo goes by what Windows has reported. Copies go into the bin, never away for good; what has changed since stays; nothing is replaced without a question. What was replaced itself, or erased, does not come back. What could not be taken back because a name is taken or a drive is away stays on the list and can be tried again; what is gone or has changed leaves it. A new folder with something in it stays. One is taken back at a time, for all windows. The last 50 are kept until the program ends, fewer if they are about very many files, and Explorer has its own list.
  - After a yes to deleting one thing for good, Windows takes everything after it in the same job past the bin as well, without a word. So the job ends there, and the others begin a new one.
  - Windows drops a space at the beginning of a name when it copies or moves the file. So such names are not given here.
  - After something cut was pasted, its source is told that nothing is left to be done. It is not told "moved": the shell's objects then delete what is at the old place.
- `tests/work.rs` does all of that to scratch files, on a window station that nobody sees. It answers the questions of Windows there, and takes its own things out of the real Recycle Bin again. It never puts anything large into it that would fit, since that could push out what is of the person.
- `tests/doing.rs` puts the window and the engine together: it presses the keys, and looks at every file afterwards. In one test Core itself starts the module and stops it in the middle of a job. Unnamed window stations of one person are all the same one, so tests with the clipboard take turns (`hidden_with_clipboard` in `tests/lab`).
- Icons and thumbnails come from a process of their own, which is the program once more with `--pictures`. The handlers of other programs run in there; one that hangs or crashes takes only that process along. It goes when nothing was wanted for a while. Files that are not on this PC, or on a server, are never opened for a picture.
- `made.rs` has made-up folders, and work that is only written down, for tests and pictures.
- `cargo run -p mantel-files --example files-pics -- <folder>` makes pictures of the window without one, `-- --real <folder>` does so with folders and icons of this PC, and `-- --measure` scrolls through a hundred thousand files and says what that takes.
- `cargo run --release -p mantel-files --example files-time -- <folder for scratch files>` measures how long a folder takes, ours and Explorer's view in turn, on a desktop that nobody sees.
