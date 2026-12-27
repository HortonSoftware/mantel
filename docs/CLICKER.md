# Auto clicker

A module that clicks for the person: left, right or middle; once, twice or held; up to 500 times a second; at the pointer or at up to 50 places in turn; by hand, for a number of clicks or for a time.

It clicks with the real mouse. To try it without that, set `MANTEL_TEST=1`: everything runs, and nothing reaches the mouse or the keyboard.

## What ends a run

| | |
| --- | --- |
| The stop key | Esc, or F8, F9 or Pause in the settings. It is heard as raw input, whichever program has the keyboard, and is not taken away from that program. It also ends the seconds before the start. |
| A corner of any screen | 8 pixels. Before each click, and as soon as the mouse moves. At places, the clicks wait while a hand moves the mouse and for a second after, so that it gets to a corner or a Stop button. |
| The mouse | A button, the wheel, or a clear movement within half a second. Can be switched off in the window. |
| The session | Locked, another user, a remote connection, sleep. A button that is held is let go before the computer sleeps, or about a second after it wakes. |
| Stop | In the pill, the panel and the window, with the shortcut, and by any program that may call commands. |
| The bar | If nothing shows that it runs, it does not run. |
| Core or the module | Also if they crash. |
| The limits | 12 hours and 10,000,000 clicks, whatever is set or is in the file. |

If the key cannot be heard or the helper cannot start, nothing starts. Nothing about a run is saved, so nothing starts again after a restart.

## The button is never left down

Each press belongs to a value that lets go when it is dropped, so also after an error in the program. It counts as let go only once Windows shows it as up; if it does not, the run ends and the helper below goes on. For a crash there is a helper, `mantel-clicker --mind <button>`, for as long as a run takes. It is outside Core's job and sleeps until its input ends. If that happens without a word that all is well, it lets go of the button; on the lock screen it tries again each second until it can.

## Who may start it

`start` is destructive, so Core asks the person before an agent gets through. `toggle` cannot be marked so, or it could have no shortcut; the module itself takes it only from Core's shortcut and the bar. From the bar and from `start` there are some seconds first, from the shortcut there are none.

## Timing

One thread waits on a timer of high resolution. A click that is late does not delay the later ones, and what was missed is left out and not made up for in a burst. `cargo run -p mantel-clicker --example clicker-measure` measures it against an output that only writes down the time. On a PC whose processor is fully busy, clicks come late or are left out.

## What it cannot do

- Windows lets no ordinary program click in one that runs as administrator. Windows does not say so, and the clicks are lost.
- Many online games forbid it.

`cargo run -p mantel-clicker --example clicker-pics` draws everything without a window.
