# Window arranging

A module, `tiling`, that lets the open windows of a screen share it, with a small gap and round corners. It is switched on and off for each screen, with Ctrl+Alt+G or in the bar. Off, the windows go back to where they were. The windows that are there when it is switched on are arranged; those that open later float, at the place and size that their program gives them, until the person arranges them. The setting "New windows" can be "Join at once" instead.

Layouts: columns, main and stack, main in the middle, grid, spiral. On a screen that is higher than wide, rows and columns change places.

## Keys

| | |
| --- | --- |
| Ctrl+Alt+G | On and off, for the screen of the active window |
| Ctrl+Alt+Shift+G | Next layout |
| Ctrl+Alt+Shift+arrows | Go to the window on that side, also on the next screen |
| Ctrl+Alt+Shift+Enter | Into the main place |
| Ctrl+Alt+Shift+Page Up, Page Down | Wider, narrower |
| Ctrl+Alt+Shift+F | Float, or arrange again |
| Win+Left, Right | An arranged window changes places with the next one; at the edge it goes on to the next screen |
| Win+Shift+Left, Right | An arranged window goes to the other screen |
| Win+Up, Down | An arranged window: as large as the screen, and back into its place; from its place, minimised |

Without keys until somebody chooses some: higher, lower, swap to a side, even again. While the module is on, Core has these keys, also if no screen is arranged.

Win and the arrows are as always for a window that floats.

## With the mouse

While a window is dragged by its title, a tinted shape shows the place it will get. No shape: it stays where it is dropped, and floats.

- An arranged window changes places with the one under the pointer, or with the nearest one at the edge of the screen. From another screen it goes before or after it, by the half under the pointer.
- A floating one goes before or after the one under the pointer. Over the middle third of a window nothing happens, so it can be moved about without being arranged. A place was chosen for this and not a time to wait: one sees it, and it is the same each time.
- With Shift it is the other way round: an arranged one floats where it is dropped, and a floating one stays floating anywhere. One of a program that always floats is arranged only with Shift.
- Esc, or back where it was: nothing changes.
- What was shown last counts, also if Shift goes up together with the button. A tab that is pulled out of a window gets its shape as soon as it is known; dropped before that, it floats.
- A dragged edge changes both sides when it is let go.

The snap areas of Windows can still show up. On an arranged screen our place counts in the end, and no setting of Windows is touched.

## Which windows

Ordinary ones that can change their size. Never: dialogs, tool windows, those that stay in front (the mini player), those with a fixed size, those of programs with more rights than ours. While a program covers a whole screen, nothing on that screen is touched; switched off meanwhile, the windows go back once it is gone. One that the person maximises stays so, and its place is kept.

A window that needs more than its share gets it, also if that only shows once it does not get smaller. If there is no room for all, a late one goes back to where it was and floats until there is. It is listed with those that float; whoever asks for it is told that there is no room, and then it goes on floating. One that does not go where it is told is asked three times and then let be. One that is busy is waited for, also on its way to another screen.

One that was in its place and is put elsewhere, by a program or by the person in some other way, is not sent back: it floats there. If Windows has snapped it, it gets the arranged place that is there. If that is its own, it goes back once, and the second time it floats where it was snapped.

What is new: a window that opens, also of a program that was started again. What is not: one that was minimised, hidden or on another virtual desktop, one that was there when this module was started again, and one that takes the place of a window of the same program within 0.4 seconds, such as after a start picture. Windows keeps the empty frame of a closed app of the Store; an app that is opened in it is new. After Windows was started again, all that are there are arranged.

The panel shows the active window as arranged, floating, or always floating. The last one puts its program on the list in the settings. Below it are the other windows that float on arranged screens, at most twelve, each with a button that arranges it; for one of the list that also takes its program off. Titles are private: they are read only while the panel is open, only to tell two windows of one program apart, and are in `tiling/items` only for so long.

## How it is made

- `layout`: every layout is a tree of rows and columns. `engine`: what has to be done, from a picture of the desktop. Both know only numbers, and have the tests.
- `world`: all that talks to Windows. `desk`: the one thread. It hears of changes through `SetWinEventHook`, out of context, and only while something is arranged. Movements are heard only from the threads of arranged windows, so the pointer wakes nobody.
- `Engine::landing` decides what comes of a drop. The preview and the drop both ask it, and a test with 4000 made-up desktops compares them.
- `bubble`: the shape. A window of its own, on its own thread, right below the one in hand, that lets clicks through and is left out of screen captures. During a drag the thread of the dragged window is heard as well. If its program hangs, the shape goes after a second.
- `keys`: Win and the arrows. A low-level hook, because Explorer has registered these keys. It is there only while a window is arranged, keeps only these keys and only over an arranged window, and is here and not in Core because only this module knows which windows those are. If it misses one, what Windows did is understood as above, and the hook is renewed.
- Windows are moved all at once with `DeferWindowPos` and `SWP_ASYNCWINDOWPOS`, so one that hangs holds nobody up. They jump and do not glide: many programs paint too slowly for that.
- Corners: `DWMWA_WINDOW_CORNER_PREFERENCE`. Windows gives none to maximised and snapped windows, so these are made ordinary first.
- If a screen goes, its windows join another one, or are as large as before if nobody arranges anything there. They return with it.
- If the module ends, the windows stay where they are. Where they were before is in its folder, with handles and no names, so after a crash off still puts them back.

## For other modules

- `hold` with `{"seconds":10}` answers `{"id":3}`. Until `release` with that id, or the end of the time (60 seconds at most), no window is moved. A screen that is switched off meanwhile leaves its windows where they are.
- `state` answers, and the topic `tiling/state` says without `sizes`:

```json
{ "held": false, "screens": { "DISPLAY1": { "on": true, "layout": "main", "area": [0, 0, 3440, 1440], "work": [0, 48, 3440, 1392], "windows": [66052, 131590], "waits": false, "sizes": { "main/2": [0.7, 0.3] } } } }
```

- `windows` are handles in the order of the layout; the first has the main place. `waits`: a program covers the whole screen.
- `set` takes `screen` and any of `on`, `layout`, `windows` and `sizes`. Windows that are named are arranged, also if they floated. To place windows: `hold`, move them, `set`, `release`.

## Tests

`hidden_*` in `tests/desktop.rs` run on a desktop of their own that nobody sees, with windows of a second program. `cargo run -p mantel-tiling --example tiling-pics` draws the layouts, the panel and the preview.
