# Working on Mantel

Read [the plan](docs/PLAN.md) first.

## At the start of work

Run `bash scripts/smooth-check.sh`. It fetches and counts; it merges and builds nothing. If it says that Smooth has moved on, tell the person in one line how far, and offer to go through it. Never merge Smooth by yourself. How to go through it is in [docs/SMOOTH.md](docs/SMOOTH.md).

## Rules

- **The person's taskbar is live.** It is a separate program (`Smooth`) with its own settings. Never stop, replace or configure it, and never read its settings folder. Test builds run with a scratch folder.
- **Nothing private in the repo:** no accounts, tokens, client secrets, addresses, towns, names of people, or settings of a real computer.
- **Quiet tests:** no sound, no window that takes the focus, no made-up mouse or keyboard input, no notification on the real desktop. Listeners use named pipes, or `127.0.0.1` if they must.
- **Named tests only** while working. The lead runs the full suite and release build once, at the end. No CI.
- **Heavy builds** go through `hearth run -- <command>` on a PC that has it.
- **Licences:** code from Smooth's GPL crates stays in the bar. See [docs/LICENCES.md](docs/LICENCES.md) before moving code between folders.
- Few dependencies. A new one needs a reason in the commit message.
- The interface is spare: no permanent explanations. Times are written as 4:00 PM.
