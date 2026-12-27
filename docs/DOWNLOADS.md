# Downloads

One ring in the bar for everything that is loading. A click opens the list, with progress, speed and time left. What is done can be opened or shown in its folder, and a notice says so, unless the list is open at that moment. While nothing loads, nothing is there.

## The browser

*Show downloads of the browser* in the menu of the bar sets it up. If the extension of Mantel is not in Chrome yet, a window opens with the one step that no program may do: loading the folder `extension` under `chrome://extensions`. After that Chrome opens a small page of the extension, where the person switches the downloads on and Chrome asks once more. The button of the extension opens the same page, to take it back.

There is **one extension** for all of Mantel (`crates/browser/extension`), with a fixed id. Every module that needs it is a native host of its own, `mantel.<module>`, and writes itself down for the browser while it runs. The extension tries each of them, and again every half minute while one is away. So one module works without the other, and a second one finds an extension that is there already. A package has a copy of the extension beside each of these modules; they are the same, and the person loads any one of them.

What both modules share is the library `crates/browser`: the pipe, the entries in the registry, the window for the setup, and what the tests need to drive a browser.

- The extension sends the path, the size, how far it is, and whether it waits. No address, and nothing of a private window. The module keeps that in memory and logs nothing.
- Chrome says when a download begins, waits and ends, but not how far it is. That is asked for once a second, only while the ring or the list can be seen and something is running.
- Pause, go on and cancel go to the browser. If the browser has a question about a file, the row says so, and the question is answered there.
- Files are opened by Explorer, as with a double click, with whatever Windows asks about files from the internet. Tools cannot do that without the person.

## Steam

Steam offers no way to ask. The module reads what Steam writes beside its games: `steamapps/appmanifest_<number>.acf` in each library, and `libraryfolders.vdf` for the libraries. Windows says when one of them changes. Nothing is written, and no other file of Steam is read. There is a switch in the settings.

**Not proven.** The format is known from public descriptions, not from Valve, and has been tried with made-up files only:

- `StateFlags`: 4 installed, 512 paused, 256, 1024 and 1048576 and others under way; `BytesDownloaded` of `BytesToDownload`.
- How often Steam writes these numbers during a download. If it does so seldom, the ring moves in steps, and the speed goes away after a minute of silence.

So a game shows only if its file changes while the module watches, and goes after ten minutes without a change. Pausing is done in Steam; a click on the row opens it there.

## Limits

- Edge takes the same extension, loaded once more there. It has not been tried.
- What was done before is not kept: the list is empty again once nothing loads and it is closed.
- Downloads that the browser began while the module was away are there once the extension has found it, up to half a minute later. Those that ended meanwhile are not told.

## Trying it

`cargo test -p mantel-downloads --test browser -- --ignored --test-threads=1` drives a silent Chrome for Testing (`MANTEL_TEST_CHROME`) on a desktop that nobody sees, with files from this computer, Chrome's own question included. `cargo run -p mantel-downloads --example downloads-pics` writes made-up items for `mantel --render module out.png items=<file>`. `MANTEL_STEAM` names another folder than that of the real Steam.
