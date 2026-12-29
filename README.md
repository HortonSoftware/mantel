# Mantel

A new taskbar for Windows 11, and the tools that belong with it: screenshots, screen recording, window arranging, the notifications of your phone and more. One program in one look, written in Rust.

![The bar with its panel open and two notifications](docs/pictures/bar.webp)

## Install

1. Download [mantel.zip](https://github.com/HortonSoftware/mantel/releases/latest/download/mantel.zip) and extract it.
2. Start `mantel-setup.exe` in it and press **Install**. It needs no administrator.

Windows may warn about an unknown publisher, because the programs have no paid certificate. *More info* > *Run anyway* starts it.

Mantel takes the place of the Windows taskbar while it runs. Explorer stays as it is. To get everything back, open *Mantel Setup* in the Start menu and press **Remove**.

Once a day it looks for a new version and offers it. Nothing is installed unasked. *Settings > About* has **Check now**, and the switch to turn this off.

## What is in it

**The bar** has your programs, Start with search, notifications, calendar and to-dos, what is playing, volume for each program, Wi-Fi and Bluetooth, the clipboard, timers and the weather. It stands at any edge, different on each screen if you want, and speaks 40 languages.

Everything else is a module, and each can be switched off in the settings.

| | |
| --- | --- |
| [Capture](docs/CAPTURE.md) | Win+Shift+S: choose a part of the screen, draw on it, copy, save or pin it |
| [Recording](docs/RECORDING.md) | A screen, a window or an area, with sound. Keeps the last seconds, or records in the background with a timeline, if you want |
| [Library](docs/LIBRARY.md) | All your pictures and recordings in one window |
| [Window arranging](docs/TILING.md) | Ctrl+Alt+G: the windows of a screen share it. Drag one to put it beside or below another |
| [Workspaces](docs/WORKSPACES.md) | Keeps which programs are open and where, and brings them back |
| [Mini player](docs/MINIPLAYER.md) | Takes the video of a Chrome or Edge tab into a small window above everything |
| [Downloads](docs/DOWNLOADS.md) | One ring in the bar for what the browser is loading |
| [Phone](docs/PHONE.md) | The notifications of an Android phone, dismissed on one side and gone on the other. Files both ways, and the PC on the phone |
| [Send Files](docs/SEND.md) | To anybody, with a short code. Works with other Magic Wormhole programs |
| [Google](docs/GOOGLE.md) | Calendar, Tasks and Gmail, through a Google project of your own |
| [Discord](docs/DISCORD.md) | The call you are in: who talks, mute, deafen, hang up |
| [Files](docs/FILES.md) | A window for files and folders |
| [Right-click menu](docs/MENU.md) | One clean menu for files and the desktop. Off until you switch it on |
| [Mouse pointers](docs/POINTERS.md) | Six sets, in three colours. Off until you switch them on |
| [Auto clicker](docs/CLICKER.md) | Clicks for you, at the pointer or at places you choose |

Some need a step of yours first: the mini player and downloads an extension in the browser, Google and Discord an application of your own, and the phone an app, `mantel-phone.apk`, which is beside `mantel.zip` in each [release](https://github.com/HortonSoftware/mantel/releases/latest). The pages say how. Discord may refuse it.

| Capture | Timeline of a recording |
| --- | --- |
| ![Drawing on a screenshot](docs/pictures/capture.webp) | ![A recording with its timeline](docs/pictures/timeline.webp) |
| **Files** | **Quick settings** |
| ![The window for files](docs/pictures/files.webp) | <img src="docs/pictures/quick.webp" alt="Quick settings" width="360"> |
| **Workspaces** | **Mouse pointers** |
| <img src="docs/pictures/workspaces.webp" alt="Four workspaces" width="360"> | <img src="docs/pictures/pointers.webp" alt="Six sets of pointers" width="360"> |

The pictures are painted by Mantel itself, with made-up content.

## Build it

With Rust 1.90 or newer and the C++ build tools of Visual Studio:

```
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

`dist\Mantel` then has the same files as the download.

How it is made: [the bar](docs/BAR.md), [Core, which runs the modules](docs/CORE.md), [the protocol between them](docs/PROTOCOL.md), [setup and updates](docs/INSTALL.md), [the plan](docs/PLAN.md).

## Where it comes from

The bar began as [Smooth](https://github.com/fursonek/smooth) 0.6.0 by its contributors, and has what 0.7.1 brought. Its history is kept here, and [this page](docs/SMOOTH.md) says what we took since.

Mantel is free software under the [GPL 3.0](LICENSE). Three small crates for drawing are MIT or Apache-2.0 instead; [Licences](docs/LICENCES.md) has the details.
