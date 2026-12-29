# Smooth

The bar began as [fursonek/smooth](https://github.com/fursonek/smooth). We left it so that we can redesign the bar, and still look there for fixes.

- Last checked: 2026-12-29
- Last checked commit: 0b93af734ee2cc3ff02f89d10e24eb874bd22107
- Release: 0.7.1

`scripts/smooth-check.sh` reads these lines and says what is new since then.

## Going through what is new

1. `bash scripts/smooth-check.sh --list` shows the commits and the files they touch.
2. Read each change before it is built. Its tests and build scripts would run on this PC too.
3. Take a fix with `git cherry-pick -x <commit>`, or write it again if our code has moved on.
4. Add a row below for each change or group of changes, then set the lines above to the last commit that was read.

Safety of the taskbar, the notification area, keys and crashes come first. New features and languages are taken only if they are wanted.

| Smooth | What | Decision | Why |
| --- | --- | --- | --- |
| up to 0.6.0 | Everything | Taken | Where Mantel starts. Not read commit by commit |
| 0.7.0, 0.7.1 | Merged as a whole (542 commits), so that `git merge` finds the next ones | Taken, but for the rows below | Read by area before it was built |
| 0.7.0 | Bar at any edge, rows at both ends, a bar of its own for each screen, one strip of glass, virtual desktops, graphics card, marks, badges, touch | Taken, with Smooth's defaults | |
| 0.7.0 | Start: folders, list, sizes, menus of apps, forgiving search, Everything | Taken | A name that is only a slip away stands below what was typed right |
| 0.7.0 | Quick settings: choice and order of tiles, VPN, hotspot, night light, sticks and disks | Taken | |
| 0.7.0 | 24 more languages, from right to left, other calendars | Taken | Texts of Mantel are there in all of them |
| 0.7.0 | The clipboard list is sealed on the disk | Taken, changed | If Windows does not seal it, nothing plain is written. A plain list of before is taken over |
| 0.7.0 | The taskbar is made see-through, not hidden | Taken, changed | `mantel-setup` can undo it as well |
| 0.7.0 | Asking Claude Code and Codex, sessions of Copilot and OpenCode, lyrics, air quality | Taken, off | They start programs, read what others keep, or tell a server something |
| 0.7.0 | Notifications: corner, screen, over full screen, quiet while the screen is shared, downloads, reminders | Taken, changed | They are settings of our stack of cards |
| 0.7.0 | A bar for each screen; × in Alt+Tab; the search in the settings | Joined with ours | One of each. What was chosen before is read |
| 0.7.0 | Hiding the popups of Windows by moving their window | Left out | Ours switches them off for each app and puts that back |
| 0.7.0 | Smooth's own card for notifications | Left out | rust-toast has them |
| 0.7.0 | Its updater, installing from the settings, ARM64 builds, starting with Windows after a move | Left out | `mantel-setup` does that, with signatures |
| 0.7.0 | `panic = "abort"` and building for size | Left out | A part that fails must not take the bar along |
| 0.7.0 | Its workflows, list of changes, film, links to its pages | Left out | They are about Smooth |

Open there and worth a look: #341, #237 and #116 (plugins), #645 (Google Calendar and Tasks), #473 (CalDAV).
