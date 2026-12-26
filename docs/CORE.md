# Core

A small program in the background that starts the modules, passes calls and topics between them and the bar, and keeps the settings. How they talk is in [PROTOCOL.md](PROTOCOL.md). The bar is not started by Core and works without it.

## Command line

`mantel-core` without a word is Core, once per user. With one it asks the Core that runs:

```
mantel-core status
mantel-core list
mantel-core call <module>/<command> [json | -] [--confirmed]
mantel-core start|stop <module>
mantel-core quit
```

The answer of a call goes to standard output, progress and errors beside it. Exit code: 0 done, 1 not done, 2 wrong use, 3 Core does not run. Leaving a call with Ctrl+C does not cancel it.

## Folder

`%LOCALAPPDATA%\Mantel`, or the one in `MANTEL_HOME`. A scratch Core needs `MANTEL_PIPE` as well, or it meets the real one.

| | |
| --- | --- |
| `modules\<id>\module.json` | A module, with its program. The folder is called like the id, so no id is there twice |
| `data\<id>\` | What the module keeps |
| `settings\<id>.json` | Only what differs from the defaults |
| `core.json` | Which modules are off, and the version of their data |
| `log\core.log`, `core.old.log` | 256 KB each: names, states and codes, never contents |

Files are written beside the old one and then put in its place. One that cannot be read is kept as `….broken.json`.

## Modules

- A module that is new in the folder is on. `modules.scan` looks for new ones; nothing watches the folder.
- A failed one is tried again after 1 and 5 seconds. The third failure holds it, unless it ran for a minute in between. Core also holds one with a manifest that cannot be used, or with data from a newer version. `start` gives it another try. The manifest is read again before every start.
- 20 seconds from start to hello, 5 to end after a stop, 3 to end after its connection has. Then Core ends it.
- If `start` or `stop` cannot be written to `core.json`, it is done all the same and answered `failed` with the code `disk`.
- Core listens to a topic of a module only while somebody listens to it at Core.
- A module that changes its topics more than 100 times a second is read more slowly, its answers included.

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
