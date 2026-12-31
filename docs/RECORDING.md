# Recording

A module that records a screen, a window or an area with sound, keeps the last seconds on request, and trims.

    cargo build -p mantel-recording
    target/debug/mantel-recording --try [area | window | screen] [--microphone] [--to <folder>]
    target/debug/mantel-recording --trim [--to <folder>]

The first records without Core until Enter is pressed, the second opens the last recording in the folder for trimming. Without `--to` the folder is `mantel-recording-try` in the one for temporary files. In the bar, *Screen* starts at once with the screen of the pointer; *Area* and *Window* are chosen first, on the frozen screens of [Capture](CAPTURE.md).

When a recording or a clip was saved, the pill says so for a few seconds, with *Trim*, *Show in folder*, and *Send to phone* while a [phone](PHONE.md) is there that takes files.

**`mantel-check` changes every setting of a module.** With the real manifest it therefore turns on instant replay and the microphone, on the real screen. The test in `tests/program.rs` leaves these settings out, and those of background recording.

Quiet checks for the recording changes use made-up pictures and audio. The optional Windows checks initialise the two loopback streams without starting them, list inputs without opening them and send synthetic pictures to the hardware encoder. On a new worktree put `hearth run --` before the first command.

    cargo test -p mantel-recording --lib -- a_game_joining_replay_has_its_own_sound_before_and_after_trimming replay_follows_only_the_game_and_retargets_both_sound_streams replay_rates_reach_capture_and_the_budget_covers_five_minutes microphone_choice_survives_restart_and_never_substitutes_a_missing_input recording_panel_offers_devices_volume_and_replay_rate
    cargo test -p mantel-recording --lib -- --ignored windows_accepts_both_loopback_formats windows_lists_microphones_without_recording hardware_encodes_each_replay_rate_with_its_own_timestamps

## What is in a file

- H.264 and AAC in an MP4. A recording on its own asks for 60 pictures a second. Replay and background recording can go up to 144. A picture is there only when something has changed, and at least once a second. Very large areas are made smaller to fit the encoder.
- With *Sound* on, the first track is *All sound* for players. There are also *System* for the rest of the computer, *Microphone* if enabled, and *Game*. To keep just the game in an editor, use *Game* alone. To leave it out, use *System* and any microphone you want. With *Sound* off only the microphone can be recorded. Earlier files keep their original tracks, also when trimmed.
- The pointer is recorded. HDR screens are brought to ordinary colours as in a capture.
- A window keeps the size it had at the start. If it is resized, it is fitted in with black beside it.

## What happens when something goes wrong

- The file grows in parts of half a second, each complete in itself, and is called `.mp4.part` until it is finished. Every two seconds Windows is told to bring it to the disk. After a crash the module finishes such a file at its next start; about the last second is missing, after a loss of power up to about three.
- With less than 300 MB free it stops and finishes the file. If the disk is full anyway, what is there is finished.
- If the graphics device is lost, sound goes on and the last picture stays until there is a new device. If the new encoder describes its pictures in another way, a second file begins.
- If a screen is unplugged or switched off, the last picture stays, the bar says so, and it is tried again until there is a screen.
- The time in which the computer sleeps is left out, like a pause, and the replay begins anew after it. Whatever keeps the module from running for more than 10 seconds counts as sleep.
- A closed window ends its recording. A sound device that goes away is replaced by silence until there is another one.

## Instant replay

Off by default. Starting a game does not turn it on. Replay follows the game's monitor and otherwise uses the main screen. It needs an encoder on the graphics card. Set *Replay pictures a second* in the Recording panel or settings to 60 (the default), 120 or 144. The display, game and encoder all have to keep up. Changing the rate starts a new buffer.

*Replay memory* in settings limits encoded pictures and sound. *Auto* allows 10 MiB per second plus seven seconds for the preceding key picture and a save in progress. That covers the peak of 75 Mbit/s, four AAC tracks and packet overhead. It sets a ceiling and allocates only as data arrives. One minute allows 670 MiB and five minutes 3070 MiB. Fixed limits from 128 to 4096 MiB include all previous choices. At a smaller limit the oldest pictures go first, even if that shortens a clip.

Background footage supplies the last seconds when its screen and rate match. A different display or rate needs a separate replay in memory. Pausing background recording also pauses replay. A normal recording of the same screen with the same sound can share replay's encoder. If the game moves during a shared recording, the recording stays put and replay starts a new buffer on the other display. Otherwise a move keeps the earlier pictures and fits the next screen into the same frame. A save already requested finishes even if replay is switched off.

### Games and sound

While replay or computer sound needs it, `game.rs` checks the foreground twice a second. It recognises game engine windows, common game installations and some executables, and considers a full-screen game after excluding common browsers, players, overlays and ordinary maximised windows. A visible game already in the background can be found by its engine or installation. Alt+Tab and minimising keep the last game and display. Another game in front takes over. Detection can miss unfamiliar windowed games or mistake a borderless full-screen app for a game.

The *Game* track starts silent so even a replay begun before the game can carry it. With a game, Windows process loopback captures the process and its children on one stream and excludes that tree on the other. Before detection and after the game closes, *System* takes the Windows default output. Detection and switching can take a moment. Windows must support process loopback (build 20348 or later). If either stream cannot open, the panel warns and the default output goes to *System* instead. A virtual mixer may play sound under its own process, so the game track can still be silent or sound may be routed to *System*.

## Background recording

Off by default. The main screen is recorded all the time, and the oldest footage goes when there is more than the hours or the gigabytes that are set, whichever comes first. The hours are those of the footage: pauses and sleep do not count. The sound of the computer goes by the setting for all recordings, the microphone has one of its own. It needs an encoder on the graphics card; if there is none, the bar says so, and it is tried again after 30 seconds and then less and less often, up to every 16 minutes. Nothing leaves the PC.

- **It can always be seen.** The island in the bar has a dot while it is on, and a microphone while that is heard. The panel has *Pause*. A pause lasts until *Resume*, also over a restart; switching the setting off and on ends it too. It is no activity of the bar, so an update does not wait for it.
- **Little room on the disk.** Under 10 GB free the oldest footage goes, but never the last minute. If that is not enough, it stops, the bar says so, and it is tried again every 30 seconds until 11 GB are free. Nothing looks again and again while all is well.
- **Gaps** are where nothing was recorded: a pause, sleep, screens that are off, a crash, a disk that is too slow, other settings, another main screen or another size of it, which is followed within about ten seconds. Footage has places of its own that only go up, so a clock that is put back changes no order.
- **Markers** are put with the command `mark`. New pictures of any module that has the topic `files`, and saved clips, get a mark by themselves. Marks go with their footage.
- **`replay.save`** takes a separate replay if one is running. Otherwise it takes the last seconds from the footage, also when instant replay is off. It goes back over gaps of up to a minute, begins at the key before, and encodes nothing.
- **A clip over a gap** is one video without the gap, like a recording with a pause. **Over a change** of the size, the picture rate or the tracks it is several videos, one for each side.
- **A recording of the same screen** shares the encoder only if the sound is the same and the footage has at least 60 pictures a second and at least the bits that a recording has. For a screen of 3440 x 1440 these are more than 20 Mbit/s, so a recording usually has an encoder of its own.
- **Another folder** begins anew. What is in the old one stays there, and *Delete all footage* means only the folder in use, there also what is just being finished. It has to be on a drive of this PC. One that is copied to a cloud would copy all of the footage.

More than 60 pictures a second work: Windows is asked for twice as many as are wanted. At 3440 x 1440 the encoder of an RTX 5080 did about 150 to 165 a second alone, so 144 leaves little of it for anything else.

*Add marker* has Ctrl+Alt+F10. Ctrl+F12 is not used: Microsoft [reserves F12](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) for debuggers at all times and names no exception for F12 with other keys, and Core refuses it.

### The timeline

*Open timeline* in the panel, or the shortcut of that name, which has no keys until somebody sets them. A large picture of one moment, and below it all footage from left to right, with the time that nothing was recorded only as a small gap.

| | |
|---|---|
| Click or drag, Left and Right, with Shift, `,` and `.` | to a moment; one second, ten seconds, one picture |
| Home, End, Page Up, Page Down | the oldest, the newest, a tenth of what is seen |
| Ctrl with Left and Right, or a click on a sign | to a mark. Marks that lie close share a sign with their number, and a click goes from one to the next |
| Wheel, Up and Down, 0 | larger and smaller, around the pointer or the line; all of it |
| Shift with the wheel, a wheel that turns sideways, the bar | what is seen |
| Space | plays from the line on, and stops |
| I, O, the grips | where a part begins and ends |
| S | saves the part as a clip |
| Delete | deletes all footage, after a question |
| Esc | drops the part, then closes the window |

- **While recording goes on**, new footage comes about every ten seconds. Whoever stands at the newest stays there, and nobody else is moved. What goes at the front leaves the rest where it is on the screen if it is seen larger; if all of it is seen, it is fitted in again. Nothing changes while something is held.
- **A part whose beginning goes** begins later, and says how much is left. If all of it goes, it is dropped.
- **Playing** goes over gaps, and ends with the footage. The sound leads and the pictures follow, at most 60 a second. It begins only when told, and stops when the window is minimised or closed; then the pictures and the graphics device go as well. What is played is recorded again if background recording is on, like all other sound, and so is the window.
- **Pictures** are read by two threads that only do what is wanted last: first the key before the moment, then the moment itself. The graphics card decodes and shrinks them, or the processor if it cannot. The small ones take 48 MB at most.

### On the disk

In the folder *Mantel footage* there are `footage-0000000001.mp4` and so on, each of about ten seconds, beginning with a key, and ending on the edge of a packet of sound where the next one begins. The one that is being written is called `.part`; it is good up to the last half second after a crash, and up to about two and a half after a loss of power. `list.jsonl` says what there is, so that hours of it are there at once, and is made again from the videos if it is missing. `marks.jsonl` has the marks.

A video that cannot be finished, because the disk is full, stays a `.part` until the next start. Two videos never have the same places; if one lies over another all the same, it is deleted at the next start.

Each video says in its head where it belongs, with a checksum. Only files with the right name **and** that head are ever deleted, through the handle by which they were checked. A folder or file that is a link is not followed. Everything else in the folder is left alone.

### For whoever shows it

`Live::shelf()` has the `Footage`, or none. All of these work while it goes on, and from any thread:

| | |
|---|---|
| `Footage::list()` | runs with the gap before each, marks, bytes; `wall` and `at` go between places and the clock |
| `Footage::watch(…)` | says when footage came, went, or was cleared, when marks changed, and when this footage is not in use any more. Called on the thread that did it, so only pass it on |
| `clips::picture(at, wide, start)` | one picture; `Start::Key` is the quick one for looking around |
| `clips::sound(from, to)` | what was heard between two places without a gap, to the sample, so that parts of it fit together |
| `clips::piece(from, to)` | an MP4 in memory up to the next gap, for a player, or `pictures()` and `sound()` one after another; the next one begins at its `to` |
| `Ask::Clip(from, to, …)` | saves a part as a video, which is then in the library |
| `Ask::Fresh(…)` | brings all up to now into the footage, which otherwise comes about every ten seconds |
| `Ask::Mark`, `Footage::unmark`, `Ask::Forget` | puts a mark, takes one away, deletes all |

Places count 90000 in a second. Whoever has a part of it open can read it to the end although it is deleted meanwhile.

## The microphone

Open the Recording panel to choose a connected input. *Windows default* follows changes to the default recording device. A particular input is remembered by endpoint id in `microphone.id` in the module's data folder. Unplugging it leaves silence until it returns or another input is chosen. Reopen the panel to refresh the list. The picker can be used before enabling the microphone.

The panel offers volume presets. For an exact value use *Microphone volume, in %* in settings, from 0 to 200, with 100 unchanged. It affects only the recorded microphone and its contribution to the mix. Boosting a loud input can clip. Changing the device or volume works during capture, including replay and background recording. Background recording keeps its own on/off switch.

While it is heard, the pill and the panel show it. Switching it, or the sound, off in the settings during a recording ends that at once, and its track goes on in silence. A track that was not there at the start cannot be added.

## Where a cut falls

Both ends fall on the edge of a packet of sound. These are 21.3 milliseconds apart, so an end is at most 10.7 milliseconds from where it was put, and sound and pictures keep their distance exactly. The window shows the ends after that.

The end needs no encoding. A video can only begin at a key picture, of which there is one every two seconds, or five on a still screen. If the start is on one, or up to 10.7 milliseconds before it, everything is copied. If not, only the pictures from there to the next key are encoded again. That needs an encoder with the same description as the one that made the file; otherwise all of the part is encoded again. Nothing of what was cut away is in the new file.

## Videos of other programs

An MP4 that lies in the folder is listed when the module starts, and can be played, copied, shown and deleted. Cutting is only for what Mantel recorded.

## How it is made

- `flow.rs` is the engine: one thread with one encoder that feeds a file, the replay, or both. It knows its sources only as traits, so tests run it with made-up pictures, sound and time.
- `grab.rs`, `gpu.rs`, `video.rs` are Windows Graphics Capture, the shader to NV12, and Media Foundation. `sound.rs` is WASAPI, `step.rs` keeps sound in step with the clock of the pictures by stretching it a little, `aac.rs` encodes it.
- `mp4.rs` writes, reads and repairs files; `tape.rs` puts pauses into them; `ring.rs` is the replay; `trim.rs` cuts.
- `footage.rs` keeps the footage of background recording, `reel.rs` writes it, `clips.rs` takes parts out of it.
- `timeline.rs` is the window with it. `span.rs` says where everything lies there, `peek.rs` finds the pictures, `play.rs` plays. None of them knows the program or a real loudspeaker, so tests have all of it.
- `live.rs` decides what runs, `store.rs` has the files, `module.rs` the bar and the commands, `app.rs` and `trimmer.rs` the windows.
- `examples/recording-pics.rs` makes pictures of every state without a window, with `timeline` after the folder only those of the timeline. `examples/measure.rs` measures with made-up pictures and sound.

Earlier measurements, before the separate game track, on an RTX 5080 with `--profile fast`, scrolling text and three tracks of sound, without the capturing itself, 10 seconds each:

| | of one core | private memory | on the card | in the file |
|---|---|---|---|---|
| 2560 x 1440, 60 a second | 7.7 % | 178 MB | 61 MB | 16.9 Mbit/s |
| the same, still | 2.2 % | 71 MB | 37 MB | 1.8 Mbit/s |
| 3840 x 2160, 60 a second | 5.8 % | 149 MB | 126 MB | 35.0 Mbit/s |
| the same, still | 2.5 % | 79 MB | 73 MB | 3.5 Mbit/s |

Background recording of 3440 x 1440 at 20 Mbit/s with the sound of the computer, while the oldest footage goes, `-- background`:

| | of one core | private memory | on the card | to the disk |
|---|---|---|---|---|
| 60 a second | 5.3 % | 183 MB | 79 MB | 2.2 MB a second |
| still | 1.5 % | 61 MB | 47 MB | 0.06 MB a second |
| 144 a second | 7.6 % | 62 MB | 79 MB | 1.9 MB a second |

Eight hours of small made-up packets with ten minutes kept, `-- hours`: 2.5 MB private at the start and 3.8 MB at the end.

Looking at footage of 3440 x 1440 with much movement, `-- looking`:

| | by the card | by the processor |
|---|---|---|
| a small picture for the strip | 45 to 110 ms | 170 to 300 ms |
| a large one, exactly | 90 to 160 ms | 350 to 590 ms |
| playing footage of 60 a second | 56 pictures a second, 11 % of one core | 14 to 32, 170 % |
| playing footage of 144 a second | 56 pictures a second, 14 % of one core | 12 to 20, 160 % |

Playing takes 210 to 330 MB more, most of which is the decoder, and drawing the window about one millisecond a time.
