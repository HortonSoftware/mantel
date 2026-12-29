# Plan

One program to look at, separate modules underneath. For one person first.

## Decided

- The bar is ours to redesign. It is no longer a fork that merges by itself ([Smooth](SMOOTH.md)).
- Core and the modules are Rust programs of their own. Each module can be switched off, and one that crashes takes nothing else down.
- One design: every window matches the bar.
- Rewritten from Toru: screenshots and drawing, library, instant replay, screen and background recording with a simple trim, sending files, auto clicker.
- Later, as modules: video editor, whiteboards, calls and transcripts, browser share and links. Whiteboards and calls wait for what Hearth does.
- Dropped: LAN.
- Google: Calendar, Tasks and Gmail, kept in step both ways. Dismissing an email hides it; *Mark read* is a separate button. No sending. Everyone signs in with their own account and, at first, their own Google project.
- Phone: a small Android app, so that dismissing a notification on either side clears it on both.

## Where it stands

All of the first list is built, released and in daily use since 2026-12-27: the bar, [Core](CORE.md) and 15 modules. The [releases](https://github.com/HortonSoftware/mantel/releases) say what came when. Mantel has taken the place of Toru and of Smooth, and updates itself.

Still to be confirmed by people who use it:

- Alt+Tab with League of Legends in full screen (changed in 0.9.4, tried with a stand-in for it), and the hidden bar on screens above each other (0.7.3).
- One card, not two, for a Discord message that comes on the phone and on the PC.
- Mails as pages with their pictures (0.9.0 and 0.9.1), with real mails.
- Discord calls: whether Discord opens them to an application without approval shows only when a person tries.
- Recording with sound and on HDR screens, and the clicks of the auto clicker, in real use.

Ideas that were offered and not decided:

- Copying text out of a mail that is shown as a page. Now *Open in Gmail* is the way.
- Opening a mail marks it as read in Gmail. That may not be what everybody wants.
- Win+E opening the window for files. Windows' own stays unless the person asks for it.
- One Google registration for everybody, so that nobody needs a project of their own.
- The phone app as a download, which needs a signing key of its own.

SVG pictures in mails are refused on purpose: they can carry code, and Gmail does not show them either.
