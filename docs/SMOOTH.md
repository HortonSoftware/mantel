# Smooth

The bar began as [fursonek/smooth](https://github.com/fursonek/smooth). We left it so that we can redesign the bar, and still look there for fixes.

- Last checked: 2026-12-26
- Last checked commit: f8599a83c7216d11eca02cb884f4af203839281f
- Release: 0.6.0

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

Open there and worth a look: #341, #237 and #116 (plugins), #645 (Google Calendar and Tasks), #473 (CalDAV).
