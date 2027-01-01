# How the bar works

This is the map: what the parts are, which rules hold them together, and the reasons that cannot be read from the code.

## Rules

1. **The taskbar can always be brought back.** Everything that touches it is written so that the program may die on the next line.
2. **Nothing runs when nothing happens.** The program sleeps in `GetMessageW`. There are no frames, no polling for things that can
   announce themselves, and what must be polled (processor load, for example) is polled only while it is on screen.
3. **What moves is moved by the compositor.** The program says where things should end up; Windows' own compositor gets them
   there, on its own thread and at the refresh rate of each screen. A busy program does not make a movement stutter.
4. **What can be decided without Windows is decided in `core`** and has tests.
5. **No guest code in other programs.** No injection, no hooks inside other processes, no changed system files.

## Crates

```
motion   springs; no dependencies            ┐
shapes   colours, palettes, rectangles       ├ MIT or Apache-2.0, usable on their own
compose  glass, text, small moving parts     ┘
core     settings, dates, search, parsers, which button belongs to which window
platform windows, keys, sound, media, network, notifications, taskbar, tray
shell    state, views, input, and the loop that ties them together
```

`compose` knows nothing about the shell, `platform` draws nothing, and `core` has no Windows in it. Of `protocol`, which the bar shares with
Core and the modules, `core` uses only the types; the pipe in it belongs to the shell.

## Which screens

*Settings > Bar* has a small map of the screens, each a switch for its bar. *Settings for* above it chooses one screen, and what is changed then counts
for that one only: edge, islands, hiding. What differs is in `bar.screens`, by the place where the screen is plugged in (`util::known`), since the numbers of
Windows change. Only the difference is kept, so whatever is set for all still reaches every screen. A screen nobody chose for follows *On every screen*. There is always one bar: if none of the chosen
ones is plugged in, the main screen has it. Windows on a screen without a bar belong to the bar of the main one.

## One screen

Each monitor has a pair of windows covering all of it:

- the **showing** window has no redirection bitmap, holds the tree of visuals and lets every click through;
- the **input** window is invisible and has a region cut to the islands and panels, so clicks elsewhere reach whatever is below.

One pair per screen, however many islands there are, is what makes a pill able to grow into a panel without any window being
resized. With *Floating panels* enabled, the same pair draws the panel separately and leaves the islands in place.
Neither window ever takes part in Alt+Tab, Win+Tab or “show desktop”.

Above the painted content come live window pictures from the window manager (`compose/thumbs.rs`).

## Glass

A `Glass` is a backdrop, a tint, a rim, a shadow and content. All of them are tied by expressions to **five numbers in one property
set**: x, y, width, height, corner radius. The springs run on those numbers. The parts cannot drift apart while the shape
changes, because none of them has a size of its own.

Three backdrops: *live* (blurred windows behind, from the host backdrop brush), *wallpaper* (a blurred picture painted once, the
cheapest that still looks like glass) and *solid* (also used when Windows is told to show no transparency).

While power is saved (`State::saving`, by default while Windows saves energy), the wallpaper takes the place of live glass, and nothing moves without end.
In a contrast theme (`State::contrast`) every colour is one of the theme and the glass is solid, without a shadow. `Palette::edge` is set then, and
`Ui::plate` and `Ui::chosen` draw an outline where a faint fill would not be seen.

The live backdrop shows what is behind the *window*, never the glass below in the same window. So a menu, which opens over panels, has a second
blur between backdrop and tint that takes care of those (`Glass::over`).

## Movement

`motion` describes springs by angular frequency and damping, and keeps an exact model of each one that runs. When a movement is
interrupted, the model supplies the position and the velocity at that moment and the next spring starts from there. This avoids asking
the compositor, whose answer would be a frame old.

Measured, because the documentation says otherwise: what the Windows spring animation calls `Period` is `1/ω`, not the time of one
oscillation.

Three things move on layers of their own, so that they never have to know about each other:

- An island sits in a *carrier* (`compose/play.rs`) that takes it over the edge of the screen and back. All islands set out from the pointer: the delay grows
  with the distance to it, and what is close starts smaller and is damped less, so it swings further. That is why the bar looks fullest where the
  pointer is. A carrier that is called back halfway turns around where it is.
- An app icon is two visuals. The outer one glides along the bar and grows under the pointer, by an expression; the inner one is squashed by a click
  and hops.
- The highlight of a button is squeezed, and a round light clipped to the button spreads from the click. It is thrown away afterwards.

To put a moving value somewhere *at once*, start an animation of a millisecond (`glass::put`). Stopping the old one and setting the value looks right
and is wrong now and then: the compositor skips a value it believes to be there already, and does not know where an animation has left it.
For the same reason a spring from a value to the same value is not started at all.

A spring does not end by itself. Once it has come to rest, Windows wakes the thread that started it for every picture on the screen, until something takes
its place. So all of them are started in `compose/springs.rs`, which puts each one where it ends when it has got there. Measured on Windows 10.

If Windows is set to show no animations, or `look.animations` says so, values jump and only short fades remain.

## Volume of one app

The wheel over an app on the bar changes the volume of that app only, 5 of 100 a notch, and for a moment the dot below its icon is a line that shows how loud it is. At 0 it is muted, and one notch up it can be heard again. An app that has no sound open does nothing. Elsewhere on the bar the wheel does what it did. *Scrolling over an app* in the settings (`bar.wheel`) can also let the wheel go through the windows of the app, or do nothing. `bar.wheel_volume` of before is still read.

All sounds of an app move together, on whatever output they are, each by the same step from where it is: those of its windows, of its program under the same name, of the other programs in its package from the Store, and of the helpers it has started, except helpers that have a window of their own or belong to such a one. Two apps that are the same program are told apart by the process of their windows. A page that a browser shows as an app has the sound of the browser, so the two move together (`platform/audio.rs`).

## Painting

A view is a function `fn(&mut Ui)`. It draws itself and, in the same pass, records what it is made of: clickable spots with their action and
accessible name, and things that must move (progress, wave, caret, running text). The record is then used for hit
testing, keyboard focus, hover frames and screen readers. There is no tree of widgets that could disagree with the picture.

Everything that changes has a topic (a bit of a `u64`, each its own). A message sets bits, and a surface repaints if it cares about one of them. Long lists are
painted in strips, only near what is visible.

Direct2D draws into composition surfaces. The device is WARP, Windows' software rasteriser: the pictures are small and
rarely change, and on the computer this was written on the driver of a hardware device alone took the program from 31 to 110 MB. The blur, the springs and the blending are done by
the compositor on the graphics card either way. The device can be lost at any time, so everything on it can be rebuilt.

Icons are taken straight from the files they are in. The usual way, `IShellItemImageFactory`, leaves every icon it has touched in a list of the shell's, at
256×256 and for as long as the process lives, which made 48 MB for some 230 apps.
A program with no icon in its file is asked for the one its window shows.

## The loop

```
wait → window procedures write events into a queue → events and messages from
threads change the state and set topics → repaint what cares → publish names
for screen readers → wait
```

A window procedure only writes down what happened. Nothing re-enters the program halfway through a change, which is what makes one
mutable `App` possible without locks.

Four things learned the hard way:

- wait in `GetMessageW` with a timer, not in `MsgWaitForMultipleObjects`: the compositor sends out changes from inside `GetMessageW`;
- `GetMessageW` handles *sent* messages without returning, so an event written down there is followed by a posted one;
- the dispatcher queue controller must live as long as its thread;
- do not touch the compositor in a tick that changes nothing, because every touch makes it draw a frame.

Slow work (files, network, icons, sound, media) lives on other threads and answers with messages. What the person keeps is written by one thread, in
order (`Writer` in `core/store.rs`), and the program waits for it only at its end.

## Keys

The low-level keyboard hook has a thread to itself and only runs a small state machine (`platform/keys.rs`, tested key by key). If the hook did
not return within the time Windows allows, it would be removed without notice, so nothing else may happen there. The machine also compares
its idea of the held keys with the real one, since key releases disappear behind the lock screen and administrator prompts. And a release always
goes where its press went: if Windows saw Ctrl go down and not come up, it would stay down for every program.

Windows opens its own Start when Win is released and no other key came in between, so a key without a meaning is slipped in. While some games
run, even minimised, Windows takes no keys from other programs. That is tried out at every press of Win. If it fails, Windows never hears
that Win is down, and what it would have done with Win+E and the like is done by the shell (`Key::Native`), except Win+Shift+S if a module of ours has it: then Core hears of it. In a game only Win on its own
is taken, everything else stays with Windows.

Not everything that changes the volume is a key. A gesture on the touchpad goes straight to Explorer, which shows its bubble. When that window
appears and the volume changes at the same moment, the window is hidden and the pill speaks instead (`core/bubble.rs`). One without the other is
somebody else's business: a program that sets the volume by itself, or the brightness, which has the same window.

Alt with the key above Tab goes through the windows of the app in front, if that is switched on. The key is known by its place, because what it types depends
on the keyboard.

Who wants the Start menu of Windows can have it (`search.windows_start`). Then the hook leaves Win alone, and our button presses Ctrl+Esc.

The keys for the brightness never reach a program, and by the time Windows tells of a change its bubble has been seen. So `platform/indicator.rs` keeps that
window see-through while the pill does the talking; if it is about something else, such as flight mode, it can be seen 150 ms later. The guard, `--restore`
and `mantel-setup` make it visible again.

Alt+Tab is that of Windows while a full-screen game is in front or minimised, and for as long as one is open that has had a screen to itself
(`game_has_alt_tab` in `wins.rs`): ours would lay a window over it. Whose it is is decided at the first Tab and holds until Alt is let go.

A game with a resolution of its own changes the screen. New windows of ours on top would throw it out of full screen at once, so nothing is built
anew until it is gone (`App::rebuild`). To try it, on a PC that nobody is using, because it takes the screen and presses keys:
`cargo run --release -p smooth-platform --example fullgame -- try result.txt`.

Alt+Tab lists the windows by when they were last in front (`App::recent`, `tasks::to_switch`), not by how they lie on each other: a game that is always on
top stays the first there even while it is minimised, and Alt+Tab would choose the window one is in. A window that does not come at once is called again
the way Windows does it (`insist` in `wins.rs`).

## Handing on the keyboard

Start needs the keyboard, so its window is the one in front when something is launched from it. Windows lets a program we start take over from there,
but takes that right back at the next key, and the release of Enter is one. A browser that is running already never had it. The new window would then
lie on top without the keyboard. So whoever starts something says so (`App::expect`), and the first window that is new, or that flashes because it may
not come forward, is brought to the front by us. If the keyboard has moved on in the meantime, nothing happens. If no window comes, the keyboard
goes back to where it was before Start.

A window that is chosen is looked at again after 40 ms (`wins::Activation`): if it has not come and nobody has pressed anything since, it is called once more, and if it has the
keyboard but still lies behind another, it is raised. `insist` comes after that, for games that take no notice of the first call.

What is started gets the rights of the desktop, not ours: if the bar runs as administrator, Explorer is asked to start it, and without Explorer nothing is started. *Run as
administrator* is the exception. When Windows says that its variables have changed, ours are read anew (`util::renew_environment`), so that what is started later sees them.

## What was copied

`core/stash.rs` keeps the list, `shell/clips.rs` does everything with it. Pictures are saved the way they were copied, each in a folder
of its own, so that the file can have a name that says something wherever it is dragged to. The folder is named after the
picture, so the same one is never there twice. There is room for 60 pictures and 150 other things, or for fewer or more if somebody
wants that; what is kept for good does not count. The button that clears the list under Win+V goes by what the list shows, so after a search or with only the
pictures it leaves the rest alone. What is to be forgotten after some days goes with the minute of the clock.

The list and its pictures are sealed with the key Windows keeps for the user (`platform/vault.rs`), so another account, or a disk in another computer, shows
nothing. It does not help against programs of the same user. If Windows does not seal something, or the disk is full, it stays in memory, is
said once and tried again. The sealed list is `stash.sealed`; the plain `stash.json` and the pictures of an older version stay as they are until this one has run for five minutes and `mantel-setup`
has accepted it, so that the version from before finds everything if it has to come back. What Smooth has kept can be read too. A picture another program is to see, because it is dragged out or opened, becomes an ordinary file before that and stays one. A
list that cannot be opened is put aside as `stash.bad`. Mantel up to 0.11.0 does not know the sealed list and begins a new one; `mantel-setup update --older` says so, and the
newer version puts both together later.

Text that looks like an access key, a token or a private key is not remembered (`core/secrets.rs`). The text in a picture is read by Windows on this
computer (`platform/ocr.rs`), and QR codes are made by `core/qr.rs`.

Pasting is a short wait rather than an action. The thing goes on the clipboard, the window from before gets the keyboard back, and Ctrl+V is only
pressed once that window has had it for a moment and *every key is up*. An Enter still held down would repeat in the other window, and in a chat that
sends the message. If the window does not come, or runs as administrator, it stays with copying, and the pill says so.

A picture counts as a screenshot if it comes from a program that takes them, capture among them, or right after the keys for one. It then flies from
the pointer to its place in the pill. While the editor of the Snipping Tool is in front, each stroke copies the picture again;
only the last version is worth keeping, so it replaces the one before.

Windows runs a drag in a loop of its own until the button is let go. That loop has a thread for itself (`shell/take.rs`), which borrows the state of the
mouse from ours, or the bar would stand still for as long. Only copying is offered, so no program can take the file out of the list.
The picture on the pointer is ours: Windows draws one only over programs that ask for it, and none on the way there. It leans back from the way it
goes, and a screenshot that nobody took flies back into the pill.

## Taskbar

1. `hide` writes the current state of the taskbar to `taskbar.txt`, then sets it to hide itself and makes its windows entirely see-through, which lets the
   mouse through as well. While the file exists there is something to put back. To Windows they stay windows that are shown: without one, programs that
   change the keyboard layout stop working. The property `Mantel.Clear` on each window says what was done and what it was like before.
2. The guard process waits for the main one to end, for whatever reason, and puts it back. It is started by an intermediate process that ends at once,
   so it does not belong to the process tree of the main one and “End process tree” does not reach it.
   If Explorer is down at that moment, the guard keeps trying for ten minutes.
3. If both die, the next start (or `mantel --restore`) finds the file.
4. If Explorer restarts, it broadcasts `TaskbarCreated`. The new taskbar is hidden again.
5. `mantel-setup` can do the same without the bar (`crates/setup/src/running.rs`): it makes the taskbar and the bubble of the brightness visible, gives Explorer
   its list of tasks back (`Mantel.Tasks`). Whatever new thing is taken from Windows has to be undone in the guard and there.

Whoever asks Explorer for something waits for its answer. That is what the thread `taskbar` is for: the interface only ever leaves a
request there and goes on, even if Explorer never answers. On the way out it waits two seconds, and leaves the rest to the guard.

Programs that ask whether the taskbar hides itself hear that it does not (`answer_appbar` in `tray.rs`): it never comes back, and browsers would leave two
lines of pixels free for it below a maximised window. We ask with a mark of our own and hear the truth; Smooth hears how the taskbar was before us. Explorer puts its own taskbar
in front now and then, for up to two seconds, and then it answers itself. What is maximised does not ask again on its own, so it has to work out its frame
anew once we are back (`look_again`).

The bar reserves its strip as an ordinary app bar, so maximised windows end above it. A bar that hides by itself reserves nothing.
Windows takes what is maximised along to the new room, but not every time. Whatever has not followed is moved by as much as each side of the room has
(`layout::follow_room`), and only if it filled the old room exactly.
When our tray host forwards an app bar message to Explorer, it re-allocates the shared `APPBARDATA` block for Explorer's process and
copies Explorer's updated rectangle back, so in-process, elevated, and third-party app bars work without spawning helper processes.

## Searching the settings

Typing anywhere in the settings, or Ctrl+F, looks for a setting on all pages. What is found are the rows themselves, so they work right there. Nothing is
listed twice for that: the pages are laid out as always, and a row that does not fit is left out (`Seek` in `views/settings.rs`). A row is found by its
title, the line below it and its choices, by what else people call it (`ALSO`), and after those by its page and section.

## Rows

The bar has three rows of islands: one in the middle of the screen, and one at each end (`bar.order`, `bar.left`, `bar.right`; an island is in one of
them at most). `core/layout.rs` places them. The middle row is centred and steps aside only when an end needs the room. When there is not enough of it, the apps
take fewer places first, down to four; then islands go, those that are read before those that are clicked. The pill, the apps and the clock always stay.

## An upright bar

At the left or the right edge the rows stand below each other. There is one translator for this, `Edge` with its `Seat` in `core/layout.rs`: a place is so far
along the edge, so long, so far from it and so deep. Everything about the bar is said in these words and turned into `x` and `y` at the end, so there
is one bar and not four.

- Text is never turned. `Flow` in `views/bar.rs` puts the parts of an island next to or below each other, and where that is not enough the upright form
  stands beside the lying one.
- When the pill has something to tell, it lies down into the screen (`State::pill_lies`), and none of its neighbours moves.
- The column cannot grow into a panel, so all panels open beside it.

## From right to left

A language that is read from right to left (`@direction = rtl`) turns the whole layout around. The views know nothing of this and count from the left as ever. The
painter mirrors the place of everything it draws (`Painter::at`), and `Ui::done` mirrors the record of the view once. What means the same everywhere stays as it
is, such as pictures, clock times, codes and the keys of a player: a view keeps it with `Ui::fixed`. An upright bar stays at its edge.

The texts of all languages are packed into the program (`crates/core/build.rs`). A test looks that none lacks a text and that each fits its place.

## Fingers

A finger arrives as pointer messages and never becomes a mouse. What it wants is decided once, in `core/finger.rs`: a tap is a click, resting is the right
button, sideways on the bar or on a slider drags, up and down scrolls.

## Virtual desktops

The public interface of Windows only tells on which desktop a window is. So the island reads what Explorer writes into the registry (`platform/desks.rs`), only while the
island or the wheel needs it, and presses Win+Ctrl+→ and the like to change something.

## Badges

A program sends the badge and the progress of its icon to the window named by the property `TaskbandHWND` on the taskbar. Ours names a small window there that looks at them and
passes everything on, so Explorer has them too. What was there is noted next to it in `Mantel.Tasks` and comes back at the end. The numbers of apps from the
Store are in the database of notifications (`badges.rs`).

## Meters

One thread measures the computer, and only while a meter or its panel can be seen. `core/stats.rs` counts each program to the app it works for. A click on
one offers to end it, after a question; it is ended only if its number still belongs to the one that was started at that moment, and never if Windows cannot
go on without it (`may_end`).

## Hiding

What a screen shows of the bar is one of four things (`Side` in `shell/overlay.rs`): all of it, only the pill, only a panel in the middle
of the screen, or nothing. A pure function decides, from whether the bar is unwanted there (a full-screen window, the setting, a window that
reaches it), whether the pointer called it back, whether something of it is open, and whether the pill has something to say.

- The islands are one row in the middle of the screen. A pill that comes out alone takes the middle itself, and slides to its place in the row
  if the rest of the bar follows.
- With nothing to show, the window is hidden too, so the system can hand the screen to a video or a game directly.
- The input window keeps a thread of two pixels along the edge. Touching it lights up the place at once, and 30 ms later the bar comes out
  from there. It leaves once the pointer is 80 units away.
- Where another screen begins right behind that edge, the pointer does not stop at it, and a quick one jumps over the thread. While the bar is
  hidden there, a thread of its own therefore listens to the mouse (`platform/mouse.rs`, `core/brink.rs`): leaving the screen over the edge calls
  the bar too, which then stays for a second, so that one can turn round. Coming in from the other screen does not call it, nor does dragging.
- A window that has the size of the screen but cannot be seen covers nothing: one that is wholly see-through, cut to a smaller shape, or behind the desktop.
- The window of a screenshot tool lies over everything, the bar too. The bar stays where it is below it. Some tools show that window again without putting it above all
  others, so the bar hears of it when it is shown (`Change::Capture`), goes right behind it, and is not raised until it is gone. Such a tool has a window for every
  screen, and nothing of ours is raised on a screen where one lies over it (`wins::hidden`), or what is open would be there twice: in the picture and above it.
- What is full screen has the edge to itself, without the thread. A video has buttons down there, and in many games the pointer wanders about
  unseen while the mouse turns the view.
- The space between an island and the edge belongs to the island. The pointer that called the bar is right there, so it already points at something,
  and the edge is easy to hit.
- To notice windows that come close, Mantel listens to the end of every move, and to changes of place only from the thread of the window in
  front: listened to globally, they are reported for everything that moves, the pointer included. A look every two seconds catches the rest.
- Windows tells nobody when a window that is there already comes onto the taskbar. So one that is not on the bar when it is shown or comes to the front is looked at
  again after a second (`Tick::Newcomer`).

## Moving windows

A preview dragged out of the bar becomes a card of its own (`Overlay::haul`). It follows the pointer without a spring, on every
screen it touches, so between two screens each shows its part. The outline is where the window will go; no outline means that
letting go changes nothing: over the bar, over the place the preview came from, or on the same screen for a maximised window.

`wins::landing` works that out from the window as it is now, and `wins::move_to` does it. An ordinary window keeps its size,
corrected for the scale of the other screen, and its invisible edges do not count. A maximised one has to be restored first:
Windows keeps it on its screen otherwise. Everything is posted, never sent, so a program that hangs cannot take the bar with it.

The live picture is moved, not registered again, or it would blink with every step of the mouse.

## Notification-area icons

Programs send their icons to the window of class `Shell_TrayWnd`. Mantel has one of the same name in front of Explorer's, reads each request, and
passes it on unchanged, so Explorer stays up to date and takes over without a gap when Mantel ends. The layout of those requests is
not documented by Microsoft; the notes of the [ManagedShell](https://github.com/cairoshell/ManagedShell) project (Apache-2.0) were the source.
The parser accepts any bytes without panicking.

## Limits and faces

Plan limits are read, not asked for, unless the person wants it (below). `core/usage.rs` turns each source into the same accounts: the files T3 Code refreshes in
`~/.t3/caches` (only the limits; the rest of those files is left alone), the sessions Codex writes down, what Claude Code hands to its status
line, the history the Claude app keeps of its percentages (without when they start over; that is taken from another reading if one knows), and files or addresses in a format of our own. The same account from two sources is one account, with the newer numbers. An
account T3 Code has not refreshed for a day longer than the others is a leftover and is not shown. Numbers, bars and rings say what is left, unless the settings ask for what is used.

Whoever has several accounts of Claude gives each a folder with `CLAUDE_CONFIG_DIR`, and the status line of each writes a file of its own. What Orca keeps is
read if that is switched on. Claude Code and Codex can be asked for the numbers of right now (`shell/ask.rs`, two switches, both off at first): with
`claude /usage` and `codex app-server`, without a window, in a job that ends them with everything they started, and only while somebody can see the numbers. Neither the keys
they sign in with nor the addresses they call are read. Nothing is started while the bar runs as administrator.

The agents of T3 Code come from its database, `userdata/statev2.sqlite`. It is opened read-only and only for the length of one query (3 ms on a
database of 1.2 GB), because T3 Code replaces the file when it tidies up, and only after its write-ahead log has changed. The query asks for
titles and states, never for messages. `core/agents.rs` decides what they mean, by the rules T3 Code applies itself. A database this does not
understand is the same as none.

The sessions of GitHub Copilot (`core/copilot.rs`) and OpenCode (`platform/opencode.rs`) can be told about too; both are off at first, and nothing is looked for until then. Only the
kinds and states of what happens are read, not the words.

Windows gives other programs the words of a notification but not its picture. That is in the original text, which Windows keeps in
`wpndatabase.db`; it is opened read-only, with the SQLite that comes with Windows, and only when there is a new notification. That there is one shows in the size and
the time of that file and its write-ahead log: asking Windows for the list takes several calls into another process for every notification in it, which with
50 of them was all the work an idle Mantel did (`core/looks.rs`). If reading ever stops working, the icon of the app
is shown instead.

The same text can say where a click leads. An address that anybody can open is opened; what only the sender understands is not guessed at, and the app
comes forward instead. A message never puts a window away, as a click on the icon does.

## Uninstalling

Windows has a list of apps and a list of uninstallers, and nothing that ties one to the other. `core/removal.rs` does, by the name without its
version, the program the entry shows as its icon, and the folder. A folder that holds several entries proves nothing, and two entries that fit equally
well are none. Then, and for everything without an entry, the menu leads to *Installed apps* in the settings of Windows.

Packages are removed by Windows directly, games by Steam, and the rest by their own uninstaller. Quite a few of those ask nothing, so Mantel does, and
names what the entry says: “Git”, not the “Git Bash” that was clicked. As uninstallers copy themselves elsewhere and end at once, the end of the
process means nothing. An app counts as gone when its entry is, and only then do its pins go.

## Beside Smooth

Mantel's bar began as a copy of [Smooth](https://github.com/fursonek/smooth), and both can be installed. Everything Windows tells programs apart by
has a name of its own here: the program, the data folder, the mutex, window classes and messages, the installed copy, its shortcut, the value that
starts it with Windows and the status line for Claude Code. If Smooth's status line is there already, it counts as the user's own and goes on
running behind ours. Settings of Smooth are read only once, when the person lets Mantel [take its place](INSTALL.md): `install.rs` copies them if
Mantel has none, and never says what is in them.

There is only one taskbar to hide, though, and one set of keys. While a window of Smooth exists, Mantel does not start (`--try` does), says so in one
line and touches nothing; `core/beside.rs` decides it. If Smooth is started later, Mantel sees that within two seconds, at the look around it takes anyway: it lets go of
the keys and the notification area, says the same line, and takes them back once Smooth has gone. The guard and `--restore` leave the taskbar alone
for as long.

Mantel has set the taskbar to hide itself by then, and Smooth writes down what it finds, to put that back in the end. So our tray host, which every
question about the taskbar goes through, tells Smooth how it was before, and stays three seconds longer for that. Should Smooth hear the wrong thing after all,
`taskbar.txt` is still there: when Smooth ends, Mantel or its guard puts the taskbar right. The guard waits for that as long as it takes, unless Mantel
is replaced or removed. Whatever puts the taskbar back goes through `shell/guard.rs`, which looks for Smooth first.

## Modules

Other programs can show something in the bar. They say it to Core, and Core tells the bar, as [PROTOCOL.md](PROTOCOL.md) describes. The bar works without
Core, whether it is missing, slow or dies: then only what modules show is missing.

- `core/ext.rs` reads the items one by one, so a bad one goes alone. It cuts what is too much, and finds out what is different, what runs by
  itself and what the person has to be told. No Windows and no drawing, so all of it has tests.
- `shell/ext.rs` is the connection, on a thread of its own. Whatever comes within a tenth of a second is looked at together, and the interface hears of it
  only if something is different.
- `views/module.rs` draws. It has two ways to lay parts out: in a line (islands, the pill, the end of a row) and below each other (panels, tabs, the grown pill).

**How the bar notices Core.** It does not ask. Core sets a named event, `Local\<name of the pipe>-up`, once it listens. The thread tries the pipe once
and then sleeps until that event is set, which costs nothing. The event belongs to whoever has it open, so one that Core left behind when it died is found out by a
try that fails, and reset. Only a Core that is there but refuses or breaks off is tried again and again, after 1, 2, 4… seconds and at most every five minutes.

**Starting Core.** If `mantel-core.exe` stands beside the bar, the bar starts it (`companion.rs`), outside of any job, so that ending one does not end the other. It
comes again after a crash, after one second and then five, but not a third time within ten minutes; the modules page has a button for that. When the person quits, the
taskbar comes back first, then Core is asked to quit, and is ended only if it does not within six and a half seconds. When the bar crashes, Core stays and the next bar finds it;
that bar did not start it, so it does not start it again if it crashes too. A bar with `--try` starts no Core, because Core takes keys. Neither does one with `MANTEL_HOME` but no `MANTEL_PIPE`.

**The modules page** in the settings shows what Core says: on and off, the settings of the manifest and the shortcuts. The bar keeps none of it and checks nothing;
Core refuses what does not fit, and the pill says why. A setting that is a list has no control yet.
Keys that another program has registered never reach the page, so they cannot be chosen by pressing them. That includes Win+Shift+S, which capture gets back with *Original keys*.

**Where things go.** The islands of all modules share one piece of glass at the end of the row, up to 30 % of the screen and 280 units for each; what does not fit is left out. The pill
gets 420 units, or 40 % of a narrow screen. In a line that is too long, text gets narrower first, then what is only to be read goes, and buttons last. What does not fit
at the end of a row stands below its title. The most
urgent activity is in the pill: `high` before a timer, `normal` before music, `low` after everything but silence. A `high` one brings the pill out
of hiding, once and for as long as a notification. Pointing at the pill grows it if there is `more`. Three tabs, eight menu lines, and five results of each search have room.

**What is visible.** A view notes the items it has really drawn (`Out::items`), and after each painting Core hears the list if it is another one.
Running time makes the bar wake up once a second only while such a time is in sight. A level that nobody knows stands still.

**Cards.** Notifications come out in the corner beside the bar, or in the one that was chosen (`alerts.corner`), on the screens that `alerts.screen` says. [rust-toast](https://github.com/StephenSHorton/rust-toast) keeps their stack: which are in full and which
lie behind another, the way there, how long, swiping, opening the stack under the pointer, and small windows for the mouse that never take the focus. The bar decides what comes out
(`App::toast`), what a click means (`State::pressed`) and how a card looks (`views/cards.rs`): it is glass like every panel, in the same window, and moves with the same springs.

- `State::cards` is what is out. `App::stack` (`shell/cards.rs`) tells the stack the difference after a change and asks which are still up. The stack answers
  from its own thread with messages, so only the thread of the interface draws. Without a card neither does anything.
- A card goes when its notification does: dismissed in the list, in Windows or on the phone. Its cross dismisses it there too. One that only ran out stays in the list.
- `layout::cards` keeps them beside the bar and out of the way of what is open. A screen that is full stays free of them, unless `alerts.over_full` says otherwise: they go to another one, or are out of sight while their time runs.
- The stack is Mantel's own. While it is out, `wins::corner_guests` looks a few times a second for the banner of Windows and the cards of other programs with
  rust-toast in the same corner; the stack stands beside them, and stays there until its last card has gone.
- Windows shows no popups of its own meanwhile (`platform/banners.rs`, *Hide the popups of Windows*). It has a switch for each app, `ShowBanner`; ours is put to 0 there once Windows
  has let us read notifications, for those who send something later as well. How it was is in `banners.txt` first, and comes back like the taskbar: at the end, by the guard, with
  `mantel --restore`, or when the cards are switched off. What Windows itself says and alarms keep their popup, as they may be answered only there.
- A click does what the card said when it was drawn, even if its notice has changed since.
- A small arrow says that a click opens something. Without one the click dismisses nothing: the list opens with all of the text.
- What the bar itself has to say comes out as the same cards: a timer that has run out, an event that begins, a finished download (off at first). The first two stay for
  20 seconds at least, one with a call to join for 30.
- While others see the screen, no card comes out (`alerts.quiet_shared`, `platform/privacy.rs`). Whether they do is only asked when there is something to tell. A recording that the person started
  with Mantel counts, background recording and instant replay do not. A reminder waits until nobody sees the screen any more.
- An event is told once, also when the clock is put back or a calendar is read again. One that the bar hears of too late for that is told when it begins (`due_reminders` in `shell/app.rs`).
- A finished download has one card: where the module for downloads or the phone tells of the file, that of the bar stays away or goes.
- The pill keeps what is not a notification: a code, a call, music, a timer, activities.

**Pages.** A text can have a page, such as a mail as its sender made it (`page` in [PROTOCOL.md](PROTOCOL.md#pages)). It stands in the place of the text and of the texts right after it.

- `shell/paper.rs` fetches it piece by piece, `core/page.rs` cleans and measures it, and `platform/webview.rs` has the browser of Windows paint it, without scripts and without a way to the internet. It is a picture
  that hangs in the scrolled part (`Body::hang`), so it scrolls with everything else and fades at the same edges (`SoftView`). Its links are places of the bar, as in any text.
- There is one page at a time, the first that a view has. It belongs to one mail and one asking; answers to an earlier one are dropped.
- While it loads, the usual loading line stands there. If it fails, the text does, until the panel is opened again. Only the browser itself failing twice in a row keeps the next mails text, for five minutes.
- Pictures that did not come are grey places with their words. What is too wide or too high to be shown says so.
- After an update of Edge the next page has the new version.
- Without a page there is no browser. Once nobody sees the page, it is closed after half a minute. What the browser keeps is in the folder `web` and goes at the start and the end of the bar.
- `cargo test -p smooth-shell -- --ignored --exact photos::pages_in_the_panel` takes pictures of it on a desktop that nobody sees.

**Commands.** One that the manifest calls destructive is asked about first, in a menu, and only then sent as `confirmed`. How a command ended is said
only when it went wrong. If the reply was lost, the bar says so and does not try again by itself. Nothing of it is written down anywhere.

**Notices** stand in one list with the notifications of Windows, and come out as the same cards, so *Do not disturb*, a focus timer and a full
screen count for them too. `core/notices.rs` decides what is listed, what comes out as a card and what is hidden because it was dismissed.

- A dismissed one is out of sight at once, while its module is asked. If the module fails, or nobody knows, the bar subscribes to its items once more,
  and what is still in that snapshot is in the list again. Nothing is said about it and no card comes out. *Clear everything* does the same with each.
- Which cards have come out is in `cards.json`, as numbers made from the ids: an id could say something about the person.
- What reaches the PC twice, through Windows and through a module, is one line only if the app has the same name, it is the same message of the same person and the times
  are less than a minute apart, one for one (`same` in `core/notices.rs`: the phone puts names in front and the line before above it). A module does not
  bring out a card for what Windows told in the last minute, also if that is gone again. The line of the module stays, because it has the buttons; dismissing it removes the other too. If the card
  of Windows was out first, what is done with it is done with that line: a click asks the module, and the cross dismisses both. Windows
  passes on nothing that would identify a message, so another name for the app, words translated on one side, or a phone that is more than
  a minute late are two lines. If the copy of Windows comes only after the notice was dismissed, it shows as well.
- A button that asks for text opens a field below it in the list, also when it is pressed on a card, which never takes the keyboard. The text is a
  draft like that of other fields (`Field::Typed`), under a number made from the module, the notice and what the module says the field is for. It stays
  while the panel is closed and until the call has ended with `ok`. If the module takes the notice away meanwhile, its line stays for as long as there is text. While a call is under way Enter does nothing, so nothing is sent twice.

**How it looks.** The bar tells Core its theme, accent, movement, transparency and how round corners are, as they are painted, when it connects and when one of them changes.

Pictures are read only from drives: a path into the network would make Windows sign in at whatever computer the module names.

## New versions

`mantel-setup` looks for them, fetches and installs them, see [INSTALL.md](INSTALL.md). The bar only asks it: five minutes after the start and then once a day,
if it is the installed copy. It says each version once, and offers it in its menu and under *About*. *Check now* there asks at once and always gives an answer, also that there is nothing newer or that GitHub does not answer (`versions.rs`); the daily look keeps quiet about both. `core/release.rs` compares versions and remembers in `update.json`
which one ran, was told, or did not start; the last is written by `mantel-setup`. When that starts a bar, `MANTEL_UP` names an event which the bar sets once it has painted everything.

## Files

In `%LOCALAPPDATA%\Mantel` (or the folder in `MANTEL_HOME`):

| | |
|---|---|
| `config.toml` | settings; a wrong value falls back alone, an unreadable file is kept as `config.broken.toml` |
| `todos.json`, `events.json`, `stash.sealed`, `screen.json` | your data; `stash.sealed` is sealed, and is a plain `stash.json` in the folder of `MANTEL_HOME` |
| `habits.json` | what was chosen in the search for which letters; only apps, tools and pages of the settings |
| `timer.json` | the timer that runs |
| `cards.json` | which cards of modules have come out |
| `stash` | the pictures that were copied, sealed |
| `taskbar.txt` | there only while the taskbar is hidden |
| `banners.txt` | how the popups of Windows were, while they are hidden |
| `claude.json`, `claude-….json` | the last plan limits Claude Code reported, one file for each account |
| `update.json` | which versions ran, were told, or did not start |
| `crash.txt` | the last panic, if there was one; it is not sent anywhere |

Core and the modules keep theirs in the same folder ([CORE.md](CORE.md)). When the bar is removed with its settings, only what `store::erase` names goes, so a new
file of the bar has to be added there.

Every file is written next to the old one (`<name>.<process>.<number>.tmp`) and then swapped in, so a power cut leaves either the old or the new version.

## Trying things

- `scripts/package.ps1` builds the bar, Core and the modules that are there, and puts them into `dist/Mantel`, the [package](INSTALL.md) that can also be installed. `scripts/try.ps1` tries that folder in place of Smooth and
  brings Smooth back when Mantel is quit, crashes or does not come up, and when the window of the script is closed. It says what it will do and waits for Enter. The trial has
  a data folder of its own, `%LOCALAPPDATA%\MantelTrial`, and does not offer what would outlive it: starting with Windows and connecting Claude Code. If ever there is no bar: `try.ps1 -Restore`. `scripts/try.test.ps1` goes through all of it with stand-ins.
- `mantel --try` starts beside the taskbar and takes no keys.
- `mantel --render <view> out.png [light] [contrast] [12h] [many] [pl|ar|…] [scale=1.5] [screen=1366x768] [scroll=300] [open=home] [set=bar.edge="left"] [wall=picture.jpg]` paints one view with made-up data and no window, and names every text that does not fit: `bar`, `home`, `home-week`, `home-more`, `home-failed`,
  `month`, `notes`, `start`, `search`, `clips`, `clips-pictures`, `shot`, `quick`, `quick-all`, `start-list`, `wifi`, `sound`, `weather`, `switcher`, `settings-look`, `widget-ai`, `pill-timer`…
  With made-up modules: `settings-modules`, `settings-modules-off`, `settings-modules-menu`, `settings-modules-hear`, `modules`, `module`, `module-choices`, `module-grown`, `module-tab`, `module-menu`, `module-sure`, `module-search`, `module-inbox`, `module-mail`, `module-edit`, `menu-bar`, `look-<words>` (with files; `look-harbour+` while they are looked for, `+off` and `+building` without the help of the index), `notices`, `notices-more`, `notices-reply`, `notices-kept`,
  `card`, `card-notice`, `card-plain`, `card-long`, `card-own`, `card-soon`, `card-download`, `card-clear`.
- `mantel --render cards out.png [cards=long,notice,,own] [with=settings-look] [open] [solid] [edge=top]` paints a whole screen with the bar, a stack of cards and a panel beside it.
- `mantel --render layers <folder> <view>…` takes views apart: the content without the glass, icons on their own, and `layers.json` with where it all goes.
  Views can have a value there, such as `pill-volume:0.4` or `search:timer 10`. Pictures and the film are put together from these.
- `MANTEL_HOME` is the data folder. Two copies with different folders can run at once.
- `MANTEL_SCREEN=1` uses that monitor only, counted from 0; `1,2` uses both. `MANTEL_TEST=1` is for automatic checks: the program takes neither the focus nor the clipboard.
- `cargo run -p smooth-platform --example probe -- <part>` prints what the platform layer sees.

## Left out on purpose

- An assistant to chat with: not before 1.0. It needs keys, a renderer for answers, and a good reason to be in a shell.
- Updates that install themselves: a shell should not restart in the middle of something. It says that there is one, and waits.
- Replacing Win+Tab: Windows has no public interface for it.

## Finding files

- `core/search.rs` gives every name points for what was typed: the name itself, its beginning, the beginning of a word, first letters, letters with gaps, and least of all one slip of
  the fingers, which never stands above what was typed right. Commands that end a session and the titles of windows only match what was typed right. `core/habits.rs` lifts what was chosen before for the same letters.
- If wanted, files come from the program Everything while it runs (`platform/files/everything.rs`, off at first). It is never started, and when it does not answer, the index does.
- Start asks the index of Windows in its own language (`crates/platform/src/files.rs`). Names with words that begin so are there within 0.1 seconds of a letter; names that have three or more letters somewhere inside follow after about half a second, if there are fewer than eight and nobody types for 150 ms. The next letter takes back the old question, and chooses among the last 64 names until its own answer is there. The connection lasts as long as Start is open.
- Below the last row stands "Searching this PC…" until files and modules have answered, for 0.4 seconds at least so that it does not blink with every letter. A module that has not answered after 8 seconds is not waited for. If only the web is left it says that nothing was found, but only once the index has answered; or it says that Windows Search is off or still indexing. A screen reader hears of it once it takes longer than that, and of the end.
- What comes later than 0.15 seconds after the last letter never moves the chosen row or one above it. So Enter does what it did, even if that is the web. One exception: while the search has only just begun, for those 0.4 seconds, the first find still goes above a web search in the first row. The height of the panel is always the same.

## Finding modules

- A module with a [window](PROTOCOL.md#modules) is found as an app, by its name and its words. `crates/shell/src/search/whole.rs` has whole lists, as a real PC has them, with what comes first for everyday words.

- Start offers at most three things of modules for whole or begun words of three letters and more (`crates/core/src/offers.rs`): what still has to be set up, commands, settings. They stand below programs and files, and above the web if they or their module are called so. One that goes exactly by the word stands before settings that only have it in their title. What only has the word in its manifest, such as "youtube", stands below the web, so that Enter still goes there. Words that belong together count once two of them are typed. Nothing is asked of a module for that; it all comes from the [manifests](PROTOCOL.md#modules).
- A module with a main switch that is off is shown on one card, once. The first comes 90 seconds after the start or after the welcome window, the next an hour later, and none while something is full screen, a card or panel is open, or nobody is there. Which ones were shown is in `met.json`.
