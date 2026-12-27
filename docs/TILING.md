# Window arranging

A module, `tiling`, that lets the open windows of a screen share it, with a small gap and round corners. It is switched on and off for each screen, with Ctrl+Alt+G or in the bar. Off, the windows go back to where they were.

Layouts: columns, main and stack, main in the middle, grid, spiral. On a screen that is higher than wide, rows and columns change places.

## Keys

| | |
| --- | --- |
| Ctrl+Alt+G | On and off, for the screen of the active window |
| Ctrl+Alt+Shift+G | Next layout |
| Ctrl+Alt+Shift+arrows | Go to the window on that side, also on the next screen |
| Ctrl+Alt+Shift+Enter | Into the main place |
| Ctrl+Alt+Shift+Page Up, Page Down | Wider, narrower |

Without keys until somebody chooses some: higher, lower, swap to a side, even again, float. While the module is on, Core has these keys, also if no screen is arranged.

With the mouse: a window dropped on another one changes places with it, or joins if it comes from another screen. A dragged edge changes both sides when it is let go.

## Which windows

Ordinary ones that can change their size. Never: dialogs, tool windows, those that stay in front (the mini player), those with a fixed size, those of programs with more rights than ours. While a program covers a whole screen, nothing on that screen is touched; switched off meanwhile, the windows go back once it is gone. One that the person maximises stays so, and its place is kept.

A window that needs more than its share gets it, also if that only shows once it does not get smaller. If there is no room for all, a late one goes back to where it was and floats. One that does not go where it is told, or always leaves again, is asked three times and then let be. One that is busy is waited for.

The panel shows the active window as arranged, floating, or always floating. The last one puts its program on the list in the settings.

## How it is made

- `layout`: every layout is a tree of rows and columns. `engine`: what has to be done, from a picture of the desktop. Both know only numbers, and have the tests.
- `world`: all that talks to Windows. `desk`: the one thread. It hears of changes through `SetWinEventHook`, out of context, and only while something is arranged. Movements are heard only from the threads of arranged windows, so the pointer wakes nobody.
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
- `set` takes `screen` and any of `on`, `layout`, `windows` and `sizes`. To place windows: `hold`, move them, `set`, `release`.

## Tests

`hidden_*` in `tests/desktop.rs` run on a desktop of their own that nobody sees, with windows of a second program. `cargo run -p mantel-tiling --example tiling-pics` draws the layouts.
