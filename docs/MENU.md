# Right-click menu

A module with a menu of our own for files, folders, the background of a folder and the desktop. The entries are those of Windows and of the programs that are installed, in one clean menu in the look of the bar. It is off until *In Explorer and on the desktop* is switched on in its settings. The bar says so once, on a card with *Turn on*, and Start finds the switch by "right click" and "context menu".

If anything fails or takes too long, the menu of Windows opens instead. *More options* at the end always opens it, too.

## How it comes in between

Explorer goes into a loop of its own when it sees the right button go down, and leaves it only with its own menu. So the press itself has to be held back.

| | A: listen to the mouse from outside | B: replace Explorer's menu when it appears | C: a shell extension |
| --- | --- | --- | --- |
| Speed | Our entries are asked for as soon as the button goes down | Explorer first makes its whole menu, then we make ours | As fast as Explorer |
| What the person sees | One menu | Theirs flashes up, then ours | Only adds entries to the menu of Windows; it cannot replace it |
| If ours crashes | The next click goes to Explorer | Theirs has been closed already | Explorer goes down with it |
| Cost | Each move of the mouse wakes one thread for a moment | None | None |
| Code in Explorer | None | None | Ours |

A is what is built. The rule of what is held back is a small part without a mouse (`gate.rs`), and a test goes through more than ten thousand orders of events: each press that was held back ends in exactly one menu, ours or that of Windows.

- Held back: the right button over the files of an Explorer window or the desktop. If the pointer is pulled, another button is pressed, or it turns out not to be ours, Explorer gets the press at once, at the point where it was. After the button is up again there are 600 ms; then Explorer gets the whole click. It also gets it if another button is pressed in that time, before that one, and if the button seems to be down for longer than 5 seconds.
- Whoever takes a menu first shows it, so there are never two. Once it is taken, nothing more is chosen in Explorer for it.
- After three misses in a row all clicks pass for a minute. They also pass while Explorer does not answer, or while another menu is open.
- The thread that listens does nothing else and has the highest priority. For a move it reads one number and lets it pass. It stops listening while a program without a title bar fills its screen, such as a game.
- If the module crashes in the moment between press and release, that one click is lost.

The menu key and Shift+F10 are taken only while files have the keyboard. If one is caught although something else has it, it is given back. Shift and the menu key show everything, as Shift and a right click do.

## Left to Windows

The tree at the side, the address bar, headings of columns, search results, libraries, zip folders, places such as *This PC*, open and save dialogs of all programs, programs that run as administrator, pulling with the right button, touch and pen, and a right click with Ctrl or Alt.

## The entries

They come from code that others wrote, so they are asked in a helper process, `mantel-menu --entries`. One is always warm while Explorer is listened to; otherwise it stays for a minute after a menu. One that does not answer within 5 seconds is ended, and one that crashes is replaced. If an entry is chosen while that one still owes the answer for a submenu, it is carried out when the answer comes, or not at all, and then the menu of Windows opens. After an entry was carried out, or after 12 menus, there is a fresh one. The old one stays until the windows that came out of the entry are closed. It is outside of Core's job, so what was opened lives on when Mantel ends.

`cargo run -p mantel-menu --example menu-measure` measures it with what is installed. On one PC, with a build for development: warm after 1 s, then 20 to 220 ms for a menu, and up to 700 ms for the first of a new kind.

Cut, copy, paste, delete, *Create shortcut*, *Properties*, writing names, the look and order of a folder are done by the window of Explorer itself, through what the shell offers to other programs. For a new folder the helper makes it, and Explorer is then asked to let its name be written, which takes about a second, because its window only notices then. This is only for entries whose name is there once and not in a submenu, because programs may give theirs the same names; and for a folder itself only for paste and *Properties*. What the window does not do, the helper does. Once the window was asked, it stays there, also if the person says no to its question or it fails: nothing is ever deleted a second time from outside.

## Order

1. Icons: cut, copy, paste, rename, delete. For a folder: paste, new folder, refresh.
2. What a double click does, and the other ways to open. For a folder: *View* and *Sort by*.
3. *Send with Send Files* if that module is on, *Send to phone* for files while a [phone](PHONE.md) is there that takes them, *Open in terminal*, *Copy path*, *Send to*. Ours are left out where Windows has the same.
4. Everything else as Windows has it, then *Properties* and *More options*.

A right click on an entry offers *Hide*. The icons, *More options* and what is in a submenu cannot be hidden. Shift and a right click show everything, also what is hidden, and there it can be shown again.

## For another program

The command `show` takes `paths` of things in one folder, or a `folder`, with `x` and `y`. In Rust, `desk::run`, with `warm` for a helper that is always ready, gives a door to which a `Place` can be handed: what only the own window can do, such as writing a name. A file manager of our own brings one, as `explorer::View` does it for Explorer.

## Checks

`cargo test -p mantel-menu` touches nothing. `cargo test -p mantel-menu --test menu -- --ignored --skip host --test-threads 1` opens the view of files that Explorer uses on a hidden desktop, plays the mouse there, and goes from the press to what comes of it, also with a handler that hangs or crashes. It wants an English Windows. `cargo run -p mantel-menu --example menu-pics` draws the menu without a window.

To be tried by hand: the real mouse and keys, whether the keyboard comes and goes as it should, undo after deleting, a game, several screens, a finger or a pen, and a screen reader.
