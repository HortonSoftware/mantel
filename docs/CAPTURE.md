# Capture

A module that freezes the screens, lets one choose a part and draw on it, and copies, saves or pins it.

    cargo build -p mantel-capture
    target/debug/mantel-capture --try [--to <folder>] [--light | --dark]

This takes one picture without Core and changes no settings. Saved pictures go to `mantel-capture-try` in the folder for temporary files, and the path is printed. Copy changes the clipboard, as it should, and saves the picture too, so that it is in the library.

| | |
|---|---|
| Choosing | Pull an area, or click for the window under the pointer. Alt: no sticking to edges. Arrow keys: one pixel, with Ctrl ten. C: copy the colour. Enter: take it. |
| Chosen | V C P H L A B E T N X are the tools. Arrow keys move the area or the chosen mark, with Shift they resize the area. Ctrl+Z and Ctrl+Y. Enter or Ctrl+C: copy, Ctrl+S: save, Ctrl+Shift+S: save as, Ctrl+P: pin. |
| Esc, or the right button | One step back, at the end discard. Esc is taken from other programs while a capture is open and the keyboard is not with it. Anything else typed then still goes to the program underneath, until the first click. |
| A pin | Pull it anywhere, wheel for its size, double click or Esc to close. |

## How it is made

- `session.rs` decides everything and knows no window. All places are pixels of the whole desktop, so an area can lie on two screens with different scales.
- `scene.rs` is a screen on the compositor. The dark, the outline and the handles hang on four numbers, so nothing is painted while an area is pulled.
- `front.rs` adds the bars, which are views of the kit on its glass. Everything up to here works without a window, and `examples/pics.rs` makes pictures of it with the real compositor: `cargo run -p mantel-capture --example pics -- <folder>`, or `-- --measure`.
- `easel.rs` lays a saved picture on an empty screen, as if that had been frozen with it. That is the command `draw`. All places count pixels of the picture, also when it is shown smaller, and what is saved is a new picture.
- `overlay.rs` has the windows, `freeze.rs` the pictures of the screens. On HDR screens ordinary colours stay as they are, and what is brighter becomes white.
- All that was drawn is kept until the picture is copied, saved or pinned. If that fails, the capture is there again with the reason. Asked to end, the module writes first what it has begun, for as long as Core allows.
- What is hidden is drawn from a coarse grid of averages, in both styles, and only that reaches the file. The cells grow with the area, so that one letter as high as the area leaves no shape. An area far larger than its letters, or one pulled over only a part of them, says nothing about their size. For something short, such as a code of a few digits, a filled part or a crop is safer: someone who knows the letters could try out what gives the same averages.
- Pictures are PNG files in the data folder of the module. `index.json` beside them is made again from the files if it is lost. `thumbs` has a small JPEG file of each. Others, such as the [library](LIBRARY.md), read them as [the protocol](PROTOCOL.md#files) says.

The panel in the bar has the last picture, to copy, show in its folder, delete, and send to the phone while a [phone](PHONE.md) is there that takes files.

The shortcut is Win+Shift+S, instead of the Snipping Tool, while capture is on. Core takes it from Windows in [a way of its own](CORE.md#winshifts). The person can choose others in the settings; whoever has done so keeps them.
