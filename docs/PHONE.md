# Phone

The notifications of an Android phone in Mantel. Dismissed on one side, gone on the other. Android 13 or newer.

Built and tried against a made-up phone on one computer. **Not yet tried with a real one**; the test below is for that.

## Set up

**1. Install the app.** `mantel-phone.apk` comes from the build below. Either

- with a cable and USB debugging on: `adb install -r mantel-phone.apk`, or
- copy the file to the phone and open it there. Android asks whether that app may install others, and may warn about an unknown
  developer.

**2. Open Mantel on the phone** and go through the buttons. Each one disappears when it is done.

| Button | For |
| --- | --- |
| *Allow reading notifications* | Everything else depends on it. |
| *Allow the home network* | Android 17 and newer: the PC could not reach the phone otherwise. |
| *Allow working in the background* | Being there while the phone sleeps. |
| *Allow notifications for the test* | Only the test below. |

If Android calls the first one a *restricted setting*: Settings, Apps, Mantel, the three dots at the top, *Allow restricted settings*,
then try again. It does that for apps that were installed from a file.

**3. Pair.** Both have to be in the same home network, or in the same private network such as Tailscale.

1. On the phone: *Pair*. It shows its addresses.
2. On the PC: *Pair* in the Phone panel, and type one of them. One of the private network (`100.…`) also works away from home and does
   not change; it needs that network to be on, on both.
3. Both show six digits. If they are the same, say so on both.

After three minutes, or one try, the phone does not let anybody pair any more until *Pair* is pressed again.

## The test over night

1. Connected, and the four buttons gone? Then press *Test overnight* in the Phone panel.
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
- *Leave out Gmail* in the settings is for those who have the Google module signed in. Mantel does not find that out by itself.

## When something is wrong

| It says | Do this |
| --- | --- |
| *Nobody answers there* | Same network? *Allow the home network* on the phone done? Some guest networks keep devices apart. |
| *Not connected*, and the phone is at home | *Try now*. The PC tries less and less often, at last every 5 minutes. If the phone has got another address in the home network, pair again, or give it a fixed one in the router. |
| *The phone does not know this PC any more* | *Pair again*. |
| *Another device answers at the address of the phone* | The same. Nothing was told to the other device. |
| It ends whenever the phone sleeps | *Allow working in the background*. With Tailscale, its app needs the same: Settings, Apps, Tailscale, Battery, Unrestricted. Some makers have a list of sleeping apps of their own on top. |

## What is kept

- **PC**, in the data folder of the module: `phone.dat` (our key and certificate, the name, addresses and certificate print of the
  phone), protected by Windows for your user, and `record.jsonl`. Notifications are only in memory.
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
- **Nothing asks at intervals.** Windows makes sure every 5 minutes that a silent phone is still there; that wakes neither program.
  The PC tries at once when an address of its own comes or goes.
- **Dismissed while the phone is away**: said again when it is back. That is only in memory, so it is lost when the module ends.
- **To be reachable in its sleep** the app is on Android's list of apps that may work in the background, keeps a visible service (*Ready
  for the PC*, silent), and holds the phone awake for three seconds whenever something is said or heard. What is left
  out does not keep it awake.

## Building the app

With Gradle 9.9, JDK 25 and an Android SDK that has platform 37 and build tools 37.0.0:

```text
gradle -p phone :link:test :app:assembleRelease
```

The file is `phone/app/build/outputs/apk/release/app-release.apk`. It is signed with Android's key for tests in `~/.android`, not in this repo. A
file that was signed with another key does not install over this one; remove the old app first, and pair again.

`gradle -p phone :link:madeUpPhone`, then `cargo test -p mantel-phone --test kotlin -- --ignored`: the PC side against the real code of
the app, without Android.

## Sources

[Listening to notifications](https://developer.android.com/reference/android/service/notification/NotificationListenerService) ·
[sleep](https://developer.android.com/training/monitoring-device-state/doze-standby) ·
[the home network](https://developer.android.com/privacy-and-security/local-network-permission) ·
[visible services](https://developer.android.com/develop/background-work/services/fgs/service-types) ·
[restricted settings](https://support.google.com/android/answer/12623953) ·
[hidden codes](https://developer.android.com/about/versions/15/behavior-changes-all)
