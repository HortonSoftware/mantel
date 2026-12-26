# Stephen's fork of Smooth

[Smooth](https://github.com/fursonek/smooth) with my changes on top. It follows the main branch of the original by itself.

## How it stays up to date

Forty seconds after it starts, and every six hours, Smooth runs `update.py`. That

1. merges the main branch of the original into this one,
2. saves the settings of the PC in [`settings.toml`](settings.toml),
3. tests and builds the result when a program file has changed, and draws three views as a check,
4. pushes to this repository, only if all of that went well.

Then the pill offers the new version, as it does in the original: *Update now* installs it, and an update that does not start is taken back.
If both sides changed the same lines, the pill says in which files. Until that is solved by hand, the fork goes on without the new changes. The same
happens when the original does not build; that is tried again after a day.

The number of a version is that of the original with the count of commits as its last part, such as 0.6.190.

## Settings

A new installation starts with `settings.toml`. This repository is public, so the updater leaves out names, towns, calendar and other
addresses, accounts, and lists of apps such as pins. They stay in `%LOCALAPPDATA%\Smooth\config.toml`.
With the fork on more than one PC, the last one to look wins.

## Installing

Needs Git signed in to GitHub, Rust with the Visual Studio C++ build tools, and Python 3.12 or newer.

```powershell
$root = "$env:LOCALAPPDATA\Programs\SmoothFork"
mkdir -Force $root
copy fork\update.py $root
python -I -B "$root\update.py" update
& "$root\ready\smooth.exe" --install
```

`update.py status` tells where things are, `update.py update` looks now and also retries a build that failed. The rest is in `update.log` there.

## Working on it

Commit and push to `main`; the next look builds it. Builds made by hand never update themselves.
A new `update.py` is taken over first, if it passes its tests.
The updater has its own clone in `SmoothFork\source`, so work in progress is never touched. Its tests:

```
cd fork
python -B -m unittest test_update
```
