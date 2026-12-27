# Core

A small program in the background that starts the modules, passes calls and topics between them and the bar, and keeps the settings. How they talk is in [PROTOCOL.md](PROTOCOL.md). The bar starts it if it stands beside the bar, and works without it.

## Command line

`mantel-core` without a word is Core, once per user. With one it asks the Core that runs:

```
mantel-core status
mantel-core busy
mantel-core list
mantel-core call <module>/<command> [json | -] [--confirmed]
mantel-core start|stop <module>
mantel-core quit
```

`busy` names what would be cut off if Core ended now, one line for each `activity` of a module that is not of `low` urgency. The answer of a call goes to standard output, progress and errors beside it. Exit code: 0 done, 1 not done, 2 wrong use, 3 Core does not run. Leaving a call with Ctrl+C does not cancel it.

## Folder

`%LOCALAPPDATA%\Mantel`, or the one in `MANTEL_HOME`. A scratch Core needs `MANTEL_PIPE` as well, or it meets the real one.

| | |
| --- | --- |
| `modules\<id>\module.json` | A module that did not come with Mantel, with its program. The folder is called like the id, so no id is there twice |
| `data\<id>\` | What the module keeps |
| `settings\<id>.json` | Only what differs from the defaults |
| `shortcuts.json` | The keys that the person has chosen |
| `core.json` | Which modules are off, and the version of their data |
| `log\core.log`, `core.old.log` | 256 KB each: names, states and codes, never contents |

The modules of Mantel itself lie beside the program, in `modules`, and are [exchanged together with it](INSTALL.md). They go before one with the same id in the data folder. With `MANTEL_HOME` set, only the data folder counts.

Files are written beside the old one and then put in its place. One that cannot be read is kept as `….broken.json`.

## Modules

- A module that is new in the folder is on. `modules.scan` looks for new ones; nothing watches the folder.
- A failed one is tried again after 1 and 5 seconds. The third failure holds it, unless it ran for a minute in between. Core also holds one with a manifest that cannot be used, or with data from a newer version, whose files it leaves alone until that version is back. `start` gives it another try. The manifest is read again before every start.
- 20 seconds from start to hello, 5 to end after a stop, 3 to end after its connection has. Then Core ends it.
- If `start` or `stop` cannot be written to `core.json`, it is done all the same and answered `failed` with the code `disk`.
- Core listens to a topic of a module only while somebody listens to it at Core.
- A module that changes its topics more than 100 times a second is read more slowly, its answers included.

## Shortcuts

- **Core registers them,** with `RegisterHotKey` on a thread of its own that sleeps until one is pressed. The bar may be missing or start anew, and a module
  would each need a loop for it. Windows gives whoever hears the keys the right to come to the front, and Core passes it on to the module
  (`AllowSetForegroundWindow`) before it calls the command.
- A shortcut is there while its module is on, and is given back when the module stops, so the keys work elsewhere again. Holding the keys down counts once.
- The person's own keys, or none, are kept by Core in `shortcuts.json`, only where they differ from the manifest. They go before all defaults.
- **Not taken, neither from a manifest nor from the person:** keys with Win, which belong to Windows and the bar; a letter or digit without Ctrl or Alt; what Windows keeps for itself, such as Ctrl+Alt+Delete.
  The rule is `Keys::free` in `crates/protocol`. A destructive command cannot have a shortcut, because nobody was asked.
- **Two modules want the same:** whoever has it keeps it, also while it starts again after a crash, until it is off or held. When Core starts, the person's own choice goes first, then the ids in order.
- **Another program has it:** `RegisterHotKey` fails. Core takes nothing away and does not pick other keys. The shortcut is `taken`; the module works without it. Windows does
  not say who has it, so neither do we.
- State is a topic, `core/shortcuts`: for each its keys and `on`, `taken`, `none` or, while its module does not run, `off`. The settings show it beside the shortcut, with a place to choose others. No message comes up.
- A taken one is tried again when its module starts, when the person changes a shortcut, or asks for it in the settings. Nothing tries at intervals. So keys that
  Toru still has are taken until Toru lets go of them and one of these happens.
- The command gets the `input` that the manifest gives the shortcut. If it fails, Core tells the bar (`shortcut.ended`), which says so as for any other command.
- `Core::start` has a keyboard that hears nothing, so no test takes keys from the person. The program has the real one, unless `MANTEL_TEST` is set.

Not tried yet: whether the keys arrive in games that run in full screen, and beside the keyboard hook of the bar.

## Checking a module

```
mantel-check <folder> [--program <exe>] [--call <command>[=<json>]]... [--limit <seconds>]
```

It runs the module with a scripted Core and five of the recorded conversations, and names each fault. It calls no command unasked but a search, so name those that may really be done; a slow one is then also cancelled.

`crates/check/samples/counter` is a module to start from. `crates/check/samples/stumbler` does one thing wrong, named in `fault.txt` beside its manifest:

```
cargo build -p mantel-check
target/debug/mantel-check crates/check/samples/counter --program target/debug/mantel-sample-counter.exe --call "count={\"times\":10}"
```
