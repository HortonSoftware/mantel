# Licences

| Folder | Licence | Why |
| --- | --- | --- |
| `crates/core`, `crates/platform`, `crates/shell` | GPL-3.0-only | From Smooth. Together they are the bar |
| `crates/motion`, `crates/shapes`, `crates/compose` | MIT or Apache-2.0 | From Smooth. Any part may use them |
| `rust-toast`, a dependency of the bar | MIT | The stack of notification cards. Not copied, and not from Smooth |
| Everything new, `mantel-setup` included | Not decided | Separate programs that copy no GPL code |

The bar and the modules are separate programs that talk over a documented local protocol. Nothing outside the bar may depend on `smooth-core`, `smooth-platform` or `smooth-shell`, or copy from them. Our own controls are written afresh, not from the bar's views. The window for files copies nothing either: Glint (MIT) was read for ideas only.

Giving the bar to anyone means offering them its source under the GPL.

This is our reading, not legal advice.
