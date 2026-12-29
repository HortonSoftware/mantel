# What phone and PC say to each other, from 0.4.0 on

[PHONE.md](PHONE.md) has the connection itself: the PC calls, TLS 1.3 with a pinned certificate on both sides, one JSON object on each line.
This is what 0.4.0 adds. Everything is new kinds of messages, so older programs on either side go on as before.

## Who can what

`can` in both hellos has these words, and nothing is asked of a side that did not say the word:

| Word | Means |
| --- | --- |
| `media` | what is playing on the PC, and its volume |
| `do` | pressing something on the PC |
| `shots` | the saved pictures and recordings of the PC |
| `files` | files, both ways, over lanes |

Bringing a file to the phone with `fetch` takes both `shots` and `files`. The lane for small pictures needs only `shots`.

## On the line that is there already

`n` is a number that the asking side counts, `id` of a file 24 random hex digits. Times are milliseconds since 1970, lengths milliseconds.

From the phone:

| | |
| --- | --- |
| `{"kind":"watch","media":true,"pc":false}` | What it wants to be told, from now on. Nothing before the first one. `media` while its screen is on, `pc` while the app is open. So a phone that sleeps is not woken for a song. A new connection begins with nothing again, so the phone says it anew. |
| `{"kind":"press","n":1,"what":"toggle"}` | `toggle`, `next`, `prev`, `mute`; `seek` with `"value"` in milliseconds; `volume` with `"value"` from 0 to 1, while a finger moves not more often than about every 60 ms. No answer: the state says it. |
| `{"kind":"cover","id":"9f…"}` | The cover of `playing`. |
| `{"kind":"do","n":2,"what":"clip"}` | `clip` (save the last seconds), `record`, `stop_record`, `lock`, `sleep`, `workspace` with `"id"`. For `sleep` the answer comes first, and the PC sleeps a second later. |
| `{"kind":"shots","n":3,"before":"capture/41","limit":60}` | The newest without `before`, or those that are older than it, also if it has been deleted meanwhile. From 1 to 100, 60 without `limit`. |
| `{"kind":"remove","n":4,"key":"capture/41"}` | Deletes it on the PC. The phone has asked the person. |
| `{"kind":"browse","on":true}` | Opens or closes the lane for small pictures. Said with `true` again, the PC opens a new one in place of the old. |
| `{"kind":"offer","id":"…","name":"harbour.jpg","type":"image/jpeg","size":310442}` | A file for the PC. `size` is missing if nobody knows. The PC calls for it with a lane, or says `no`. |
| `{"kind":"fetch","n":5,"key":"capture/41"}` | The phone wants this one. The PC brings it with a lane, with `"n":5`, or says `did` with `ok` false. |

From the PC:

| | |
| --- | --- |
| `{"kind":"playing","id":"9f…","title":"Harbour","artist":"The Gulls","app":"Player","playing":true,"position":61000,"length":183000,"next":true,"prev":true,"seek":true,"cover":true}` | At every change, and when the place in the song is more than 1.5 seconds from where it should be. `id` is another one for another song or another cover. Without `id` nothing is there to play. |
| `{"kind":"volume","level":0.4,"muted":false}` | |
| `{"kind":"cover","id":"9f…","jpeg":"base64"}` | At most 60,000 bytes before base64, 512 pixels wide or high. |
| `{"kind":"pc","clip":true,"recording":false,"since":0,"workspaces":[{"id":"w1","name":"Work"}],"can":["clip","record","lock","sleep"]}` | At every change. `clip`: there are last seconds to save now. `since`: when the recording began, 0 while it is paused. `can`: the buttons that make sense on this PC now: `clip` as long as the module for recordings is on, `record` while nothing is recorded, `stop_record` while something is, `sleep` if the PC can. `workspace` is never among them, the list says it. |
| `{"kind":"did","n":2,"ok":true}` | To `do`, `remove`, and a `fetch` that fails. With `ok` false a `why`. |
| `{"kind":"shots","n":3,"files":[{"key":"capture/41","kind":"picture","name":"shot","time":1790000000000,"width":1280,"height":720,"bytes":310442,"seconds":83.5}],"more":true}` | Pictures and recordings together, newest first. `kind` is `picture`, anything else is a recording. |
| `{"kind":"fresh"}` | There is another saved picture or recording, or one less. Only while the app watches `pc`. |
| `{"kind":"no","id":"…","why":"full"}` | To an `offer`. |

Both: `{"kind":"withdraw","id":"…"}` stops a file, whoever sends it. For one from the PC the id is that of its lane; one that was asked for with
`fetch` and has no lane yet is refused when the lane comes. Whoever stops a file also hangs up its lane, and the word on the line may come
after that. So a side whose lane breaks without a reason waits half a second for one before it says `failed`.

`why` is one of `away`, `busy`, `failed`, `full` (no room), `gone`, `large`, `off` (that module is switched off), `stopped`. An unknown one counts as `failed`.

- `gone` is also the answer to a `fetch` of a picture whose module is off, and to a workspace that is not there. `remove` and `do` say `off`.
- What the other side does not know how to do ends as `off` without being asked for.
- With the line ends all that was asked and not answered, all that waits and all lanes: `away`. Nothing is begun again by itself.
- An answer that has not come after a minute does not come any more: `failed`.

## Lanes

A lane is one more connection from the PC to the same port of the phone, with the same certificates and the same check. Notifications, replies
and buttons never wait behind a file. The first line is from the PC:

```json
{"kind":"lane","version":1,"life":"of the app, from its hello","for":"give","id":"…","n":5,"name":"harbour.jpg","type":"image/jpeg","size":310442}
```

- The phone takes it only while the line to the same PC is there, `life` is its own, and there are fewer than 5, so 4 with the one for pictures.
  It answers `{"kind":"go"}`, or `{"kind":"no","why":"busy"}` and hangs up.
- The PC tries again after `busy`, a second apart and three times at most. The other reasons are final: `full` and `large` if that is known before
  the first byte, `stopped` for what nobody wants any more, `gone` for an offer that is not there, `failed` for a lane that makes no sense.
- After a refusal the PC also says on the line that it is over, with `no` to an offer and `did` to a `fetch`.
- Somebody who is not paired yet and asks for a lane is hung up on without a word.
- **`give`**: the PC sends a file. After `go` it sends the pieces. `n` only if the phone has asked for it with `fetch`.
- **`take`**: the PC wants the file that was offered with this `id`. After `go` the phone sends the pieces.
- **`pictures`**: stays open. The phone says `{"kind":"thumb","key":"capture/41"}`, the PC `{"kind":"thumb","key":"capture/41","bytes":8123}` and
  then that many bytes of JPEG, at most 512 pixels wide or high and 200,000 bytes. Of one that is wider than 16:9 or higher than wide only the middle. 0 bytes: there is none. In the order of the questions; the
  phone has at most 24 open, and waits 30 seconds for the lane itself.

**Pieces**: four bytes with the length, the highest first, then so many bytes, from 1 to 262,144. Length 0 ends the file, and 32 bytes follow, the
SHA-256 of all of it. Length `0xffffffff`: the sender has given up. The receiver then says `{"kind":"done"}` once the file is in its place, or
`{"kind":"no","why":"full"}`, and both hang up. Hanging up is also how either side stops in the middle.
The receiver may say `no` before all pieces have come. It then reads on for a few seconds at most, so that its word is not lost, and the sender
listens for it while it sends.

- The receiver counts. More than `size`, or a wrong sum, and nothing is kept: `failed`. Fewer with a right sum are a good file, because apps on the
  phone are not always right about the size.
- No file is larger than 20 GB, that is 20,000,000,000 bytes: `large`.
- Nothing half stands under its name: it is written beside it and renamed, and what is left over from a crash goes at the next start.
- Names are for people and never a path: no folders, control characters, characters that turn the reading direction, or names that Windows keeps
  for itself; 200 bytes at most, the ending stays. Nothing is overwritten: `harbour (2).jpg`.
- Once a file is being put in its place it cannot be stopped any more: it is there, whatever becomes of the lane.
- No bytes for 30 seconds: the lane is dead. The one for pictures only while a question is open.
- One file at a time in each direction, the others wait in line, at most 200, and one more is `busy`. The phone says all its offers and wishes at
  once, and the PC, which opens the lanes, keeps the order. Offers within 5 seconds of the last file belong together for the person.

## Where they land

- **On the PC** in the Downloads folder, with the mark that Windows gives to files from elsewhere, and one card for a batch.
- **On the phone** pictures and videos in *Pictures/Mantel* and *Movies/Mantel*, everything else in *Download/Mantel*, and one notice.
- **What the phone has fetched** goes where the person wants it there: to the others, or only into the cache of the app to be looked at or shared.
  Neither side makes a card or a notice of it.

## What needs a person

The phone only does something on the PC because somebody pressed for it on the phone. `sleep` and `remove` are asked about there first. The PC
takes no other commands from the phone than those above; there is no way to run a program, type, move the pointer or read any other file.
