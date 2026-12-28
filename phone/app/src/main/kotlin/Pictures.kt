package app.mantel.phone

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.mantel.phone.link.SHOTS
import app.mantel.phone.link.Shot

/** The small picture, as soon as there is one. */
@Composable
fun small(m: Model, key: String): ImageBitmap? {
    val g = m.gallery
    var b by remember(key) { mutableStateOf(g.small(key)) }
    DisposableEffect(key, g.round, m.here) {
        val then = { i: ImageBitmap -> b = i }
        if (b == null) g.wish(key, then)
        onDispose { g.unwish(key, then) }
    }
    return b
}
fun called(s: Shot, now: Long) = "${if (s.video) "Recording" else "Picture"}, ${day(s.time, now)}, ${clock(s.time)}" + (s.seconds?.let { ", ${spoken((it * 1000).toLong())}" } ?: "")

@Composable
fun Small(m: Model, s: Shot, modifier: Modifier, choosing: Boolean, chosen: Boolean = false, held: (() -> Unit)? = null, act: () -> Unit) {
    val c = colours
    val b = small(m, s.key)
    val inset by animateDpAsState(if (chosen) 8.dp else 0.dp, Springs.follow(), label = "chosen")
    val back by animateColorAsState(if (chosen) c.accent.copy(.28f) else Color.Transparent, label = "chosen")
    val shape = RoundedCornerShape(18.dp)
    val feel = LocalHapticFeedback.current
    Box(
        modifier.aspectRatio(1.6f).clip(shape).background(back)
            .combinedClickable(onLongClickLabel = if (held != null) "Select" else null, onLongClick = held?.let { { feel.performHapticFeedback(HapticFeedbackType.LongPress); it() } }, onClick = act)
            .semantics(mergeDescendants = true) { contentDescription = called(s, m.host.now()); if (choosing) selected = chosen },
    ) {
        Box(Modifier.fillMaxSize().padding(inset).clip(RoundedCornerShape(if (chosen) 12.dp else 18.dp)).background(c.card).border(1.dp, c.rim, RoundedCornerShape(if (chosen) 12.dp else 18.dp))) {
            if (b != null) Image(b, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else Icon(if (s.video) Icons.Play else Icons.Picture, Modifier.align(Alignment.Center), color = c.faint)
            if (s.video) Row(
                Modifier.align(Alignment.BottomStart).padding(7.dp).clip(CircleShape).background(Color(0xB3101014)).padding(start = 6.dp, end = 9.dp, top = 3.dp, bottom = 3.dp),
                Arrangement.spacedBy(3.dp), Alignment.CenterVertically,
            ) {
                Icon(Icons.Play, size = 13.dp, color = Color.White)
                Words(s.seconds?.let { span((it * 1000).toLong()) } ?: "Clip", Type.label.copy(fontSize = Type.caption.fontSize * .88f, lineHeight = Type.caption.fontSize * 1.1f), color = Color.White)
            }
        }
        if (choosing) Box(
            Modifier.align(Alignment.TopEnd).padding(6.dp).size(26.dp).clip(CircleShape).background(if (chosen) c.accent else Color(0x66101014)).border(1.5.dp, if (chosen) c.accent else Color.White.copy(.85f), CircleShape),
            Alignment.Center,
        ) { if (chosen) Icon(Icons.Check, size = 17.dp, color = c.onAccent) }
    }
}

/** All pictures and recordings of the PC, by day. `back`: on a small screen it is a page of its own. */
@Composable
fun Pictures(m: Model, back: Boolean, below: Dp) {
    val g = m.gallery
    val c = colours
    val choosing = g.chosen.isNotEmpty()
    BackHandler(choosing) { g.chosen = emptySet() }
    val picked = g.picked
    // Nothing is selected any more, so there is nothing to ask either.
    LaunchedEffect(choosing) { if (!choosing && m.asks == Asks.Delete) m.asks = null }
    if (m.asks == Asks.Delete && choosing) Ask(
        if (picked.size == 1) "Delete this from the PC?" else "Delete ${picked.size} from the PC?", null, "Delete", true, { m.asks = null },
    ) { m.asks = null; m.remove(picked); g.chosen = emptySet() }
    Column(Modifier.fillMaxSize()) {
        if (choosing) Top("${g.chosen.size} selected", "Select nothing", Icons.Close, { g.chosen = emptySet() }) {
            Sign(Icons.Save, "Save to phone", on = m.here) { m.save(picked); g.chosen = emptySet() }
            Sign(Icons.Share, "Share", on = m.here) { m.share(picked); g.chosen = emptySet() }
            Sign(Icons.Delete, "Delete", on = m.here) { m.asks = Asks.Delete }
        } else Top("Pictures and clips", if (back) "Back" else null, onBack = { m.page = Page.Home })
        // Beside the buttons it is there already.
        if (back) AnimatedVisibility(m.going.isNotEmpty(), Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp)) { Going(m) }
        if (g.files.isEmpty()) {
            val (title, text) = when {
                !m.here -> "The pictures are on ${m.link.pin}" to "They are here when it is back."
                SHOTS !in m.can -> "No pictures from this PC" to "Capture is switched off there, or Mantel is too old."
                g.trouble != null -> g.trouble.orEmpty() to null
                g.known -> "No pictures yet" to "What you capture on the PC is here."
                else -> return
            }
            return Empty(Icons.Picture, title, text, Modifier.weight(1f)) { if (g.trouble != null && m.here) Pill("Try again", Modifier.padding(top = 12.dp)) { g.load() } }
        }
        val state = m.grid
        val days = remember(g.files, day(m.host.now(), m.host.now())) { days(g.files, m.host.now()) }
        LaunchedEffect(state, g.files.size, m.here) {
            snapshotFlow { state.layoutInfo.run { (visibleItemsInfo.lastOrNull()?.index ?: 0) >= totalItemsCount - 24 } to state.isScrollInProgress }.collect { (end, moves) -> if (end) g.older(moves) }
        }
        LazyVerticalGrid(
            GridCells.Adaptive(150.dp), Modifier.weight(1f).soft({ state.canScrollBackward }, { state.canScrollForward }), state,
            PaddingValues(start = 16.dp, end = 16.dp, bottom = below + 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            for (d in days) {
                item("day ${d.title}", { GridItemSpan(maxLineSpan) }, "day") { Heading(d.title, Modifier.animateItem()) }
                items(d.files, { it.key }, contentType = { "shot" }) { s ->
                    Small(m, s, Modifier.animateItem(), choosing, s.key in g.chosen, { g.choose(s.key) }) { if (choosing) g.choose(s.key) else m.open = s.key }
                }
            }
            if (!m.here && g.more) item("rest", { GridItemSpan(maxLineSpan) }) { Words("The rest is on ${m.link.pin}", Type.caption, Modifier.fillMaxWidth().padding(20.dp), c.dim, center = true) }
        }
    }
}

/** What has come from the PC and is on this phone. */
@Composable
fun Here(m: Model, below: Dp, back: Boolean) {
    Column(Modifier.fillMaxSize().padding(bottom = below + 8.dp)) {
        Top("On this phone", if (back) "Back" else null, onBack = { m.page = Page.Home })
        if (m.saved.isEmpty()) return Empty(Icons.Phone, "Nothing yet", "Files that come from the PC are here.", Modifier.weight(1f))
        LazyColumn(Modifier.weight(1f, false).padding(horizontal = 16.dp).glass(colours), contentPadding = PaddingValues(top = 6.dp, bottom = 6.dp)) {
            items(m.saved, { it.uri.toString() }) { SavedLine(m, it) }
        }
    }
}
