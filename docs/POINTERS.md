# Mouse pointers

A module with six sets of pointers of our own (soft, classic, slim, round, dot, pixel): white, black or the accent of the bar, in the size that is set in Windows or one of three others. It is off until the person switches it on, in its window or in the settings.

Every set has all seventeen, each described in code as outlines (`sets/`, one file for each set; what they share is in `sets/kit.rs`), and drawn for the size and scaling that is needed. None is a picture that is scaled. Each has its body in one colour and a line around it in the other, so that one of the two is seen on any ground.

## They never outlast the module

They are set with `SetSystemCursor`, which lasts until the end of the session, and nothing is written into the registry. Signing out always brings the old ones back.

| When | What puts those of the person back (`SPI_SETCURSORS`) |
| --- | --- |
| Switched off, stopped, or Core ends | The module |
| The module crashes or is ended by force | A helper, `mantel-pointers --mind`. It is outside Core's job, is there before the first pointer changes, and sleeps until its input ends |
| The helper is ended | The module starts another one. If that ends at once as well, the module puts them back |
| Both are ended by force | The next start of the module, which finds a mark in its folder |

If the helper cannot start, nothing is changed, and if ours are there already, they are taken back.

## When they are not used

- A contrast theme is on.
- The session is a remote one. Each step of a pointer that moves would go over the line.
- A pointer style or colour is chosen in the accessibility settings of Windows (`CursorType` is not 0; that 0 is the plain white one is our understanding, Windows does not document it), unless the person says otherwise. The size alone does not count, it is followed.

The window says which, and those of the person are there meanwhile. A pointer scheme from the old control panel is replaced.

### Instead of the style of Windows

*Use instead of your Windows pointer style* (`instead`) is off at first. The window has the switch above the note about the unused pointers, only while such a style is set and ours are switched on, and it is taken back there. The way to that page of Windows is there as long as the switch is. The settings of the module always have it. A contrast theme and a remote session win all the same, and the size of Windows is followed as before.

Nothing about the style is changed in Windows. If another colour is chosen there while ours are on, Windows shows it for a moment, ours are set again, and the new one is what comes back later.

What comes back, and how sure that is:

- Documented: `SPI_SETCURSORS` "reloads the system cursors". From where is not said, nor is `CursorType`.
- Seen in the registry of Windows 11 with a colour of one's own (`CursorType` 6): the entries in `Control Panel\Cursors` name files that Windows has made in that colour, in the folder of the user. We write neither the entries nor the files, nor `CursorBaseSize`. So reloading should give the same colour and size.
- [Reported](https://learn.microsoft.com/en-us/answers/questions/2150917/setsystemcursor-not-honoring-cursor-size): it works for an ordinary user. A program of the system account got the size but a white pointer. The module and its helper run as the user.
- Not proven: that colour and size really look the same after switching off, ending and crashing, as no test may change the pointers of a session. If they do not, choosing the colour again in Windows or signing in anew should bring them back.

## Following changes

Nothing is asked at intervals. A window that is never shown gets the messages of Windows about settings, colours, screens, sleep and the session, and two places in the registry wake the module when something is written there. A quarter of a second later the pointers are set again, if Windows may have put its own back, or drawn anew.

Windows 11 makes every pointer of the system larger when it shows it, by the size that is set in its settings, also one that was already drawn at that size. With size 48, one of 32 pixels was shown at 1.5 times that, and blurred. So the pointers are made with `SetThreadCursorCreationScaling` for so many dots to an inch that nothing is left to enlarge: those of the screen, times the size in Windows, divided by 32. Measured on one computer with size 48 at 100 percent: pictures of 24, 32, 48 and 64 pixels are then shown as they are. `CURSOR_CREATION_SCALING_NONE` does not do that. Other scalings follow from the same rule and were not measured.

Only if screens have different scaling does the module hear the mouse move, look at most five times a second where it is, and draw the set for that screen. While the mouse lies still, it sleeps.

A game or program that shows a pointer of its own does so as before. One that replaces those of the system keeps them until the next change that is heard.

## Trying it

`cargo run -p mantel-pointers --example pointers-sheet` draws every set at 100 to 300 percent on several grounds, and enlarged with its hot spots. `--example pointers-window` draws the window. Neither changes a pointer.

With `MANTEL_TEST=1` everything runs and no pointer is changed. Tests never call `SetSystemCursor` or `SystemParametersInfo`: both act on the whole session, also from a hidden desktop.

Not tried yet, because only a real session shows it: how the pointers look in it, whether Windows takes the ones for pen, person, pin and help (its documentation does not name them; if not, those stay as they are), screens with different scaling, sleep, and the way back to a colour of one's own.
