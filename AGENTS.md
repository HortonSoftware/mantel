# Working on Mantel

Read [the plan](docs/PLAN.md) first. It says where things stand and what is open.

Each module has a page in `docs`, with what it does, how it is built and how to test it. [CORE.md](docs/CORE.md) and [PROTOCOL.md](docs/PROTOCOL.md) are how they talk to each other, [BAR.md](docs/BAR.md) is the bar.

When somebody reports a problem, `mantel-core.exe status` in the installed folder says which modules run, and `mantel-setup.exe state` in `%LOCALAPPDATA%\Programs\Mantel Setup` which version is installed. Crash dumps are in `%LOCALAPPDATA%\CrashDumps`. Mails, tasks and events of the person are private: count them if you must, and never print them.

## At the start of work

Run `bash scripts/smooth-check.sh`. It fetches and counts; it merges and builds nothing. If it says that Smooth has moved on, tell the person in one line how far, and offer to go through it. Never merge Smooth by yourself. How to go through it is in [docs/SMOOTH.md](docs/SMOOTH.md).

## Rules

- **The person's taskbar is live.** It is the installed Mantel (`%LOCALAPPDATA%\Programs\Mantel`), or Smooth where Mantel has not taken its place. Never stop, replace or configure it unasked, and never read its settings folder (`%LOCALAPPDATA%\Mantel`, `%LOCALAPPDATA%\Smooth`). Test builds run with a scratch folder.
- **Nothing private in the repo:** no accounts, tokens, client secrets, addresses, towns, names of people, or settings of a real computer.
- **Quiet tests:** no sound, no window that takes the focus, no made-up mouse or keyboard input, no notification on the real desktop. Listeners use named pipes, or `127.0.0.1` if they must.
- **Named tests only** while working. The lead runs the full suite and release build once, at the end. No CI.
- **Write a batch, then compile once.** Compiling is the slow part, and everybody on the PC waits for the same line.
  - Finish everything that belongs together first: the code, its tests and its callers. Read it through once. Then compile.
  - Fix all errors of a run before the next one, not one at a time.
  - Put what is needed into one command, with only the packages that changed: `cargo test -p <package> <names>` compiles and tests in one go.
  - No compiling for changes that cannot break it, such as docs and comments. No release build to look for errors.
- **Heavy builds** go through `hearth run -- <command>` on a PC that has it: the first one in a new worktree, release builds, and the whole workspace. A small one of a single package does not have to wait in the line.
- **Releases are built here, never on GitHub.** Build, sign and check on this computer, then ship the finished files: `scripts\publish.ps1`, then the same with `-Publish -NoBuild`. No GitHub Actions, no workflow files, no build started by a tag. Only the lead releases, and only when the person asked for it. The steps are in [docs/INSTALL.md](docs/INSTALL.md#making-a-release).
- **Work side by side.** Parts that do not touch the same files start at the same time, each in a worktree of its own. Say so in the prompt of each agent, together with the rule about batches.
- **Licences:** all of Mantel is GPL-3.0-only, except the three drawing crates from Smooth. Code from Smooth's other crates stays in the bar. See [docs/LICENCES.md](docs/LICENCES.md) before moving code between folders or adding a dependency.
- **The repository is public.** Whatever is pushed, also in a commit message, can be read by everybody at once.
- Few dependencies. A new one needs a reason in the commit message.
- The interface is spare: no permanent explanations. Times are written as 4:00 PM.
