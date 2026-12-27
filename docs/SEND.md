# Send Files

A file, several or a folder to somebody else, by a short code such as `7-guitarist-revenge`. The other side needs Mantel or any other
program that speaks [Magic Wormhole](https://magic-wormhole.readthedocs.io), such as `wormhole` or `wormhole-william`.

## Why our own engine

| | |
| --- | --- |
| The Rust crate `magic-wormhole` | EUPL-1.2. It would decide the licence of the module. Nobody working on this read its source. |
| Toru's engine, the Go library `wormhole-william` | MIT and good, but a second program in Go beside the module, or a second language in it. It listens on all addresses, which brings up a question of the firewall. |
| Suzuri | Has nothing that sends files. |
| **Our own** | The protocol is small and written down in public. The difficult part, the encryption, comes from known crates. |

Written from the [protocol documents](https://github.com/magic-wormhole/magic-wormhole-protocols) and, where they are silent or differ
from what programs do, `wormhole-william` (MIT). The documents say that the counter in a piece is little endian; all programs send it
big endian, and so do we. The list of words is the PGP word list.

| Crate | For | Licence |
| --- | --- | --- |
| `spake2` | from the code to a key that nobody can guess | MIT or Apache-2.0; `curve25519-dalek` and `subtle` below it are BSD-3-Clause |
| `crypto_secretbox` | closing and signing (XSalsa20-Poly1305) | MIT or Apache-2.0 |
| `hkdf`, `sha2` | a key for each purpose, and the sum of what was sent | MIT or Apache-2.0 |
| `flate2` | unpacking the zip files of others | MIT or Apache-2.0 |

The web socket is WinHTTP, so certificates and the proxy are those of Windows. Zip files are read and written by about 300 lines of our
own, because the crate for it brings many others and none of the limits below. There is no async runtime: one thread for a transfer, one
that reads the mailbox, and one for each way that is tried.

## What happens

1. The sender asks the **mailbox server** for a number, adds two words and shows the code. The words never leave the two computers.
2. The receiver enters the code. Both exchange one message each (SPAKE2) and have the same strong key, or, with a wrong code, two that do
   not fit. Then the code is used up, and both are told. So there is one guess among 65,536 for each code.
3. The sender tells the name and size. **Nothing is written before the receiver says yes.**
4. Both try all ways to each other at once: straight to the other computer if it listens, and the **relay**. A straight way has 1.5 seconds
   before the relay is taken.
5. The contents go over it, closed and counted piece by piece. The receiver answers with the sum once everything is in its place; only
   then does the sender say that it was sent.

We never listen, not even for the home network, because Windows would ask about the firewall. **Two Mantels therefore always meet
through the relay.** With a program that listens, the straight way is taken.

Neither server sees names, sizes or contents, only that two addresses talk to each other and how much.

## Limits and safety

- **Names** lose folders, control characters, characters that turn the reading direction, `<>:"|?*`, and dots and spaces at the end.
  `CON` becomes `_CON`. More than 200 bytes are cut, but the ending stays.
- **Nothing is overwritten:** the next free name is taken, `harbour (2).jpg`. Windows decides that in one step with the renaming.
- **What is shown before the yes counts.** A zip file that is far longer than the size and number of files announced is refused before
  anybody is asked: more than the bytes, a tenth and 16 MB, and 2 KB for each file.
- **Zip files:** a path that leads out, a password, an unknown packing, a wrong sum, more than 200,000 files, or more than announced, and
  nothing is kept. There is some room, because programs count differently: a tenth and 16 MB for the bytes, a tenth and 16 for the files,
  and 10 folders for each file and 1,000. Links in it are only passed over.
- **Half things** lie as `.mantel-xxxxxxxx.part` in the chosen folder and go away with every kind of end. If the program or the computer
  dies, or another program holds one open for more than a second, `unfinished.txt` in the module's folder says what to remove at the next
  start. What does not go then either, for example because the drive is not connected, stays on the list.
- **A flood of messages** does not fill the memory. More than 4 MB unread, and the line to the mailbox is cut, while the files go on; more
  than 1 MB from the other side in all, and the transfer ends.
- **A full disk** is noticed before the yes is passed on, and the space for the transfer is taken at once. A folder needs it twice for a
  moment, for the zip file and what comes out.
- What was received carries the mark of Windows for files from elsewhere (`Zone.Identifier`), so programs are not started without a
  question.
- **Cancelling** works at any time on both sides. The other side is told through the mailbox: "The other side stopped it."
- **A lost line to the mailbox** is opened again for up to 10 minutes. A lost line in the middle of the contents ends the transfer; it is not
  taken up again.
- While sending, a file that has changed since the start ends the transfer. Links and empty folders are left out.
- Folders are sent as a zip file without compression. So the size is known without writing anything, and nothing of it lies on the disk a
  second time.
- One transfer out and one in at a time. A text is not accepted, only files.
- There is no log. The code and names are in the topic for the bar while they are shown there.

## Settings

| Key | |
| --- | --- |
| `folder` | Empty: Downloads. It has to be a whole path to a folder that is there. |
| `mailbox` | `ws://` or `wss://`. The usual one is `ws://relay.magic-wormhole.io:4000/v1`. Both sides need the same. |
| `relay` | `host:port`. The usual one is `transit.magic-wormhole.io:4001`. |

An empty address means the usual one. The usual servers are run by the project for everybody; whoever sends a lot should run their own.

## Commands

`open`, `send` (answers with the code), `receive` (answers with name and size), `accept`, `refuse`, `cancel`, `copy_code`, `show`, `hide`.
See `crates/send/module.json`.

`send` and `accept` need the word of the person, so no other program can send a file out or let one in by itself. Both need `confirmed`,
except `accept` from the bar, where the person has pressed Save. The window does not go through Core and needs neither.

## Checks

Known vectors for each part of the encryption come from the tests of `python-spake2` and `magic-wormhole` (both MIT). The tests of whole
transfers run against a made-up mailbox and relay on 127.0.0.1 (`crates/send/src/fake.rs`), which can also cut, spoil, repeat and refuse.

On 2026-12-26 it was also tried against `wormhole-william` 1.0.8 with its own mailbox server, all on 127.0.0.1: a file, an empty file and
a folder, in both directions, over the relay and straight, 12 transfers with the same contents at the end; also a no and a wrong code. Its
source was changed only so that it listens on 127.0.0.1. To do it again:

    cargo run -p mantel-send --example by-hand <mailbox> <relay> send <path>...
    cargo run -p mantel-send --example by-hand <mailbox> <relay> receive <code> <folder>

Pictures: `cargo run -p mantel-send --example send-pics`.
