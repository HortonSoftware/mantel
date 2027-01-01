# Window arranging

A module, `tiling`, that lets the open windows of a screen share it, with a small gap and round corners. It is switched on and off for each screen, with Ctrl+Alt+G or in the bar. Off, the windows go back to where they were. The windows that are there when it is switched on are arranged, and so are those that open later, as far as they are [ones that join](#which-windows). The setting "New windows" can be "Float" instead.

Layouts: main and stack, columns, main in the middle, grid, spiral. A screen that never had one begins with main and stack: the first window has the screen, the second one stands beside it, and all others go under that. A new one goes to the end, so the large one never loses its place. On a screen that is higher than wide, rows and columns change places. The shares of a layout give way where a window would have less than 480 x 320, if there is enough for all; those that the person has dragged stay.

## By hand

Windows can be put above and below each other, more than two, and beside and stacked in each other as deep as there is room. As long as the layout of the screen can say the same, such as one more column, it stays. If not, the screen is "By hand" from then on, and that is one more choice among its layouts for as long as it exists.

- Every window keeps its place in it while it is minimised, floats, or is on another virtual desktop, and the others have its room meanwhile. Each virtual desktop has its own windows in it, and a stack made on one leaves the others as they were. If its screen goes, all of it is there again when the screen is back.
- A window that closes leaves its room to its neighbours in the stack. The last one left in a stack has all of it.
- A window that is arranged without being dropped somewhere goes under the last window of the last part, on a high screen beside it. If that gets too low, it stands behind the others, as a column of its own.
- Another layout can be chosen, and By hand again: it is as it was, also with the windows that came and went. A new one made by hand takes the place of the old one. Once fewer than two of its windows are left, the screen has the layout from before.
- A dragged edge changes the shares of the split it belongs to, in a stack as anywhere. One more window gets as much as the others in its split have on average. Made even again, all shares are the same and the stacks stay.
- If a screen is turned, rows and columns change places here as well.

## Keys

| | |
| --- | --- |
| Ctrl+Alt+G | On and off, for the screen of the active window |
| Ctrl+Alt+Shift+G | Next layout |
| Ctrl+Alt+Shift+arrows | Go to the window on that side, also on the next screen |
| Ctrl+Alt+Shift+Enter | Into the main place |
| Ctrl+Alt+Shift+S | Under the window beside it, the one on the left if there is one. From a stack: out of it, and beside it. On a high screen a stack lies across |
| Ctrl+Alt+Shift+Page Up, Page Down | Wider, narrower |
| Ctrl+Alt+Shift+F | Float, or arrange again |
| Win+Left, Right | An arranged window changes places with the next one; at the edge it goes on to the next screen. By hand it comes in there with the full height. Of several beside it, it goes to the one it changed places with last, so the way back is one |
| Win+Shift+Left, Right | An arranged window goes to the other screen |
| Win+Up, Down | An arranged window: as large as the screen, and back into its place; from its place, minimised |

Without keys until somebody chooses some: higher, lower, swap to a side, even again. While the module is on, Core has these keys, also if no screen is arranged.

Win and the arrows are as always for a window that floats.

## With the mouse

While a window is dragged by its title, one sees how the screen will be if it is let go of now: its own place strongly tinted, with the icon of the app, the others that move as an outline with theirs, and those that stay as a faint line. If another screen changes too, it shows that as well. Where nothing would happen, faint strips show the parts of the window under the pointer where something would. No place is shown: it stays where it is dropped, and floats.

- At the bottom in the middle of the screen is a place with the word Float, 220 x 48 pixels, to let go of an arranged window so that it floats. It goes to the middle of the screen, as large as it was before it was arranged, also if that was on a screen with another scale. This place comes before all others.
- Near an edge of a window it goes to that side of it: beside it, above it or below it. The nearest edge counts. Near is a quarter of the width at the sides, 240 pixels at most, a quarter of the height above, 120 at most, and a third of it below, 320 at most, all before scaling. Below there is more room because a window hangs from the pointer by its title. It is the same for one that floats.
- In the middle an arranged window changes places with the one that is there, also if it comes from another screen. Then that screen shows where the other one will go; if that is maximised, it becomes ordinary and goes there. A floating one can be moved about freely there: nothing happens.
- If one of the two has no room in the place of the other, or a program covers the whole screen that it comes from, there is room made instead, on that side of the window where the pointer is.
- Within 32 pixels of the left or right edge of a screen it becomes a column with the full height, also where there is a stack. On a high screen that is the upper and lower edge, and a row.
- The zone from before still counts for 12 pixels beyond its border, so that nothing flickers.
- Nobody has to go for a window that is dropped. If there is no room for it on that side, two arranged ones of the same screen change places. A floating one goes on floating, and one from another screen floats there.
- On an empty screen a floating window is arranged at the left or right edge, within the same 32 pixels, on a high screen at the upper or lower one. Anywhere else it is only moved.
- With Shift it is the other way round: an arranged one floats where it is dropped, and one sees how the others close up; a floating one stays floating anywhere. One of a program that always floats is arranged only with Shift.
- Esc, or back where it was: nothing changes.
- A window that opens meanwhile and joins is in the picture. If it comes too late for that, first all is as it was shown, and then it joins.
- What was shown last counts, also if Shift goes up together with the button. A tab that is pulled out of a window gets its place as soon as it is known; dropped before that, it floats.
- A dragged edge changes both sides when it is let go.

The snap areas of Windows can still show up. On an arranged screen our place counts in the end, and no setting of Windows is touched.

A new window that joins is put into its place at once, and for half a second a shape with its icon glides there from where it was opened. Four at most at a time, and none when a screen is switched on, when the module starts, during a program over the whole screen, or if animations are off in Windows.

## Which windows

What can be arranged at all: ordinary ones that can change their size. Never: dialogs, tool windows, those that stay in front (the mini player), those with a fixed size, those of programs with more rights than ours. While a program covers a whole screen, nothing on that screen is touched; switched off meanwhile, the windows go back once it is gone. One that the person maximises stays so, and its place is kept. So does one that another module names while it is maximised.

A window that needs more than its share gets it, also if that only shows once it does not get smaller. If there is no room for all, a late one goes back to where it was and floats until there is. It is listed with those that float; whoever asks for it is told that there is no room, and then it goes on floating. One that does not go where it is told is asked three times and then let be. One that is busy is waited for, also on its way to another screen.

One that was in its place and is put elsewhere, by a program or by the person in some other way, is not sent back: it floats there. If Windows has snapped it, it gets the arranged place that is there. If that is its own, it goes back once, and the second time it floats where it was snapped.

Which of them join by themselves, when they open or when their screen is switched on. The first that is so counts:

1. A program on the list "Programs that always float" floats.
2. What the person did last with a window of the same program: made it float, or arranged one that floated, by dropping it, with the key or in the panel. It counts for windows of the same sort: that a small one floats says nothing about those more than twice as large, and that one is arranged says nothing about those smaller than 480 x 320 or of a class that floats. 200 of these are kept. A drop that is taken back within ten seconds teaches nothing, nor does one on an empty screen. What Windows, a program or another module does is not learnt, nor that there was no room, nor that an arranged window was moved to another place.
3. `crates/tiling/apps.txt` has windows that are small, mostly open for a moment only, or bad at any size but their own, by program and class. They float. Those of File Explorer are among them, as are Calculator, Paint, Task Manager and Settings.
4. A window that opens smaller than 480 x 320, before scaling, floats.
5. All others join, as long as the new one has 480 x 320 then, or what it needs, and nobody else gets less than that because of it. One that the person has made smaller does not count. If only the shares that somebody has dragged are in the way, they give way just so far that it is enough. If there is no room, a new one floats in the middle of the screen, each a little further down than the one before, and does not jump in later. When a screen is switched on, the windows in front join first, and the rest float where they are.

What the person or another module asks for is done as long as there is any room. One that was minimised or on another virtual desktop when its screen was switched on is asked when it is first to be seen. While a program covers the whole screen, a new one waits.

What is new: a window that opens, also of a program that was started again. What is not: one that was minimised, hidden or on another virtual desktop, one that was there when this module was started again, and one that takes the place of a window of the same program within 0.4 seconds, such as after a start picture. Windows keeps the empty frame of a closed app of the Store; an app that is opened in it is new. After Windows was started again, it is for all that are there as when the screen is switched on.

The panel shows the active window as arranged, floating, or always floating. The last one puts its program on the list in the settings. If windows float behind the arranged ones, where one cannot see them, the row of the screen says how many. Below it are the other windows that float on arranged screens, at most twelve, each with a button that arranges it; for one of the list that also takes its program off. Titles are private: they are read only while the panel is open, only to tell two windows of one program apart, and are in `tiling/items` only for so long.

## How it is made

- `layout`: every layout is a tree of rows and columns. `tree`: the one that was made by hand, with handles at its ends. `engine`: what has to be done, from a picture of the desktop. Both know only numbers, and have the tests.
- `world`: all that talks to Windows. `desk`: the one thread. It hears of changes through `SetWinEventHook`, out of context, and only while something is arranged. Movements are heard only from the threads of arranged windows, so the pointer wakes nobody.
- `Engine::landing` decides what comes of a drop. The preview and the drop both ask it. `Engine::scene` says from that where all windows of the screen are then (`scene`), and a test with 4000 made-up desktops compares it with what happens, stacks in stacks too.
- `Engine::arrivals` has the new windows that got a place with the last steps, and where they were opened. The desk hands them on once the windows have been told to go.
- An app of the Store comes into its frame a little later, so a new window without a name waits up to 0.7 seconds. If the name comes later still, and says that it floats, it goes back to where it was opened.
- `bubble`: what is to be seen, from the `Scene` of `scene`. One window for each screen right below the one in hand, one above all for the spot where a window floats again, and one for each new window that glides to its place, for half a second. They let clicks through and are left out of screen captures. All are on a thread of their own, which is there while something is arranged. Icons are looked for on one more thread (`icons`), because a disk may have to wake up first, and with little patience: a program that hangs has none. `stage` is what is drawn in them. During a drag the thread of the dragged window is heard as well. If its program hangs, the shapes go after a second.
- `keys`: Win and the arrows. A low-level hook, because Explorer has registered these keys. It is there only while a window is arranged, keeps only these keys and only over an arranged window, and is here and not in Core because only this module knows which windows those are. If it misses one, what Windows did is understood as above, and the hook is renewed.
- Windows are moved all at once with `DeferWindowPos` and `SWP_ASYNCWINDOWPOS`, so one that hangs holds nobody up. They jump, and only the shape of a new one glides: many programs paint too slowly for that.
- Corners: `DWMWA_WINDOW_CORNER_PREFERENCE`, as round as *Round corners* in the settings of the bar says, and changed at once with it. Windows knows only three shapes: square at 0, small up to 50 per cent, round above (`corners` in the kit, which all our own windows use too). The preview has the same radius. A window that is given back has the shape it wants itself. Windows gives none to maximised and snapped windows, so these are made ordinary first.
- If a screen goes, its windows join another one, or are as large as before if nobody arranges anything there. They return with it.
- If the module ends, the windows stay where they are, and get the corners of Windows back. Where they were before is in its folder, with handles and without titles, so after a crash off still puts them back.

## For other modules

- `hold` with `{"seconds":10}` answers `{"id":3}`. Until `release` with that id, or the end of the time (60 seconds at most), no window is moved. A screen that is switched off meanwhile leaves its windows where they are.
- `state` answers, and the topic `tiling/state` says without `sizes`:

```json
{ "held": false, "screens": { "DISPLAY1": { "on": true, "layout": "main", "area": [0, 0, 3440, 1440], "work": [0, 48, 3440, 1392], "windows": [66052, 131590], "waits": false, "sizes": { "main/2": [0.7, 0.3] } } } }
```

- `windows` are handles in the order of the layout; the first has the main place. `waits`: a program covers the whole screen.
- `state` also has `tree` if there is something made by hand, whether the `layout` is `hand` now or not. A window is a number, and each part comes with its share: `{"across": true, "parts": [[1, 66052], [2, {"across": false, "parts": [[1, 131590], [1, 197126]]}]]}`. Those that are minimised or float are in it too.
- `set` takes `screen` and any of `on`, `layout`, `windows`, `sizes`, `tree` and `floats`. Windows that are named in `windows` or `tree` are arranged, also if they floated; those in `floats` float. A `tree` without a `layout` is shown at once. `windows` alone on a screen that is By hand puts them into its places in this order. To place windows: `hold`, move them, `set`, `release`.

## Tests

`hidden_*` in `tests/desktop.rs` and `tests/bubble.rs` run on a desktop of their own that nobody sees, with windows of a second program. `cargo run -p mantel-tiling --example tiling-pics` draws the layouts, the panel, and what is to be seen during a drag.
