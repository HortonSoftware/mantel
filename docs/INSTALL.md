# Installing, taking over, going back

`mantel-setup.exe` (`crates/setup`) does all of it, for the current user and without an administrator. It is a program of its own because it has to work when the bar does not. Without words it opens a window; `mantel-setup --help` lists what it can do from a console.

| | |
| --- | --- |
| `%LOCALAPPDATA%\Programs\Mantel` | The package: bar, Core, `modules`, `tools`, `package.json`. Exchanged only as a whole |
| `%LOCALAPPDATA%\Programs\Mantel Setup` | `mantel-setup.exe` again, its notes and `setup.log`. Stays when the package is exchanged or broken |
| `%LOCALAPPDATA%\Mantel` | Settings, lists, pictures, recordings. An update does not touch it |

## The first time

1. `powershell -ExecutionPolicy Bypass -File scripts\package.ps1`
2. Start `dist\Mantel\mantel-setup.exe` and press **Install**. If Smooth runs, nothing else changes yet: Mantel waits.
3. **Take over**, with a switch each for Smooth and Toru. Toru can stay, for its whiteboards and video projects; its shortcuts then stay with it as well.

*Mantel Setup* in the Start menu opens the window again.

**Taking over** quits them in their own way, switches off their autostart where Task Manager does it, and writes down how all that was. Nobody is forced: if one does not quit, everything stays as it was, and one that quits too late is started again. The bar copies the settings, to-dos and events of Smooth if it has none of its own (`mantel.exe --adopt`), key by key, and never says what is in them. Its shelf and its screen time stay behind. Pictures, clips and shortcuts of Toru come with `import-toru.ps1`, from the folders that Toru's settings name; its recordings stay with it, because they are in pieces that only Toru plays. What came and what did not is said at the end. The order is: Toru, its pictures, Smooth, Mantel, and only when Mantel has come up and stayed up, the autostart of all three.

## Going back

**Go back** in the window, or `mantel-setup back`. Mantel is closed, the taskbar of Windows is there, the switches in Task Manager are as they were, and whoever ran runs again. It needs nothing from the bar, so it also works when Mantel is broken, and after any number of updates. What could not be given back stays in the note, and is tried again at the next sign-in or with the same button. Pictures that were copied stay in both places.

If not even that starts: *Task Manager > Startup apps*, switch Smooth and Toru on and Mantel off, sign out and in.

Smooth and Toru can be uninstalled once Mantel has their place. Setup notices it at its next start, forgets them and clears what would still start them; there is then nobody to go back to, and Mantel stays the bar.

**Removing** (Windows settings, or the window) goes back first. Settings and lists, and pictures and recordings, stay unless their switch is on.

## Updates

From a folder: start `mantel-setup.exe` in the new package, or `mantel-setup update <folder>`. An older version only with `--older`.

While something is going on that would be cut off, such as a recording, a transfer or an open window of a module, nothing is updated; setup says what it is (`mantel-core busy`). What was fetched is kept for the next try. Toru is not taken over then either. Going back and removing do not wait.

1. The new folder is copied beside the old one and every file is compared with its checksum, while everything runs on.
2. Bar, Core and modules end, all of them. Only then the folders change names, so an old Core never meets a new bar.
3. The new bar has to paint itself, its Core has to answer, and after a few seconds the bar still has to be there and to listen. Otherwise the old folder comes back. Whatever the reason was, the bar says it (`update.json`).

**Data of modules** is not taken back. A module that raised its `data_version` leaves data that the older one cannot read. Core then holds that module and says why; the rest works, nothing is lost, and the newer version finds it again. `--older` names those modules.

**From GitHub.** Once a day the bar lets `mantel-setup look` ask for a newer release, and says it in one line; the menu of the bar and *Settings > About* then offer to install it. The switch is there too. Nothing is installed unasked.

- A release has `mantel.zip`, `mantel.json` (version, size, checksum) and `mantel.json.sig`. A checksum from the same place as the file would not help against somebody who can change both, so the signature decides: ECDSA P-256 by Windows itself, checked against `crates/setup/keys.txt`, which is built into the program. A key that is not there means that nobody is asked and nothing is fetched. An older release is never taken, however well it is signed.
- The plain address of GitHub is tried first. If it has nothing, `gh` fetches the files as whoever is signed in there, which a copy with a private repository needs. Mantel sees and keeps no token.
- A folder has no signature, only checksums: the person chose it.

## Making a release

Built, signed and checked on the computer that has the key, then sent to GitHub. GitHub builds nothing.

1. Once: `scripts\release-key.ps1`. The private half stays in the key store of Windows and cannot be exported. Put the printed line into `crates/setup/keys.txt`. The first version with that line has to be installed from a folder; the ones after it can come from GitHub. And `scripts\phone-key.ps1` for the phone app, see [PHONE.md](PHONE.md#the-app-of-a-release).
2. Raise `version` in `Cargo.toml`, run the [full checks](#the-full-checks), commit, and push `main`.
3. `powershell -ExecutionPolicy Bypass -File scripts\publish.ps1`. Without more it builds and signs the package and the phone app and stops: the four files are in `dist\release`, and nothing has left the computer.
4. The same with `-Publish -NoBuild`. It uploads them as a draft, fetches them again, compares every byte, and only then makes the release visible. That moment every installed Mantel can find it.

`publish.ps1` refuses if `main` is not clean and pushed, if the version was released already, if the package was made from another commit, or if the key is not one that Mantel believes.

A new key: add its line one release before the old one goes.

Then on a PC that should have it at once: `mantel-core.exe busy` in the installed folder says what must not be interrupted. If it says nothing, `mantel-setup.exe update` in `%LOCALAPPDATA%\Programs\Mantel Setup` installs it, and `mantel-core.exe status` should then show every module as on.

### The full checks

Once, on the commit that is released:

```
cargo fmt --all --check
cargo test --workspace --no-run
cargo test --no-fail-fast --workspace --exclude mantel-setup
cargo test --no-fail-fast -p mantel-setup -- --test-threads=4
cargo test -p smooth-platform --test webview -- --ignored --exact a_hostile_page_reaches_nobody
```

- Setup comes alone and with few threads, because its tests start and stop programs and wait for them. `whoever_quits_too_late_is_started_again` has failed on a PC with all cores busy and passed right after. Run it by its name before believing it.
- The last one takes about six minutes and is not part of the others. It opens made-up hostile mails in the browser that shows mails, and nobody may be reached. It rests on switches of Edge that Microsoft does not promise to keep, so it is run for every release. The other tests with a browser are `#[ignore]`d as well: run those of what has changed.
- After a change to types that many crates share, `cargo check --workspace --all-targets --keep-going` first shows all errors at once.

**No program may be in the folder.** Windows does not move a folder that is the current one of any program, and what a program opens inherits it. So setup, the bar, Core, the modules in the package and everything they open start in the folder of the user.

## If something interrupts it

Each change is written down before it begins (`swap.json`, `taken.json`, `remove.json`), and `RunOnce` brings `mantel-setup resume` back at the next sign-in. Every other start of it does the same first. Installing, updating and taking over then go back to how it was; going back and removing go on to their end.

If setup itself is cut off while it exchanges its own copy, the bar puts that back from the package at its next start.

The guard of the bar brings the taskbar back however the bar ends. Setup has its own way to do it, for when even that fails.

`cargo test -p mantel-setup` plays all of it with stand-ins in a scratch folder and a scratch key of the registry: killed and with a full disk at every single step, with a locked file, broken packages, versions that do not come up, and programs that do not quit. `MANTEL_SETUP_ROOT` is that folder. `cargo run -p mantel-setup --example setup-pics -- <folder>` paints the window.
