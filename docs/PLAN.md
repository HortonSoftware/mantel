# Plan

One program to look at, separate modules underneath. For one person first. Toru and the present taskbar keep running until the parts here replace them.

## Decided

- The bar is ours to redesign. It is no longer a fork that merges by itself ([Smooth](SMOOTH.md)).
- Core and the modules are Rust programs of their own. Each module can be switched off, and one that crashes takes nothing else down.
- One design: every window matches the bar.
- Rewritten from Toru: screenshots and drawing, library, instant replay, screen and background recording with a simple trim, sending files, auto clicker.
- Later, as modules: video editor, whiteboards, calls and transcripts, browser share and links. Whiteboards and calls wait for what Hearth does.
- Dropped: LAN.
- Google: Calendar, Tasks and Gmail, kept in step both ways. Dismissing an email hides it; *Mark read* is a separate button. No sending. Everyone signs in with their own account and, at first, their own Google project.
- Phone: a small Android app, so that dismissing a notification on either side clears it on both.

## Order

1. Done: this repo, and Smooth no longer merged by itself.
2. Done, tried as a whole by hand on 2026-12-26: [Core](CORE.md), the [module protocol](PROTOCOL.md) with a checker, the design kit, and the bar running on them.
3. At the same time:
   - Capture: the [prototype](CAPTURE.md) was tried by hand on 2026-12-26 and its look and feel stay. Drawing, the [library](LIBRARY.md), and [recording and replay](RECORDING.md) are built, not yet seen live.
   - [Google](GOOGLE.md): sign-in, Calendar, Tasks and Gmail are built against a made-up server, not yet tried with a real account.
   - Notifications: cards and history for modules, and the [phone](PHONE.md) as far as its test over night.
   - Notifications: cards in the corner, history for modules, and the [phone](PHONE.md) as far as its test over night. It also answers messages, rings the phone and shares copied text; not yet tried with a real one.
4. Built and tested without the real desktop, not yet tried by hand:
   - [Sending files](SEND.md) and the [auto clicker](CLICKER.md).
   - The [mini player](MINIPLAYER.md): the tab with the playing video in a small window above everything.
   - [Downloads](DOWNLOADS.md): those of the browser through the same extension, and those of Steam from its files.
   - [Window arranging](TILING.md) and [workspaces](WORKSPACES.md).
   - The [right-click menu](MENU.md) and [mouse pointers](POINTERS.md) of our own, both off until switched on.
   - [Discord](DISCORD.md): a call as a pill. Whether Discord opens its calls to an application without approval shows only when a person tries.
   - The last two hours in the [background](RECORDING.md), with markers and a timeline.
5. [Installing for good](INSTALL.md), taking over from Smooth and Toru, going back and updates are built and tested with stand-ins, not yet on a real PC. Taking over brings the pictures, clips and shortcuts of Toru.

## Small tests before the big pieces

- The phone app after the phone has been idle for a while.
- Memory with everything running, and recording beside a game.
- Sign-in and read state with a real Google account.
