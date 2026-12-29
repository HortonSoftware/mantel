package app.mantel.phone

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.mantel.phone.link.DO
import app.mantel.phone.link.MEDIA
import app.mantel.phone.link.Pc
import app.mantel.phone.link.Playing
import app.mantel.phone.link.SHOTS
import app.mantel.phone.link.Transfer
import kotlinx.coroutines.delay

/** The connection as one small line, and the way to the settings. */
@Composable
fun Status(m: Model, wide: Boolean) {
    val c = colours
    val l = m.link
    Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(start = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).clip(CircleShape).background(if (m.here) c.good else c.faint))
        Words(if (m.here) l.pc.orEmpty() else "${l.pin} is away", Type.strong, Modifier.padding(start = 10.dp).weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, lines = 1)
        if (!wide || m.page != Page.Settings && m.page != Page.Licences) Box {
            Sign(Icons.Settings, if (l.missing.isEmpty()) "Settings" else "Settings, something is still to be allowed", ink = c.dim) { m.page = Page.Settings }
            if (l.missing.isNotEmpty()) Box(Modifier.align(Alignment.TopEnd).padding(top = 12.dp, end = 12.dp).size(8.dp).clip(CircleShape).background(c.warn))
        }
    }
}

/** What is to be had without the pictures: on a small screen the upper part of the home page, on a large one the left side. */
@Composable
fun Controls(m: Model, tall: Boolean = false, wide: Boolean = false) {
    val c = colours
    if (m.link.ringing) Card {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Icon(Icons.Bell, color = c.warn)
            Words("The PC is ringing this phone", Type.strong, Modifier.weight(1f))
            Pill("Stop", strong = true) { m.host.silence() }
        }
    }
    AnimatedVisibility(m.going.isNotEmpty()) { Going(m) }
    if (!m.here) return Away(m, wide || (m.gallery.files.isEmpty() && m.saved.isEmpty()))
    if (m.can.isEmpty()) return Card { Empty(Icons.Monitor, "Update Mantel on ${m.link.pc}", "Then what is playing, its buttons and its pictures are here.") }
    if (MEDIA in m.can) Song(m, tall)
    if (DO in m.can) m.state?.let { Buttons(m, it) }
}

/** That it is away stands above. Here is what somebody can do about it. `alone`: there would be nothing else to see. */
@Composable
private fun Away(m: Model, alone: Boolean) {
    val c = colours
    val lost = m.link.addresses.isEmpty()
    val trouble = m.link.trouble
    if (!lost && trouble == null && !alone) return
    Card(space = 0.dp) {
        Empty(Icons.Monitor, if (lost) "No home network" else "It connects by itself", if (lost) "This phone is not in a home or private network." else "When the PC is on and in reach.") {
            trouble?.let { Words(it, Type.caption, Modifier.padding(top = 8.dp), c.bad, center = true) }
        }
    }
}

@Composable
fun Going(m: Model) {
    val c = colours
    Card(space = 6.dp) {
        val all = m.going
        // Those that move, and how many wait behind them.
        val some = all.filter { it.state == Transfer.State.Going }.ifEmpty { all.takeLast(1) }
        for (t in some) Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(start = 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Icon(if (t.toPc) Icons.ToPc else Icons.ToPhone, size = 22.dp, color = c.accent)
            Column(Modifier.weight(1f), Arrangement.spacedBy(7.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Words(t.name, Type.label, Modifier.weight(1f), lines = 1)
                    if (t.size > 0) Words(if (t.state == Transfer.State.Waiting) size(t.size) else "${size(t.done)} of ${size(t.size)}", Type.caption, color = c.dim, lines = 1)
                }
                Bar(if (t.state == Transfer.State.Waiting) 0f else t.part)
            }
            Sign(Icons.Close, "Stop ${t.name}", glyph = 20.dp, ink = c.dim) { m.stop(t.id) }
        }
        val rest = all.size - some.size
        if (rest > 0) Row(Modifier.padding(start = 46.dp), verticalAlignment = Alignment.CenterVertically) {
            Words("$rest more", Type.caption, Modifier.weight(1f), c.dim)
            Box(Modifier.heightIn(min = 48.dp).press { all.forEach { m.stop(it.id) } }.padding(horizontal = 14.dp), Alignment.Center) { Words("Stop all", Type.label) }
        }
    }
}

/** Where the song is, looked at four times a second while it plays. */
@Composable
private fun position(m: Model, p: Playing): Long {
    var now by remember { mutableLongStateOf(m.host.run()) }
    LaunchedEffect(p) {
        now = m.host.run()
        while (p.playing) { delay(250); now = m.host.run() }
    }
    return p.now(now)
}

/** A colour of the cover that can be seen on the card. */
private fun readable(t: Color, c: Colours): Color {
    var out = t
    repeat(10) {
        val a = out.luminance() + .05f
        val b = c.ground.luminance() + .05f
        if (maxOf(a, b) / minOf(a, b) >= if (c.dark) 7.5f else 4f) return out
        out = lerp(out, if (c.dark) Color.White else Color.Black, .12f)
    }
    return out
}

@Composable
private fun Song(m: Model, tall: Boolean) {
    val c = colours
    val p = m.playing
    val shape = RoundedCornerShape(Round)
    val tint = m.tint?.takeIf { p?.cover == true }
    val back = if (tint != null) Brush.linearGradient(listOf(tint.copy(if (c.dark) .42f else .38f), tint.copy(if (c.dark) .16f else .14f))) else null
    Column(
        Modifier.fillMaxWidth().clip(shape).background(c.card).then(if (back != null) Modifier.background(back) else Modifier).border(1.dp, c.rim, shape).padding(16.dp),
    ) {
        if (p == null) Row(Modifier.fillMaxWidth().padding(bottom = 14.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Cover(m, 56.dp)
            Words("Nothing is playing", Type.strong, color = c.dim)
        } else {
            val color = tint?.let { readable(it, c) } ?: c.accent
            if (tall) Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally) {
                Cover(m, 224.dp)
                Words(p.title, Type.title, Modifier.padding(top = 13.dp), lines = 1)
                Words(p.artist.ifEmpty { p.app }, color = c.dim, lines = 1)
            } else Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                Cover(m, 112.dp)
                Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                    Words(p.app, Type.caption, color = c.dim, lines = 1)
                    Words(p.title, Type.title, lines = 2)
                    if (p.artist.isNotEmpty()) Words(p.artist, color = c.dim, lines = 1)
                }
            }
            // The PC needs a moment, and until then the old place would come back. After a small step it says nothing at all.
            var asked by remember(p) { mutableStateOf<Playing?>(null) }
            val at = position(m, asked ?: p)
            // Where the finger is, for the time below.
            var held by remember(p.id) { mutableFloatStateOf(-1f) }
            if (p.length > 0) {
                val v = at / p.length.toFloat()
                Slide(
                    v, "Position", { "${spoken((it * p.length).toLong())} of ${spoken(p.length)}" }, Modifier.padding(top = 6.dp), p.seek, color = color,
                    moved = { held = it }, done = { held = -1f; asked = p.from((it * p.length).toLong(), m.host.run()); m.press("seek", (it * p.length).toDouble()) },
                )
                // Close to the line: the finger needs the room around it, the eye does not.
                Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp).offset(y = (-10).dp), Arrangement.SpaceBetween) {
                    Words(span(if (held >= 0) (held * p.length).toLong() else (v * p.length).toLong()), Type.caption, color = c.dim)
                    Words(span(p.length), Type.caption, color = c.dim)
                }
            } else Spacer(Modifier.heightIn(min = 14.dp))
            Row(Modifier.fillMaxWidth().padding(bottom = 14.dp), Arrangement.spacedBy(20.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
                Sign(Icons.Previous, "Previous", size = 56.dp, glyph = 28.dp, on = p.prev) { m.press("prev") }
                Sign(if (p.playing) Icons.Pause else Icons.Play, if (p.playing) "Pause" else "Play", size = 64.dp, glyph = 30.dp, fill = c.text, ink = c.ground.copy(1f)) { m.press("toggle") }
                Sign(Icons.Next, "Next", size = 56.dp, glyph = 28.dp, on = p.next) { m.press("next") }
            }
        }
        val v = m.volume
        if (v != null) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Slide(
                if (v.muted) 0f else v.level, "Volume of the PC", { if (v.muted) "Muted" else "${(it * 100).toInt()} percent" }, Modifier.weight(1f), thick = true,
                color = if (v.muted) c.track else c.accent, ink = if (v.muted) c.text else c.onAccent, icon = if (v.muted) Icons.Muted else Icons.Volume,
                moved = { m.turn(it) }, done = { m.turn(it, true) },
            )
            Sign(if (v.muted) Icons.Volume else Icons.Muted, if (v.muted) "Sound on" else "Mute", ink = c.dim) { m.press("mute") }
        }
    }
}

@Composable
private fun Cover(m: Model, size: Dp) {
    val c = colours
    val art = m.art?.takeIf { m.playing?.cover == true }
    Box(Modifier.size(size).clip(RoundedCornerShape(minOf(size / 6, Round))).background(c.track), Alignment.Center) {
        if (art != null) Image(art, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) else Icon(Icons.Note, size = size / 2.6f, color = c.dim)
    }
}

@Composable
private fun Buttons(m: Model, s: Pc) {
    val c = colours
    if (m.asks == Asks.Sleep) Ask("Put ${m.link.pc} to sleep?", "It is away until somebody wakes it.", "Sleep", false, { m.asks = null }) { m.asks = null; m.act("sleep") }
    val all = buildList<@Composable (Modifier) -> Unit> {
        if ("clip" in s.can) add { Tile(Icons.Clip, "Save clip", it, s.clip) { m.act("clip", done = "Clip saved on the PC") } }
        if ("record" in s.can || s.recording) add {
            if (s.recording) {
                var now by remember { mutableLongStateOf(m.host.now()) }
                LaunchedEffect(s.since) { while (true) { now = m.host.now(); delay(500) } }
                val ran = if (s.since > 0) now - s.since else 0
                // The PC does not say how long one has run that is paused.
                Tile(Icons.Stop, if (s.since > 0) span(ran) else "Paused", it, fill = c.bad, ink = c.onBad, label = "Stop recording, ${if (s.since > 0) spoken(ran) else "paused"}") { m.act("stop_record", done = "Recording saved on the PC") }
            } else Tile(Icons.Record, "Record", it) { m.act("record") }
        }
        if ("lock" in s.can) add { Tile(Icons.Lock, "Lock", it) { m.act("lock", done = "Locked") } }
        if ("sleep" in s.can) add { Tile(Icons.Moon, "Sleep", it) { m.asks = Asks.Sleep } }
    }
    // Large letters need more room than a quarter.
    val each = if (LocalDensity.current.fontScale > 1.35f) 2 else 4
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (row in all.chunked(each)) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) { row.forEach { it(Modifier.weight(1f)) } }
    }
    if (s.workspaces.size > 1) {
        val scroll = rememberScrollState()
        Row(Modifier.fillMaxWidth().softSides(scroll).horizontalScroll(scroll), Arrangement.spacedBy(8.dp)) {
            for (w in s.workspaces) Pill(w.name, Modifier.semantics { contentDescription = "Workspace ${w.name}" }) { m.act("workspace", w.id) }
        }
    }
}

@Composable
fun Home(m: Model, below: Dp) {
    Column(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        Status(m, false)
        Scrolling(Modifier.weight(1f), below = below + 16.dp) {
            Controls(m)
            Newest(m)
        }
    }
}

/** The last few. While the PC is away also what has come from it. */
@Composable
private fun Newest(m: Model) {
    val g = m.gallery
    if (g.files.isNotEmpty() || (m.here && SHOTS in m.can)) Column {
        Heading("Pictures and clips", more = "All pictures and clips", act = if (g.files.isNotEmpty()) ({ m.gallery() }) else null)
        if (g.files.isEmpty()) Words(g.trouble ?: if (g.known) "None yet" else "", Type.body, Modifier.padding(horizontal = 6.dp), colours.dim)
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (two in g.files.take(6).chunked(2)) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                two.forEach { s -> Small(m, s, Modifier.weight(1f), choosing = false) { m.open = s.key } }
                if (two.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    }
    if (!m.here && m.saved.isNotEmpty()) Column {
        Heading("On this phone", more = "All files from the PC", act = { m.page = Page.Here })
        Lines { m.saved.take(4).forEach { SavedLine(m, it) } }
    }
}

@Composable
fun SavedLine(m: Model, s: Saved) {
    var small by remember(s.uri) { mutableStateOf<android.graphics.Bitmap?>(null) }
    LaunchedEffect(s.uri) { if (s.picture || s.video) m.host.aside { val b = m.host.small(s); m.host.main { small = b } } }
    val c = colours
    Row(
        Modifier.fillMaxWidth().press("Open ${s.name}", shape = RoundedCornerShape(16.dp)) { m.host.open(s) }.padding(horizontal = 14.dp, vertical = 9.dp).heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(48.dp).clip(RoundedCornerShape(12.dp)).background(c.track), Alignment.Center) {
            val b = small
            if (b != null) Image(remember(b) { b.asImageBitmap() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else Icon(if (s.picture) Icons.Picture else if (s.video) Icons.Play else Icons.File, size = 22.dp, color = c.dim)
        }
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Words(s.name, Type.strong, lines = 1)
            Words("${day(s.time, m.host.now())}, ${clock(s.time)} · ${size(s.size)}", Type.caption, color = c.dim, lines = 1)
        }
    }
}
