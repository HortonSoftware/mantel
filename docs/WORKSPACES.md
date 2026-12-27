# Workspaces

A module that keeps which programs are open and where, under a name, and brings them back. Opening one uses what is there already, starts the rest, and puts every window on its screen, in its place and size, maximised or minimised.

`MANTEL_TEST=1` gives it a computer without windows, in which nothing starts.

## What is kept

In the module's folder, sealed by Windows (DPAPI) for this person on this computer: `sets.bin`, and `days.bin` with what was open last. `pics` has the small pictures for the bar; they show rectangles and nothing else. No titles or paths are logged.

| | How it comes back |
| --- | --- |
| Programs | Their path. After an update the new folder with the version in its name is found. |
| Arguments | A command line can hold secrets. Only whole paths of files and folders that exist are kept, at most three, and none that follows a switch. Of a browser: the profile and the installed app. Of terminals, Java, Python and the like: nothing. Arguments typed in the window are kept as they are, sealed like the rest. |
| Store apps | The id of the app. |
| File Explorer | The folder of the tab in front. |
| Terminals | The folder, if the title shows it. |
| Documents | If the program was started with one. |
| Browsers | Started once, and then left to restore their own windows for 12 seconds before anything more is asked of them. |
| Added by hand | Folders, files, pages, programs with arguments, and projects: a folder in the editor and a terminal. |

What cannot come back: what was inside a program, other tabs of File Explorer, a document opened later from within a program, and anything about private browser windows, which are left out (known by the English words in the title).

## Opening

Each step looks at all windows, matches them to the set, and says what to start or move. Between steps the thread sleeps until Windows reports a new window or title. A match goes by app id or path, then window class, document or folder, and the parts of the title that stay the same; position decides the rest.

- A window without a frame that is not like the one that was saved may be a splash screen, and is left alone for 12 seconds. If a window that was placed goes away again, the next one takes its place.
- What has no place, such as a file or page added by hand, is opened and not waited for.
- Another start is only asked for a window of the same class. A dialog that was open as well does not start its program a second time.
- If a workspace is opened again while its programs are still coming up, they get 20 seconds before they are started once more.
- A program that moves itself afterwards is put back, up to four times, within four seconds.
- A program that opens its second window in the first process is asked again, but not more often than it has windows in the set.
- Programs that run as administrator cannot be moved by one that does not. They are left alone, and the note in the panel says so.
- After 60 seconds it is over. What did not come stands in the panel until that has been read.
- If the screens are others than when it was made, each finds its like by the screen itself, then by size and position. Halves stay halves, and nothing ends up outside.
- Windows of other programs cannot be put on another virtual desktop in a documented way. Those that lie on one are left there.
- If the module `tiling` is there, it is asked to `hold` while windows are placed, and to `release` after. How it had each screen, with stacks, is kept in the set as it says it, and it is asked for the same before the release, with the windows of now. Screens on which nothing was arranged then, and sets from before this was kept, ask for nothing.

## Yesterday

Three rare events are listened to: another window in front, one that was moved, one that was minimised. The first one starts a timer of three minutes, and only then is it looked and, if programs or places differ, written. When Windows is shut down nothing more is written, so what closes on the way stays in it.

After the next sign-in it is offered in one card, once, and only if something is missing. The row stays in the panel until the next sign-in. If a sign-in lasted less than ten minutes and had fewer windows, as when Windows starts twice for an update, the windows from before it are offered again. Nothing opens unasked. The setting switches it off and deletes what was kept.

## Shortcuts

Shortcuts are in the manifest and cannot be made while running, so there are four places, `Ctrl+Alt+Shift+1` to `4`, and each workspace can have one of them.

## Tests

`cargo test -p mantel-workspaces --test windows -- <name>` places real windows of small programs on a desktop that nobody sees. The others are ordinary tests. Pictures: `cargo run -p mantel-workspaces --example workspaces-pics -- target/pics`.
