# Licences

| Folder | Licence | Why |
| --- | --- | --- |
| `crates/core`, `crates/platform`, `crates/shell` | GPL-3.0-only | From Smooth. Together they are the bar |
| `crates/motion`, `crates/shapes`, `crates/compose` | MIT or Apache-2.0 | From Smooth. Any part may use them |
| `rust-toast`, a dependency of the bar | MIT | The stack of notification cards. Not copied, and not from Smooth |
| `webview2-com`, a dependency of the bar | MIT | Shows pages of HTML with the browser of Windows. It brings a small library of Microsoft that is linked in, under a BSD licence of its own |
| `miniz_oxide` with `adler2`, dependencies of the bar | MIT, or Zlib or 0BSD, or Apache-2.0 | Unpacks the texts of the languages, which are packed into the program |
| The symbols of AI services in `crates/shell/src/views/marks.rs` | CC0 | Outlines from Simple Icons |
| `crates/tiling/apps.txt`, in part | MIT | Which windows are better not arranged by themselves, from the list that the users of komorebi keep. Only the list, no code |
| Game detection and sound in `crates/recording` | GPL-3.0-only | [Clippy](https://github.com/santiremedi/clippy) (GPL-3.0-or-later) was read for its use of Windows process loopback, microphone enumeration and game windows. Mantel implements these independently. No code or assets were copied. |
| Jetpack Compose, the other parts of AndroidX and the Kotlin libraries, in the phone app | Apache-2.0 | The screens of the app. What only its tests use (Robolectric, Roborazzi, JUnit) is not in it |
| Everything else: Core, the modules, `mantel-setup`, the phone app, scripts and docs | GPL-3.0-only | One licence for all of Mantel. The text is in [LICENSE](../LICENSE) |

The bar and the modules are separate programs that talk over a documented local protocol. Nothing outside the bar depends on `smooth-core`, `smooth-platform` or `smooth-shell`, so that each part can be changed alone. Our own controls are written afresh, not from the bar's views. The window for files copies nothing either: Glint (MIT) was read for ideas only.

Giving Mantel to anyone means offering them its source under the GPL. A package has the text of it, and with `LICENCES-OF-OTHERS.txt` the licences of the crates in its programs, gathered by `scripts/package.ps1`. A crate that comes without the text of its licence has it in `scripts/licences`, by name and version. A new dependency needs a licence that fits GPL-3.0.

This is our reading, not legal advice.
