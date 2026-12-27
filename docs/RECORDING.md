# Recording

A module that records a screen, a window or an area with sound, keeps the last seconds on request, and trims.

    cargo build -p mantel-recording
    target/debug/mantel-recording --try [area | window | screen] [--microphone] [--to <folder>]
    target/debug/mantel-recording --trim [--to <folder>]

The first records without Core until Enter is pressed, the second opens the last recording in the folder for trimming. Without `--to` the folder is `mantel-recording-try` in the one for temporary files. In the bar, *Screen* starts at once with the screen of the pointer; *Area* and *Window* are chosen first, on the frozen screens of [Capture](CAPTURE.md).

**`mantel-check` changes every setting of a module.** With the real manifest it therefore turns on instant replay and the microphone, on the real screen. The test in `tests/program.rs` leaves these settings out.

## What is in a file

- H.264 and AAC in an MP4, up to 60 pictures a second. A picture is there only when something has changed, and at least once a second. Very large areas are made smaller to fit the encoder.
- With system sound and microphone there are three tracks: both together, which players take, and each alone for editing. With one of them there is one track.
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

Off by default. It keeps encoded pictures and sound of the main screen in memory, up to a number of seconds and of megabytes, whichever comes first, and needs an encoder on the graphics card. A recording of the same screen with the same sound shares its encoder; any other recording has one of its own. If it is switched off right after a replay was saved, that one is still written.

## The microphone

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
- `live.rs` decides what runs, `store.rs` has the files, `module.rs` the bar and the commands, `app.rs` and `trimmer.rs` the windows.
- `examples/pics.rs` makes pictures of every state without a window. `examples/measure.rs` measures with made-up pictures and sound.

Measured on an RTX 5080 with `--profile fast`, scrolling text and three tracks of sound, without the capturing itself, 10 seconds each:

| | of one core | private memory | on the card | in the file |
|---|---|---|---|---|
| 2560 x 1440, 60 a second | 7.7 % | 178 MB | 61 MB | 16.9 Mbit/s |
| the same, still | 2.2 % | 71 MB | 37 MB | 1.8 Mbit/s |
| 3840 x 2160, 60 a second | 5.8 % | 149 MB | 126 MB | 35.0 Mbit/s |
| the same, still | 2.5 % | 79 MB | 73 MB | 3.5 Mbit/s |
