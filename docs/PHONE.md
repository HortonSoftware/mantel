# Phone

The notifications of an Android phone in Mantel: dismissed on one side, gone on the other, and answered from the PC. And the PC on the phone:
what is playing there, its pictures and clips, a few buttons, and files both ways. Android 13 or newer.

What the two say to each other since 0.4.0 is in [PHONE-LINK.md](PHONE-LINK.md).

The code of both sides is tried against each other on one computer, without Android. One real phone has used it since; replies and ringing have
not been tried with it yet, and nothing of 0.4.0 has.

## Set up

**1. Install the app.** Open the [latest release](https://github.com/HortonSoftware/mantel/releases/latest) in the browser of the phone, tap
`mantel-phone.apk` and open it. Android asks whether the browser may install apps, and may warn about an unknown developer. With a cable and
USB debugging on, `adb install -r mantel-phone.apk` does the same.

A new version goes over the old one in the same way, and the pairing stays. An app that you built yourself has another key: remove it first,
and pair again.

**2. Open Mantel on the phone.** It asks for one thing after the other. *Not now* leaves one for later: it is in the settings then, and a
yellow dot at their sign says so.

| Step | For |
| --- | --- |
| *Notifications* | Reading them. Without it the connection does not stay. |
| *Home network* | Android 17 and newer: the PC could not reach the phone otherwise. |
| *Work in the background* | Being there while the phone sleeps. |
| *Notices from Mantel* | Files, what is playing, ringing the phone from the PC, and the test below. |

If Android calls the first one a *restricted setting*: Settings, Apps, Mantel, the three dots at the top, *Allow restricted settings*,
then try again. It does that for apps that were installed from a file.

**3. Pair.** Both have to be in the same home network, or in the same private network such as Tailscale.

1. On the phone: *Pair*, the last step. It shows its addresses.
2. On the PC: *Pair* in the Phone panel, and type one of them. One of the private network (`100.…`) also works away from home and does
   not change; it needs that network to be on, on both.
3. Both show six digits. If they are the same, say so on both.

After three minutes, or one try, the phone does not let anybody pair any more until *Pair* is pressed again.

## Without opening the app

- **Share menu**, *Mantel: to the PC*: files of any kind, up to 200 at once, or a text. A notice has the progress and *Stop*, then *Sent*. If the
  PC is away it says so at once, and nothing is kept for later. *Stop* also works while another app is still handing its files over; one that
  has not done so after 5 minutes is given up.
- **Notification shade**: what is playing on the PC, with its cover, pause, next, previous and the place in the song. It is there while
  something plays and for ten minutes after a pause, while the screen of the phone is on. Swiped away, it comes back with the next song.
  Volume keys, headset and car stay with the phone's own music. *Playing on the PC* in the settings switches it off.
- **Quick settings**: *Save clip*, *Lock PC* and *Copy to the PC*. *Add* in the settings of the app puts them there. Below the name stands why
  one cannot be pressed: *PC is away*, *Nothing to save*, *Switched off*.
- **Files from the PC** make a notice with the picture, *Open* and *Share*. Those that come within 5 seconds of the last one are in the same notice.

## The app

- **Home**: what is playing with its volume, the buttons of the PC (*Sleep* asks first), its workspaces, and the newest pictures and clips. Files
  on their way are on top, with *Stop*. *Record* takes the whole screen, because an area would have to be chosen on the PC. What a module of the
  PC does that is switched off is not there.
- **Pictures and clips**: all of them, by day. A long press selects. *Save to phone*, *Share*, *Delete* (from the PC, asks first). Full screen,
  two fingers or a double tap enlarge a picture; a recording is fetched before it plays.
- Unfolded, on its side and on tablets the pictures are beside the buttons. On a phone that is nearly square when unfolded, each has half, so
  that nothing lies on the hinge. Folding or turning it keeps the place in the pictures, what is selected and a question.
- The volume keys turn the PC while the app is in front, unless the phone itself is playing, ringing or in a call. *Volume keys* in
  the settings switches it off.
- **Away**: it says so. What was loaded can still be looked at, and *On this phone* has the files that came from the PC.
- What is only looked at or shared is kept in the cache of the app, 500 MB at most. What is older than a day goes when the app is opened or
  the next one comes, and all of it goes when the pairing ends.

## Answering

*Reply* at a notification, on its card or in the history, opens a field there, with the last lines of the conversation as far as the
notification has them. Enter sends. The other buttons of a notification, such as *Mark as read*, do what they do on the phone.

- Up to three buttons, the reply first. Left out are those that open something on the phone, want it unlocked, or call somebody.
- **Sent** means that the app on the phone has taken the text. Whether it got to the other person, only that app knows.
- **Not sent**: the text stays in the field, with the reason. If the notification has gone meanwhile, or is about somebody else, the
  text is in one of its own, *Not sent*, with a button to copy all of it.
- A notification that goes while you type stays in the list until the text is deleted or the notification dismissed.
- **Never twice.** If the connection breaks on the way, the PC asks the phone afterwards whether it had the reply, and does not say it
  again. If that cannot be found out within a minute, it says so and leaves it to you.
- A reply only goes to the conversation at which it was begun, also if the notification is about somebody else by then. The other buttons
  only work for the version that was seen.

Other modules and scripts cannot answer, open a link, ring, or fetch what was copied here: that takes a press in the bar.

## Clicking on one

Where the little arrow stands, a click opens something. The first of these that is there:

1. The website it came from, if one of the known browsers of the phone says which that is.
2. The program of the same service, if it is installed here. One that is open comes forward.
3. The website of the service.

- It is the same service, not the same conversation: Android does not tell other apps where a tap would lead.
- Then it is dealt with as after a tap on the phone: dismissed there, unless a tap would have left it. Not if nothing could be opened,
  and not while a reply is begun.
- Without an arrow nothing opens and nothing is dismissed. The history shows all of its text.
- A link in the text has a button of its own with the name of the website. The text comes from strangers, so a click beside it never goes
  there. No button: links that are cut off, are not `http` or `https`, lead into a home network or to a bare number, or hide where they lead,
  and links of a notification that has three buttons of its own already. A name that is too long for its button is cut only between its
  parts, and never within the last two, or there is only a sign; pointing at it shows all of it.
- Which app belongs to what is in `crates/phone/src/places.rs`. Services that are not there open nothing.
- An app before 0.3.0 does not say which website it was, nor what a tap would leave. Everything else works with it.

## Ringing

*Ring* in the Phone panel, while the phone is connected. It rings as loud as its alarm clock, also when it is silent, until somebody
presses *Stop* on either side, for two minutes at most. It ends with the connection, too. If the volume of the alarms is down, or Do not
disturb holds back alarms, it is as quiet as those.

## What was copied

Text only, up to 100,000 characters, and each time only because somebody pressed for it.

- **To the PC**: share a text to *Mantel*; or *Copy to the PC* in the settings of the app or in the quick settings, for what was
  copied last. Android does not let an app read that in the background. A notice says that it has come.
- **To the phone**: *Copy to phone* in the Phone panel.
- What a program has marked as secret stays marked on the other side, and is not shown.

## Files

- **To the PC**: with the share menu of the phone. They land in the Downloads folder, wherever Windows has it, under their own name or the next
  one that is free. Windows asks before it opens a program among them, as with one from the browser.
- **To the phone**: *Send to phone*, while the phone is there: at files in the library, the window for files and the right-click menu, at the last
  picture in the Capture panel, and after a recording. No folders. Pictures are in *Pictures/Mantel* there, videos in *Movies/Mantel*, the rest in
  *Download/Mantel*.
- What takes longer than a moment has a pill on the PC with its progress and *Cancel*. Afterwards there is one card for all that went together, with
  *Show in folder*, and *Open* for a single one. What the phone fetches by itself is only shown there.
- Up to 200 wait in line, one goes at a time each way, 20 GB at most each. If the connection breaks they have to be sent again. Notifications and
  replies never wait behind them.

## The test over night

1. Connected, and no yellow dot at the settings of the app? Then press *Test overnight* in the Phone panel.
2. Lay the phone on the table, screen off and **not charging**. On a charger it hardly ever goes into its deep sleep.
3. Leave the PC on; it must not go to sleep.
4. In the morning, in a terminal, from the folder of Mantel (for a trial with `scripts\try.ps1`, `%LOCALAPPDATA%\MantelTrial`):

   ```text
   modules\phone\mantel-phone.exe record
   ```

   With a number of hours behind it, it goes back that far instead of to the start of the test.

Every 20 minutes for ten hours the phone posts two silent notifications that Mantel does not show. The PC dismisses one, the phone the
other. It looks like this (made up):

```text
Dec 26, 11:00 PM to Dec 27, 8:00 AM

Link
  up 8 h 59 min of 9 h 0 min, broke 1 times
   3:12 AM  back after 48 s

Dismissed on the PC, gone on the phone
  screen off    2 times   usually 0.08 s   slowest 0.11 s
  deep idle    22 times   usually 0.40 s   slowest 2.10 s

Removed on the phone, gone on the PC
  deep idle    24 times   usually 0.30 s   slowest 1.20 s
...
The phone was in light idle for 40 min and in deep idle for 7 h 10 min.
```

- **It works** if both directions have lines with *deep idle*, with times that you would put up with, and few breaks.
- **It says nothing about the deep sleep** if there is no *deep idle*. The phone was moved, charged or used.
- **It does not work** if there are many *without an answer*, or if the link was down for long.

The test sends something every 20 minutes itself. Whether a single dismissal gets through after hours of silence is seen by dismissing
an ordinary one in the morning, on the PC, before touching the phone; `record` has that, too.

With a cable the deep sleep can be had at once: `adb shell dumpsys battery unplug`, screen off, `adb shell dumpsys deviceidle force-idle`.
Afterwards `adb shell dumpsys deviceidle unforce` and `adb shell dumpsys battery reset`.

## What it shows and what it leaves out

- What is there when the PC connects goes into the history, without a card. So does what is silent on the phone or held back by Do not
  disturb.
- Left out: what goes on (a call, music, navigation, a download) and what the phone's own system says.
- Codes for signing in, which Android 15 and newer hide from apps like this, stay hidden.
- One that the phone does not let go of is only hidden on the PC.
- If it has changed since the PC saw it, it is not dismissed, and the new one is shown.
- Of a conversation the last two lines, if they are short. What you write yourself on the phone does not come out as a card.
- *Leave out Gmail* in the settings is for those who have the Google module signed in. Mantel does not find that out by itself.

## When something is wrong

| It says | Do this |
| --- | --- |
| *Nobody answers there* | Same network? *Home network* on the phone allowed? Some guest networks keep devices apart. |
| *Not connected*, and the phone is at home | *Try now*. The PC tries less and less often, at last every 5 minutes. If the phone has got another address in the home network, pair again, or give it a fixed one in the router. |
| *The phone does not know this PC any more* | *Pair again*. |
| *Another device answers at the address of the phone* | The same. Nothing was told to the other device. |
| *Not received* or *Not sent* on the card of a file | The reason stands behind it. Nothing half is left. Send it again. |
| *The app on the phone is too old for that* | Install the new app over it. The pairing stays. |
| *On the phone, Mantel may not post notifications* | Allow *Notices from Mantel* on the phone. |
| It ends whenever the phone sleeps | Allow *Work in the background*. With Tailscale, its app needs the same: Settings, Apps, Tailscale, Battery, Unrestricted. Some makers have a list of sleeping apps of their own on top. |

## What is kept

- **PC**, in the data folder of the module: `phone.dat` (our key and certificate, the name, addresses and certificate print of the
  phone), protected by Windows for your user, and `record.jsonl`. Notifications are only in memory.
- While a file comes in, `unfinished.txt` there has the path of its first half, so that it can be taken away after a crash.
- Replies and copied text are only in memory, on both sides, and never in a log.
- **Phone**: the key in Android's key store, which never gives it out; the name and certificate print of the PC; `record.jsonl`. It
  is left out of backups.
- `record.jsonl` has times, durations and whether the phone was idle. No contents, names of apps, or addresses. A few thousand lines
  at most.

*Forget* on either side ends the pairing on both, if the other one is there. Otherwise do it on both.

## How it works

- **The phone listens** on port 28417 and the PC calls, so Windows never asks about its firewall. The phone hangs up on addresses that
  are neither of a home nor of a private network. Whoever calls has ten seconds to show who it is, and of more than eight that have not
  yet, one has to go: the oldest from the address with the most.
- **TLS 1.3 with a certificate on both sides**, each made on its device. Pairing remembers the other's certificate, and nobody else gets
  past the handshake. The PC uses rustls, the phone the TLS that Android has.
- **The six digits** follow the order of Bluetooth's Numeric Comparison: the phone is bound to a random number before the PC says its own.
  Somebody in between has one chance in a million each time *Pair* is pressed. `crates/phone/src/pair.rs` has the details.
- **What is said** is one JSON object on each line. `crates/phone/samples` has recorded conversations that both sides play in their tests.
- **Old and new go together.** Both say in their first line what they can do beyond the first version, and nothing else is asked of them.
- **Files and small pictures** go over up to four more connections, the lanes, which the PC opens and the phone takes only while the line to
  the same PC is there. They end with it, and after 30 seconds without a byte. Whatever was asked and not answered by then has failed: *away*.
  Nothing of it is begun again by itself.
- **At most once**: the PC gives each reply a random name. The phone notes it before it presses anything, and never presses twice for one
  name. After a break the PC only asks about the name. An app that has started anew meanwhile says that it does not know.
- **Nothing asks at intervals.** Windows makes sure every 5 minutes that a silent phone is still there; that wakes neither program.
  The PC tries at once when an address of its own comes or goes.
- **Dismissed while the phone is away**: said again when it is back. That is only in memory, so it is lost when the module ends.
- **To be reachable in its sleep** the app is on Android's list of apps that may work in the background, keeps a visible service (*Ready
  for the PC*, silent), and holds the phone awake for three seconds whenever something is said or heard, and as long as a file is going.
  What is left out does not keep it awake.

### The PC as the phone sees it

- **Only while the phone looks** does the module listen: to the players and the volume, and to the topics of the other modules. Without that there
  is no thread for it.
- **Sleep**: while a file is on its way the PC does not fall asleep by itself. Its screen may, and *Sleep* still works.
- **Is the phone still there?** That is asked when a lane breaks, too. If no answer comes within 8 seconds, the line is closed.
- **Files that come within 5 seconds** of the last one belong to it: one pill, and one card, which comes out again when all are there.
- **What can be pressed** is what the modules show in the bar at that time, see `src/pc.rs`. There is no way to run anything else.
- **Pictures and recordings** come from `files.list` of the two modules, merged by time. Only what these list can be seen, fetched or
  deleted, and nothing by its path.
- **Other modules** see in the topic `phone/ready` whether files can be sent, `{"files":true}`, and send them with `send_file` and
  `{"paths":["C:\\…"]}`. It answers when they stand in line. Allowed are the bar, Core, and the modules library, capture, recording, menu and
  files. For them `crates/protocol/src/phone.rs` does both. Capture and recording send only when the person has pressed for it, not when a script
  calls them.
- `crates/phone/samples/shown.json` is what recording and workspaces show in the bar. Their tests and ours read the same file, so a change there
  that would hide a button on the phone is noticed.
- `src/play.rs` and `src/power.rs` are the only places that reach the players, the volume, the lock and the sleep of the PC. With `MANTEL_TEST`
  the program has made-up ones instead, and its own clipboard and Downloads folder.

## Building the app

With Gradle 9.9, JDK 25 and an Android SDK that has platform 37 and build tools 37.0.0:

```text
gradle -p phone :link:test :app:assembleRelease
```

### The parts of the app

| File in `phone/app/src/main/kotlin` | |
| --- | --- |
| `Mantel.kt`, `Listener.kt`, `Buttons.kt`, `Key.kt` | What is there without a screen. `Mantel.remote` is all that the app knows of the PC; the code behind it is in `phone/link`. |
| `Playback.kt`, `Notes.kt`, `Give.kt` | What is playing, notices about files, share menu and tiles. |
| `Keep.kt` | Where files from the PC go, and those that are only looked at. |
| `Rules.kt` | What can be thought through without Android. |
| `Model.kt`, `Screen.kt` | What the screens show, and what they need from Android. |
| `App.kt`, `Home.kt`, `Pictures.kt`, `Viewer.kt`, `Setup.kt` | The screens. |
| `Theme.kt`, `Kit.kt`, `Icons.kt` | Colours, controls and signs, after `crates/kit`. |

The session of what is playing is never made active. Android gives the volume keys, the headset and the car only to active ones, and the notice
works by the token of the session. It never asks for the sound of the phone.

The screens are Jetpack Compose. R8 takes out what is not used of it.

`gradle -p phone :app:testDebugUnitTest --tests app.mantel.phone.Looks` draws all screens with made-up data into `phone/app/build/shots`,
without a phone. `--tests app.mantel.phone.Thought` tests the rest.

The file is `phone/app/build/outputs/apk/release/app-release.apk`. It is signed with Android's key for tests in `~/.android`, not in this repo. A
file that was signed with another key does not install over this one; remove the old app first, and pair again.

### The app of a release

`scripts/phone-release.ps1` builds it, signs it with our own key and puts `mantel-phone.apk` into `dist/release`; `scripts/publish.ps1` does that
by itself. `phone/key.txt` has the fingerprint of the key, and nothing else is published.

The key is made once, by `scripts/phone-key.ps1`: `phone.p12` in `%USERPROFILE%\.mantel-keys`, and beside it `phone.txt` with its password, which
only that user on that computer can read. Keep a copy of both elsewhere. Without the key there are no more updates: everybody would have to
remove the app and pair again. On another computer, put `phone.p12` there and write the password anew:

```powershell
Read-Host -AsSecureString | ConvertFrom-SecureString | Set-Content "$env:USERPROFILE\.mantel-keys\phone.txt"
```

Raise `versionCode` and `versionName` in `phone/app/build.gradle.kts` whenever the app has changed.

`gradle -p phone :link:madeUpPhone`, then `cargo test -p mantel-phone --test kotlin -- --ignored`: the PC side against the real code of
the app, without Android. What else the made-up phone can be told, such as sending a file, is in `phone/link/src/test/kotlin/MadeUp.kt`.

## Sources

[Listening to notifications](https://developer.android.com/reference/android/service/notification/NotificationListenerService) ·
[sleep](https://developer.android.com/training/monitoring-device-state/doze-standby) ·
[the home network](https://developer.android.com/privacy-and-security/local-network-permission) ·
[visible services](https://developer.android.com/develop/background-work/services/fgs/service-types) ·
[restricted settings](https://support.google.com/android/answer/12623953) ·
[replies](https://developer.android.com/reference/android/app/RemoteInput) ·
[the clipboard](https://developer.android.com/develop/ui/views/touch-and-input/copy-paste) ·
[the website in a tag of Chrome](https://chromium.googlesource.com/chromium/src/+/main/chrome/browser/notifications/) ·
[media sessions](https://developer.android.com/reference/android/media/session/MediaSession) ·
[files for everybody](https://developer.android.com/training/data-storage/shared/media) ·
[hidden codes](https://developer.android.com/about/versions/15/behavior-changes-all)
