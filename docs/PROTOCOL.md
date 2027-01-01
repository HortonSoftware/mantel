# Protocol

How Core, the bar and the modules talk. Version **1.3**. `crates/protocol` is the implementation; its tests read the examples here.

## The line

- A named pipe, `\\.\pipe\mantel-<SID of the user>`. Its access list has that user only. `MANTEL_PIPE` names another one, for tests and scratch copies.
- One JSON object per line, UTF-8, ended by `\n`, at most 1,048,576 bytes without the end. Larger data goes as the path of a file, or in [pieces](#pages).
- Every line has a `kind`. Unknown fields are ignored.
- Core listens. The bar, tools and modules connect. After the hellos both sides may say the same things.
- Lines are answered in any order. Calls are told apart by `id`, topics by name.
- Times are milliseconds since 1970, UTC.

Nobody asks at intervals whether Core is there: whoever waits sleeps on the event `Local\<name of the pipe>-up`, which Core sets once it listens.

## Hello

The side that connects speaks first. The other answers with its own hello, or refuses and hangs up. Core waits five seconds for it.

```json
{"kind":"hello","protocol":{"major":1,"minor":0},"name":"Bar","version":"0.6.0","role":"bar"}
{"kind":"hello","protocol":{"major":1,"minor":0},"name":"Capture","version":"1.0.0","role":"module","module":"capture","token":"5f0c…"}
{"kind":"refused","code":"version","message":"Core speaks protocol 1.3 and Bar speaks 2.0. Update Core."}
```

- `role`: `core`, `bar`, `tool` or `module`. Only a module has `module` and `token`.
- Another major version is refused, and the message says which side is older. With different minor versions both use the lower one.
- `code`: `version`, `bad_hello`, `token` (unknown, used, or of another module), `not_wanted`.

## Calls

```json
{"kind":"call","id":7,"to":"capture","command":"shoot","input":{"delay":3}}
{"kind":"call","id":8,"to":"library","command":"delete","input":{"id":12},"confirmed":true,"from":"bar"}
{"kind":"progress","id":7,"share":0.5,"text":"2 seconds"}
{"kind":"cancel","id":7}
{"kind":"result","id":7,"status":"ok","value":{"path":"C:\\Pictures\\shot.png"}}
```

- The caller chooses the `id`; each side counts its own. `to` is a module, or `core`.
- `confirmed`: the person has agreed to this very call. Core denies a destructive command without it.
- `from`: written by Core when it hands a call on (`bar`, `tool` or a module, `core` for a shortcut). What a caller writes there is not believed.
- `progress` is optional, any number of times. Without `share` nobody knows how far it is. Of several that wait, only the last is sent.
- `cancel` is a request. There is always one `result`, and it is `ok` if the work was done already.
- A caller that leaves cancels nothing.

| `status` | Fields | Meaning |
| --- | --- | --- |
| `ok` | `value` | Done |
| `denied` | `message` | Not allowed, nothing was done |
| `failed` | `code`, `message` | Tried, did not work |
| `cancelled` | | Stopped because the caller asked |
| `unavailable` | `message` | Whoever should do it is not there, nothing was done |
| `uncertain` | `message` | The reply was lost. Look before asking again |

`uncertain` is also what a side tells its own code for every open call when the connection ends; a call that never left is `unavailable`.
An answer over the cap arrives as `uncertain` too: it was done, but nobody can see the answer.
Codes that are the same everywhere: `unknown_command`, `bad_input`, `internal`, `too_long`.

## Topics

A topic is an object that says how something is now, not what happened. Its name is `<module>/<event>`.

```json
{"kind":"subscribe","topic":"capture/items"}
{"kind":"snapshot","topic":"capture/items","revision":4,"data":{"rec":{"item":"activity","label":"Recording","parts":[]}}}
{"kind":"change","topic":"capture/items","revision":5,"data":{"rec":null}}
{"kind":"unsubscribe","topic":"capture/items"}
{"kind":"closed","topic":"capture/nothing","code":"unknown_topic","message":"There is no such topic here."}
```

- `subscribe` is answered with a snapshot, also the second time.
- A change is a merge patch (RFC 7396) on the revision before: objects are merged, `null` takes a field away, everything else replaces. So a `null` in an object is the same as no field.
- If a revision is missing, the listener subscribes again and ignores changes until the snapshot. A snapshot always counts, even with a lower revision: the sender may have started anew.
- A listener that does not keep up (32 changes of a topic waiting, or a megabyte of changes) loses them and gets a snapshot when it reads again. Nobody waits for it. With 16 MB of other lines waiting, the connection ends.
- `closed`: `unknown_topic`, or `gone` if there was one. The topics of a module that is off are not closed: they become `{}`.
- With no listener left, a module stops measuring for that topic.

## What is visible

The bar names all items that can be seen now, on any screen, whenever that changes. Core gives each module its part. A module measures only for these. Notices are not among them, as nothing is measured for a notice.

```json
{"kind":"visible","items":[{"module":"capture","item":"rec"}]}
```

## Stop

From Core to a module: tidy up and end the process. After `within_ms` Core ends it. `reason`: `off`, `update`, `shutdown`.

```json
{"kind":"stop","reason":"off","within_ms":5000}
```

## Errors

A line that cannot be used is answered, never quoted, and an error is never answered.

```json
{"kind":"error","id":5,"code":"unknown_kind","message":"Protocol 1.3 has no such kind of message."}
```

- `unknown_kind`, `bad_message`: the conversation goes on. If the line had an `id` of its sender, so has the error, and a call with it has failed.
- `broken_json`, `too_long`: the conversation ends after it, because nobody can say which call or answer was lost.

## Modules

Each is a folder with a `module.json`, which is read without running anything.

```json manifest
{
  "id": "capture",
  "name": "Capture",
  "version": "1.0.0",
  "protocol": { "major": 1, "minor": 1 },
  "program": "capture.exe",
  "data_version": 1,
  "commands": [
    { "name": "shoot", "about": "Takes a picture of the screen.", "input": { "type": "object", "properties": { "delay": { "type": "integer", "minimum": 0, "maximum": 10 } } } },
    { "name": "delete", "about": "Deletes a picture.", "input": { "type": "object", "required": ["id"], "properties": { "id": { "type": "integer" } }, "additionalProperties": false }, "destructive": true },
    { "name": "hide", "about": "Takes a notice away.", "input": { "type": "object", "required": ["id"], "properties": { "id": { "type": "integer" } } } },
    { "name": "find", "about": "Finds pictures by their text.", "sensitive": true, "search": true }
  ],
  "events": [{ "name": "items", "about": "What it shows in the bar." }],
  "settings": [{ "key": "format", "title": "Format", "value": { "enum": ["png", "jpg"] }, "default": "png" }],
  "shortcuts": [{ "id": "shoot", "title": "Take a picture", "command": "shoot", "keys": "Win+Shift+S" }],
  "needs": [{ "what": "screen", "why": "To take pictures of it." }],
  "window": { "command": "shoot", "words": ["camera"] }
}
```

- `id`: 2 to 32 small letters, digits and dashes. Not `core`, `bar`, `tool` or `mantel`.
- `input` and `value` are JSON Schema, of which `type`, `properties`, `required`, `additionalProperties`, `items`, `maxItems`, `enum`, `minimum`, `maximum`, `minLength`, `maxLength`, `default`, `title` and `description` count. Core checks the input before the module sees it.
- `destructive`: needs `confirmed`. `sensitive`: neither input nor answer is ever logged.
- `search`: called with `{"query":"…"}` while the person types in Start, and cancelled when they type on. It answers with `{"results":[…]}`, a list of rows without `"part"`.
- A module that shows something has the event `items`.
- Settings are kept and checked by Core. Secrets are never settings. All settings of a module go out in one line, so one that makes them too long together is refused.
- `words`, optional on the module, a command, a setting and a shortcut: what people also call it, such as `["youtube", "video"]`. Start finds settings and shortcuts by their titles, by these and by `about`. A command is found only if it has some, and then it is called without input.
- `window`, optional: the module has a window that is opened like an app. It then stands among the apps in Start and in the menu of the bar, under its name and with the icon of its `program`, can be pinned, and its windows belong to that icon. `command` opens it, or another one: it takes no input that is required, and is not `destructive`. `words` are what people also call it; an app that is really called so stays above it.
- `main: true` on one setting that is a boolean: the switch without which the module does nothing. While it is off, the bar shows one card about it, once, and Start offers to turn it on.
- `needs` tells the person something. It protects nothing.
- `data_version` goes up when older versions could no longer read the data. Core does not start an older one on newer data.

### Start

Core starts the program in a job object and writes one line to its standard input:

```json launch
{"module":"capture","token":"5f0c…","pipe":"\\\\.\\pipe\\mantel-S-1-5-21-…","data":"C:\\…\\capture"}
```

The current folder is nothing to rely on: `data` and the place of the program say where things are.

The token is good for one hello. This prevents mix-ups; it does not keep out a program of the same user. A module is `on` with its hello, so it gets ready before it connects. If the connection ends, it ends too.

Whatever a module starts is in the job and ends with it. A program opened for the person, such as a browser, is started with `CREATE_BREAKAWAY_FROM_JOB`, or it would close when the module is switched off.

### States

`off` (the process has ended), `starting`, `on`, `updating`, `stopping`, `failed` (Core tries again), `held` (three quick failures; Core waits for `module.on`).

## Core

| Topic | Data |
| --- | --- |
| `core/modules` | `{"capture":{"state":"on","name":"Capture","version":"1.0.0"}}`, with `why` if it failed |
| `core/settings.<module>` | Every setting with its value, defaults included |
| `core/shortcuts` | By module and id: `{"title":"Take a picture","keys":"Win+Shift+S","state":"on"}`. The state is `on`, `off`, `taken` or `none`; `own` if the person chose the keys, `by` for the module of ours that has them |
| `core/look` | How the bar looks, below. `{}` while there is no bar to say it |

| Command | Input |
| --- | --- |
| `module.on`, `module.off` | `{"module":"capture"}` |
| `module.manifest` | `{"module":"capture"}`; answers with the manifest |
| `settings.set` | `{"module":"capture","key":"format","value":"jpg"}`; `null` goes back to the default |
| `shortcut.set` | `{"module":"capture","shortcut":"shoot","keys":"Ctrl+Alt+P"}`. Empty for no keys, `null` for the default. Tries the taken ones again |
| `shortcut.press` | `{"module":"capture","shortcut":"shoot"}`. As if its keys had been pressed. For the bar, when its keyboard hook hears them before Core does. `no_shortcut` if it has no keys now |
| `shortcuts.retry` | Tries the taken ones again |
| `modules.scan` | Looks for modules that came or went, and answers with `core/modules` |
| `look.set` | The data of `core/look`. Only from the bar, when it connects and whenever something is different |
| `quit` | Ends all modules, answers, and then Core ends |

Core itself calls only the bar, and only with `shortcut.ended`: `{"module":"capture","title":"Take a picture","outcome":{...}}`, when keys were pressed and the command
did not go well.

### Look

A module with windows listens to `core/look`, so that they match the bar:

```json look
{ "theme": "dark", "accent": "#4cc2ff", "reduced_motion": false, "transparency": true, "corners": 100 }
```

- `theme`: `light` or `dark`. It is what the bar really shows, also if it follows Windows, and `accent` is the colour as it paints it.
- `corners`: how round corners are, a whole number from 0, which is square, to 100. Without it they are as round as at 100, and a number beyond either end counts as that end.
- With `{}`, or something it cannot read, a module goes by the settings of Windows. Text size and contrast themes always come from there.

## Items

The data of `<module>/items`: every item by its id, 256 KB in all. A module says what there is, never how it looks: there are no colours, sizes, fonts or positions. Items and parts that the bar does not know are passed over.

```json items
{
  "capture": { "item": "island", "label": "Capture", "open": "recent", "parts": [{ "part": "icon", "glyph": "camera" }] },
  "rec": {
    "item": "activity", "label": "Recording", "urgency": "high", "action": { "command": "shoot" },
    "parts": [{ "part": "dot", "role": "active", "label": "Recording" }, { "part": "time", "since": 1790000000000, "role": "number" }],
    "more": [{ "part": "note", "text": "The disk is nearly full.", "role": "warning" }]
  },
  "recent": {
    "item": "panel", "title": "Recent",
    "parts": [
      { "part": "row", "id": "12", "title": "Shot", "detail": "4:00 PM", "icon": { "picture": "C:\\Pictures\\shot.png" }, "parts": [{ "part": "button", "label": "Delete", "role": "danger", "action": { "command": "delete", "input": { "id": 12 } } }] },
      { "part": "progress", "label": "Saving", "level": 0.4 }
    ]
  },
  "tab": { "item": "tab", "title": "Capture", "glyph": "camera", "parts": [{ "part": "text", "text": "Nothing yet", "role": "caption" }] },
  "menu": { "item": "menu_line", "title": "Take a picture", "action": { "command": "shoot" } },
  "shot-12": {
    "item": "notice", "source": "Capture", "title": "Picture saved", "text": "Harbour at dusk", "icon": { "picture": "C:\\Pictures\\shot.png" },
    "time": 1790000000000, "group": "shots", "show": "card",
    "buttons": [{ "label": "Delete", "icon": { "glyph": "trash" }, "role": "danger", "action": { "command": "delete", "input": { "id": 12 } } }],
    "action": { "command": "find", "input": { "query": "harbour" } }, "dismiss": { "command": "hide", "input": { "id": 12 } }
  }
}
```

| `item` | Fields |
| --- | --- |
| `island` | `label`, `parts`, `open` or `action` |
| `activity` (the pill): what goes on now. While there is one that is not `low`, Mantel is not updated | `label`, `parts`, `more` when grown, `urgency`: `low`, `normal`, `high`, `open` or `action` |
| `panel` | `title`, `parts` |
| `tab` | `title`, `glyph` or `picture`, `parts` |
| `menu_line` | `title`, `icon`, `action`, `setup`: `true` if this has to be done before the module can be used. It then has a button in the settings, too |
| `notice` | `source`, `title`, `text`, `icon`, `time`, `group`, `show`: `card`, `history`, `buttons` (up to 3: `label`, `icon`, `role`, `action`, `field`), `action`, `leads`, `dismiss` |

| `part` | Fields |
| --- | --- |
| `text` | `text`, `role`: `title`, `heading`, `body`, `caption`, `number` |
| `time` | `since` or `until`, `role` as for text. The bar counts by itself |
| `icon` | `glyph` (a name) or `picture` (a full path), `label` |
| `ring`, `progress` | `label`, `level`: from 0 to 1, or `{"from":…,"until":…}` to fill by itself. Without it: busy |
| `chart` | `label`, `points` (up to 240, oldest first), `top` |
| `dot` | `label`, `role`: `neutral`, `active`, `good`, `warning`, `bad` |
| `row` | `id`, `title`, `detail`, `text` below that, `aside` (short, such as a time), `strong` (stands out, such as something unread), `icon`, `check`, `edit`, `parts` at its end, `action` |
| `section` | `id`, `title`, `main`, `back`, `parts` |
| `field` | `id`, `label`, `action` |
| `day` | `label`, `day` such as `2026-12-27`, `action` |
| `prose` | `text` (up to 20,000 characters), `links`: `from`, `to`, `link`, and `page` |
| `button` | `label`, `icon`, `role`: `normal`, `primary`, `danger`, `action` or `open` |
| `switch` | `label`, `on`, `action` |
| `choice` | `label`, `options` (`id`, `label`), `chosen`, `action` |
| `note` | `text`, `role` as for a dot |

- `open` is the id of a panel of the same module. `icon` in a row, a button or a menu line is `{"glyph":…}` or `{"picture":…}`.
- `action` is `{"command":…,"input":…}` of the same module. For a switch and a choice the bar adds the new state as `value`.
- The names of glyphs are in `crates/protocol/src/glyph.rs`. One that the bar does not know is a dot.
- Rows and notes only stand in panels, tabs and `more`.
- A `section` is a part of a panel or a tab with a list of its own, up to three of them and none in another. They stand side by side where there is room. `main` is the one the panel is for. `back` is the way to what was in its place before. How far it was scrolled belongs to its `id`.
- `check` in a row is a box to tick, `{"on":…,"action":…}`. `edit` lets its title be written anew: `{"id":…,"label":…,"text":…,"action":…,"parts":[…]}`, with buttons, days, switches and choices as `parts` below the text while it is open. `field` is an empty line to write in, such as for something new. All of these, and `day`, add what was chosen or written as `value`; for a day that was taken away it is empty.
- The places of the links in `prose` are counted in characters, not bytes. They do not overlap, and only websites are opened, as with `leads`.

### Pages

A `prose` can have the same as a page of HTML, such as a mail as its sender made it. `page` is an action that hands it out. A bar that cannot show it, or does not know the field, shows the text.

First the part, then calls and their answers by turns: the page in two pieces, and a picture in it.

```json page
{"part":"prose","text":"Your parcel is on its way","page":{"command":"read_page","input":{"id":"m1"}}}
{"id":"m1","from":0}
{"html":"<table>…","next":614400}
{"id":"m1","from":614400}
{"html":"…</table>"}
{"id":"m1","part":"cid:logo","from":0}
{"type":"image/png","data":"iVBORw0KGgo="}
```

- The input of the action is an object without `part` and `from`. The bar adds them, so the command has to take both.
- `part` is a picture as the page names it. Without it the page is meant.
- `from` is 0, and then the `next` of the answer before. What it counts is up to the module, but it grows with every answer, or the page has failed. Without `next` that was the end.
- An answer is at most 921,600 bytes, measured as JSON. A piece of HTML ends between two characters.
- `type` is `image/png`, `image/jpeg`, `image/gif` or `image/webp`, and `data` is Base64. Both sides check the first bytes of a picture and do not go by its name. There is no SVG.
- The HTML has at most 2 MB in UTF-8 and 60,000 `<`. With more the page fails as a whole, and the text is shown. A picture has at most 8 MB, all of a page together 25 MB, both decoded; one that is over it is left out.
- A page goes over the pipe only: no path, no file.

### Notices

Something that has happened, in the history of notifications. What goes on right now is an `activity`.

- The id of the item stays the same for as long as it is about the same thing, also after a restart.
- `source`, `title`, `time` and `dismiss` have to be there. `group` puts notices of a module together and is not shown.
- `show`: `card` comes out by itself, `history` does not and is the default. `card` is only for what has just happened: everything that a first or late look brings along is `history`.
- A card comes out once for an id and its `time`, and the bar remembers that when it starts anew. A new `time` lets it come out again. The bar may keep cards back: what happened more than ten minutes ago, more than three of a module in half a minute, all but the newest of a `group` that come together, and what Windows has shown already. Those are only in the history, and do not come out later.
- Dismissing calls `dismiss`, and changes nothing by itself: the notice goes when the module takes it out of its items. The bar hides it at once, and shows it again, without a card, if the call ends in anything but `ok`. A click and the buttons do not dismiss, unless the module does so. The command of `dismiss` cannot be `destructive`.
- A button with a `field` asks for a line of text first and adds it to the input of its action as `value`: `{"id":"harbour","label":"Reply to Ola","lines":["Where are you?"]}`. `lines` (up to 10, oldest first) is what was said before; the bar shows it while somebody types. `id` says what the text is for: text that was begun stays with it, also over a new version of the notice, and is never sent for another id. The bar asks once. The text goes when the call ends with `ok`, and otherwise stays there together with the reason.
- `leads` says where a click leads outside of the module, for a notice without an `action`: `{"to":[{"app":"com.example.chat"},{"link":"https://chat.example/"}],"settles":true}`. The bar opens the first that is there. `app` is an installed program: its id under `shell:AppsFolder`, its package, or exactly its name in the Start menu. `link` is `http` or `https` with a plain name on the internet, at most 2000 characters; anything else is passed over. With `settles` the bar calls `dismiss` once it is open, unless the notice says something else by then or an answer is begun. A bar from before `leads` passes over it.
- A click on a notice with neither shows all of its text in the history. One that opens something has a small arrow.
- The module keeps the list, up to 100. Of more, the bar has the newest.

## Days

A module that knows a calendar has the event `days`. The bar shows it in the calendar of its home panel, with that of the others.

```json days
{
  "from": "2026-12-01", "until": "2027-03-01",
  "events": [
    { "id": "a1", "title": "Harbour tour", "start": "2026-12-27T16:00", "end": "2026-12-27T17:00", "calendar": "Trips", "action": { "command": "open_event", "input": { "id": "a1" } } },
    { "id": "a2", "title": "Market", "start": "2026-12-28", "end": "2026-12-29" }
  ],
  "add": { "command": "add_event" }
}
```

- `from` and `until` are the days it knows, `until` not included. For others the bar calls `look_days` with `from` and `until`, which answers in the same form.
- Times are those of the computer. An event of whole days has days as `start` and `end`, and `end` is the day after the last one.
- With `add` new events can be made there: the bar calls it with `title`, `start` and, if there is one, `end`. `delete` in an event takes it away.
- At most 1500 events. They are not in `items`, so they do not count there.

## Files

A module that makes files, such as pictures or videos, owns them and its own list of them. Others, such as the library, read these and keep nothing.

- The event `files`: the newest first, at most 200, with `count` for how many there are in all.
- `files.list` with `{"before":41,"limit":500}` for older ones: those after the file with the id 41. Without `before` from the newest on. `limit` is at most 500. It answers with `files` alone; fewer than asked for means that there are no more. If 41 is not there any more it fails with `gone`.
- `show` (in its folder), `copy` and `delete`, each with `{"id":41}`. `delete` is `destructive`. If the file is not there any more they fail with `gone`.

```json files
{
  "files": [
    { "id": 7, "kind": "video", "path": "C:\\Videos\\Harbour.mp4", "thumb": "C:\\Videos\\thumbs\\Harbour.jpg", "name": "Harbour", "time": 1790000060000, "width": 1920, "height": 1080, "bytes": 48211004, "seconds": 83.5 },
    { "id": 6, "kind": "picture", "path": "C:\\Pictures\\shot.png", "name": "shot", "time": 1790000000000, "width": 1280, "height": 720, "bytes": 310442 }
  ],
  "count": 214
}
```

- `id` is given once and never to another file. `kind`: `picture` or `video`. `thumb`, a small picture, and `seconds`, for videos, may be missing.
- `name` is for people. `time` is when it was made. With the same time, the higher id is the newer one.

## Samples

`crates/protocol/samples/*.jsonl` are recorded conversations, played by `tests/samples.rs`. The first line has `about` and `side`, which side is ours; `room` is how many bytes fit in the pipe. Then one step per line: `they` say (`they_raw`, `they_long`, `they_leave`), `we` answer (`we_after_changes`, `we_leave`), `do` something on our side, or something that our side is told: `outcome`, `changed`, `closed`, `visible`, `ended`, `refused`.
