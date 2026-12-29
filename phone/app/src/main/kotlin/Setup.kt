package app.mantel.phone

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import app.mantel.phone.link.Pairing

private class Step(val icon: ImageVector, val title: String, val text: String)
private fun step(n: Need) = when (n) {
    Need.Listen -> Step(Icons.Bell, "Notifications", "The PC shows them, and you can answer there.")
    Need.Network -> Step(Icons.Network, "Home network", "This is how the PC finds this phone.")
    Need.Background -> Step(Icons.Moon, "Work in the background", "To stay connected while the phone sleeps.")
    Need.Notices -> Step(Icons.Phone, "Notices from Mantel", "For files, for what is playing, and to ring this phone.")
}

/** The first start: one thing after the other, and each can wait. */
@Composable
fun First(m: Model) {
    val l = m.link
    val busy = l.pairing !is Pairing.Off && l.pairing !is Pairing.Failed
    // Whoever has allowed everything was here before.
    val begun = m.begun || busy || l.missing.isEmpty()
    val left = l.missing.filter { it !in m.passed }
    val all = remember(begun) { l.missing.size }
    Column(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).verticalScroll(rememberScrollState()).padding(24.dp),
        Arrangement.Center, Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = 420.dp).fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally) {
            when {
                !begun -> Welcome { m.begun = true }
                !busy && left.isNotEmpty() -> {
                    val n = left.first()
                    val s = step(n)
                    Glyph(s.icon)
                    Words(s.title, Type.display, Modifier.semantics { heading() }, center = true)
                    Words(s.text, color = colours.dim, center = true)
                    Spacer(Modifier.height(22.dp))
                    Pill("Allow", Modifier.fillMaxWidth(), strong = true) { m.host.allow(n) }
                    Pill("Not now", Modifier.fillMaxWidth()) { m.passed += n }
                }
                else -> Pair(m)
            }
            if (begun && all > 0) Dots(all + 1, if (busy || left.isEmpty()) all else all - left.size)
        }
    }
}
@Composable
private fun Glyph(icon: ImageVector, size: Dp = 44.dp) = Box(Modifier.padding(bottom = 14.dp).size(104.dp).glass(colours, CircleShape), Alignment.Center) { Icon(icon, size = size, color = colours.accent) }
@Composable
private fun Dots(n: Int, at: Int) = Row(Modifier.padding(top = 26.dp).semantics(mergeDescendants = true) { contentDescription = "Step ${at + 1} of $n" }, Arrangement.spacedBy(8.dp)) {
    repeat(n) { Box(Modifier.size(if (it == at) 22.dp else 7.dp, 7.dp).clip(CircleShape).background(if (it == at) colours.accent else colours.track)) }
}

@Composable
private fun Welcome(go: () -> Unit) {
    Glyph(Icons.Mantel, 60.dp)
    Words("Your PC, at hand", Type.display, Modifier.semantics { heading() }, center = true)
    Lines(Modifier.padding(top = 18.dp, bottom = 12.dp)) {
        Line("What is playing", text = "Pause, skip, louder", icon = Icons.Note)
        Line("Pictures and clips", text = "All that you capture there", icon = Icons.Picture)
        Line("Files and text", text = "Both ways, from the share menu", icon = Icons.ToPc)
        Line("Notifications", text = "Dismissed here, gone there", icon = Icons.Bell)
    }
    Pill("Set up", Modifier.fillMaxWidth(), strong = true, act = go)
}

@Composable
private fun Pair(m: Model) {
    val l = m.link
    val c = colours
    @Composable fun title(text: String) = Words(text, Type.display, Modifier.semantics { heading() }, center = true)
    when (val p = l.pairing) {
        is Pairing.Compare, is Pairing.Said -> {
            val code = if (p is Pairing.Compare) p.code else (p as Pairing.Said).code
            if (code.isEmpty()) {
                title("Waiting for the PC")
                Pill("Cancel", Modifier.padding(top = 22.dp).fillMaxWidth()) { m.host.same(false) }
                return
            }
            title(if (p is Pairing.Compare) "Same code on ${p.name}?" else "Now on the PC")
            Box(Modifier.padding(vertical = 18.dp).fillMaxWidth().glass(c).padding(horizontal = 16.dp, vertical = 30.dp), Alignment.Center) {
                BasicText(
                    code.chunked(3).joinToString(" "), Modifier.semantics { contentDescription = code.toList().joinToString(" ") },
                    Type.display.copy(color = c.text, fontWeight = FontWeight.SemiBold, letterSpacing = 2.sp, textAlign = TextAlign.Center, lineHeight = 1.2.em),
                    maxLines = 1, autoSize = TextAutoSize.StepBased(24.sp, 52.sp),
                )
            }
            if (p is Pairing.Compare) {
                Pill("Same", Modifier.fillMaxWidth(), strong = true) { m.host.same(true) }
                Pill("Not the same", Modifier.fillMaxWidth()) { m.host.same(false) }
            } else Pill("Cancel", Modifier.fillMaxWidth()) { m.host.same(false) }
        }
        Pairing.Waiting -> {
            title("Type this on the PC")
            Words("In the Phone panel of Mantel, at Pair", color = c.dim, center = true)
            Addresses(l.addresses, Modifier.padding(vertical = 18.dp))
            Pill("Cancel", Modifier.fillMaxWidth()) { m.host.same(false) }
        }
        else -> {
            Glyph(Icons.Monitor)
            title("Pair with the PC")
            Words(if (p == Pairing.Failed) "That did not work. Try again." else "Both have to be in the same network.", color = if (p == Pairing.Failed) c.warn else c.dim, center = true)
            l.trouble?.let { Words(it, Type.caption, color = c.bad, center = true) }
            Spacer(Modifier.height(22.dp))
            Pill("Pair", Modifier.fillMaxWidth(), strong = true) { m.host.pair() }
        }
    }
}

@Composable
private fun Addresses(all: List<String>, modifier: Modifier = Modifier) = Column(modifier.fillMaxWidth().glass(colours).padding(horizontal = 16.dp, vertical = 24.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
    if (all.isEmpty()) Words("Not in a home or private network", center = true)
    all.forEach { Words(it, Type.display, center = true) }
}

/** What is set once and then forgotten. */
@Composable
fun Settings(m: Model, below: Dp) {
    val c = colours
    val l = m.link
    if (m.asks == Asks.Forget) Ask("Forget ${l.pin}?", "To connect again, both have to be paired anew.", "Forget", true, { m.asks = null }) { m.asks = null; m.page = Page.Home; m.host.forget() }
    Column(Modifier.fillMaxSize()) {
        Top("Settings", "Back", onBack = { m.page = Page.Home })
        Scrolling(Modifier.weight(1f).padding(horizontal = 16.dp), below = below + 20.dp) {
            if (l.missing.isNotEmpty()) Lines {
                for (n in l.missing) { val s = step(n); Line(s.title, text = s.text, icon = s.icon) { Pill("Allow", strong = true) { m.host.allow(n) } } }
            }
            Lines {
                Line(l.pin.orEmpty(), text = if (m.here) "Connected" else "Not connected", icon = Icons.Monitor) { Pill("Forget") { m.asks = Asks.Forget } }
                l.trouble?.let { Words(it, Type.caption, Modifier.padding(start = 70.dp, end = 16.dp, bottom = 14.dp), c.bad) }
                if (!m.here && l.addresses.isNotEmpty()) Line("This phone", text = l.addresses.joinToString("\n"), icon = Icons.Phone)
            }
            if (m.here || l.ringing) Lines {
                if (l.ringing) Line("Ringing", icon = Icons.Bell) { Pill("Stop", strong = true) { m.host.silence() } }
                if (m.here) Line("Copy to the PC", text = "What was copied last", icon = Icons.Copy) { Pill("Copy") { m.host.copy() } }
            }
            Lines {
                Choice("Playing on the PC", "In the notification shade", l.media, m.host::media)
                Choice("Volume keys", "Turn the PC while this is open", l.keys, m.host::keys)
            }
            Heading("Quick settings")
            Lines {
                Line("Save clip", icon = Icons.Clip) { Pill("Add") { m.host.tile("clip") } }
                Line("Lock PC", icon = Icons.Lock) { Pill("Add") { m.host.tile("lock") } }
                Line("Copy to the PC", icon = Icons.Copy) { Pill("Add") { m.host.tile("copy") } }
            }
            Lines {
                Box(Modifier.press(shape = RoundedCornerShape(Round)) { m.page = Page.Here }) { Line("On this phone", text = "Files from the PC", icon = Icons.Phone) { Icon(Icons.Chevron, size = 20.dp, color = c.dim) } }
            }
            Lines {
                Box(Modifier.press(shape = RoundedCornerShape(Round)) { m.page = Page.Licences }) { Line("Licences", text = "Mantel ${m.host.version}", icon = Icons.File) { Icon(Icons.Chevron, size = 20.dp, color = c.dim) } }
            }
        }
    }
}
@Composable
fun Licences(m: Model, below: Dp) {
    val parts = remember { m.host.licences().split(Regex("\n{2,}")) }
    val s = rememberLazyListState()
    Column(Modifier.fillMaxSize()) {
        Top("Licences", "Back", onBack = { m.page = Page.Settings })
        LazyColumn(Modifier.weight(1f).soft({ s.canScrollBackward }, { s.canScrollForward }), s, PaddingValues(start = 22.dp, end = 22.dp, bottom = below + 20.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            // They were set for a wide sheet: a phone breaks the lines anew.
            items(parts) { Words(it.lines().joinToString(if (it.startsWith("AndroidX")) "\n" else " ") { l -> l.trim() }, Type.caption, color = colours.dim) }
        }
    }
}
@Composable
private fun Choice(title: String, text: String, on: Boolean, set: (Boolean) -> Unit) =
    Line(title, Modifier.clip(RoundedCornerShape(Round)).toggleable(on, role = Role.Switch, onValueChange = set), text) { Switch(on) }
