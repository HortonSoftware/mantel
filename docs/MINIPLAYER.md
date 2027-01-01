# Mini player

Takes the browser tab with the playing video into a small window above everything, and puts it back. It is the very tab: its login, place in the video and sound go along, and nothing is loaded again.

While a video plays that can be taken, the bar has a button for it beside what is playing, and a line in its menu. The same again puts it back. There is a shortcut without keys; the person picks them in the settings.

## Setting it up

While it is on, the module is written down for Chrome (and Edge, if it is there) under `HKCU\Software\…\NativeMessagingHosts\mantel.miniplayer`. *Set up the mini player* is in the menu of the bar, in Start ("miniplayer", "youtube", "floating video", "pip"), on the *Modules* page of the settings, and beside what is playing while that is a browser. It opens a small window with what no program may do:

1. *Open Chrome* opens a new tab and has copied `chrome://extensions`; Ctrl+V and Enter. Chrome lets no program open that page.
2. Switch on *Developer mode*. If it is switched off later, Chrome switches the extension off.
3. *Load unpacked*, and the folder `extension`.

It is about the browser that plays, else the one that Windows opens pages with, if that is Chrome or Edge.

The window notices by itself when it works, and says so. Tabs that were open before need no reload.

If the extension is missing later although its browser is open, the shortcut says so first, since it may only be another profile, and the second time opens the same window. That another browser is open says nothing. The folder may be replaced, by an update or by a trial: a running extension loads itself anew when the version in its folder differs and no tab is out; otherwise Chrome takes the new one at its next start. So the version in `manifest.json` goes up with every change.

It is the same extension that [Downloads](DOWNLOADS.md) uses. Whoever has loaded it for one of the two has it for both.

The entry is there only while the module runs. Switching it off takes it away; the extension stays in Chrome until the person removes it, and does nothing without a module.

## How it works

```
Core ── module ══ pipe ══ the same program, started by Chrome ── extension ── page
           └── place, size and shape of the small window, from outside
```

- **The extension** (`crates/browser/extension`) moves the tab into a popup window and back: `back.js`. `page.js` lifts the player into the top layer of its page, where it fills the window without being moved in the page, and draws the controls.
- **The module** dresses that window: on top, no place in the taskbar or Alt+Tab, and a region that leaves only the page, with corners as round as *Round corners* in the settings of the bar says. The page draws its ring with the same radius, and both follow while a video is out. It also moves and resizes it while the person pulls, because with the frame Chrome's own edges are cut away. While no video is out it sleeps.
- The region alone is not enough: it cuts what Chrome paints, but Windows draws a title bar, a thin frame and a backdrop around it all the same. So the module also switches off the frame (`DWMWA_NCRENDERING_POLICY`), the backdrop (`DWMWA_SYSTEMBACKDROP_TYPE`) and the theme of that window. Without the last, the theme puts the whole window back at every new size.
- That something has happened to the window is heard (`EVENT_OBJECT_LOCATIONCHANGE`), and it is cut again at once. Once a second, while a video is out, it is also looked at whether it is still on top, which nobody says.
- A dressed window carries a mark with what it had before. A module that starts gives every marked window its frame back.
- The pipe is `\\.\pipe\mantel.miniplayer-<SID>` and lets in this user only.

## Home

The place is written down before the tab leaves: window, neighbours, pin, group. It becomes the active tab again only if nobody has chosen another meanwhile. If its window is gone, it gets a new one where the old one was.

| What ends | What happens |
| --- | --- |
| The module, Core, or the program in between | The extension notices and takes the tab home |
| The extension | The page undoes itself. If the window stays, the module gives it its frame back and takes it off the top |
| Chrome | The next start brings the tab back into its window; the page loads again, as after any restart |
| Module and extension at the same moment | Nobody is left. The window stays as it is until the module starts again; then it is an ordinary one |

## What it sees

- Only tabs that make a sound, and of these only YouTube. The button of the extension in Chrome has a switch for all sites.
- To the module goes: whether a video plays, its shape, and where the person pulls. No address and no title. Nothing is logged.
- For the way home after a restart of Chrome the extension keeps a hash of the address, only while the tab is out.

## Limits

- A live stream has a *Live* button in place of its length, red while it is at the newest part. The bar covers what can be gone back to. YouTube's own player is asked for that (`stream` in `back.js`), because the length of its video is an hour too long. Where a stream does not allow going back, there is no bar.
- On YouTube, mute and volume are set in its player (`sound` in `back.js`), not in the video: the player keeps its own and writes it into the video again whenever it loads something.
- Advertisements are left alone: while YouTube shows one, its own controls are there, and ours that would pass over it are not. On other sites this cannot be known.
- A real full-screen game covers it. F11 fills the screen with it, and F11 again makes it small.
- Closing the window with Alt+F4 or Ctrl+W closes the tab, as in any window of Chrome.
- The window has no shadow, and its corners are cut without smoothing.
- Sound-only pages, muted tabs and protected videos are not offered or not tried.

## Trying it

`cargo test -p mantel-miniplayer --test browser -- --ignored` drives a silent Chrome for Testing (`MANTEL_TEST_CHROME`) on a desktop that nobody sees, and leaves pictures in `target/pics`. `cargo run -p mantel-miniplayer --example miniplayer-pics` paints the setup window. `a_title_bar_never_stays` takes the shape away and brings the frame back in every way that is known. A picture of a window on a hidden desktop shows the frame of Windows, but black for both black and nothing. `--test setup` goes through the set-up, an update and a restart in the same way.
