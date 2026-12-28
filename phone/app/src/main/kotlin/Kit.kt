package app.mantel.phone

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog

/** The springs of `crates/motion`. Android's "remove animations" lets all of them arrive at once. */
object Springs {
    fun <T> follow() = spring<T>(dampingRatio = .82f, stiffness = 484f)
    fun <T> retreat() = spring<T>(dampingRatio = 1f, stiffness = 361f)
}

@Composable
fun Icon(icon: ImageVector, modifier: Modifier = Modifier, size: Dp = 24.dp, color: Color = LocalContentColor.current) =
    Image(icon, null, modifier.size(size), colorFilter = ColorFilter.tint(color))

@Composable
fun Words(text: String, style: TextStyle = Type.body, modifier: Modifier = Modifier, color: Color = LocalContentColor.current, lines: Int = Int.MAX_VALUE, center: Boolean = false) =
    Text(text, modifier, color, style = style, maxLines = lines, overflow = TextOverflow.Ellipsis, textAlign = if (center) TextAlign.Center else null)

/** Glass, with a thin light edge. */
fun Modifier.glass(c: Colours, shape: Shape = RoundedCornerShape(Round), fill: Color = c.card) = clip(shape).background(fill).border(1.dp, c.rim, shape)

@Composable
fun Card(modifier: Modifier = Modifier, space: Dp = 16.dp, content: @Composable ColumnScope.() -> Unit) =
    Column(modifier.fillMaxWidth().glass(colours).padding(space), content = content)

/** The same for a list of lines, which have their own room at the sides. */
@Composable
fun Lines(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(modifier.fillMaxWidth().glass(colours).padding(vertical = 6.dp), content = content)

/** Gives way a little under the finger. */
@Composable
fun Modifier.press(label: String? = null, on: Boolean = true, role: Role = Role.Button, shape: Shape = CircleShape, act: () -> Unit): Modifier {
    val touch = remember { MutableInteractionSource() }
    val down by touch.collectIsPressedAsState()
    val k by animateFloatAsState(if (down) .955f else 1f, Springs.follow(), label = "press")
    return graphicsLayer { scaleX = k; scaleY = k }.clip(shape).clickable(touch, androidx.compose.material3.ripple(), on, null, role, act)
        .semantics(mergeDescendants = true) { if (label != null) contentDescription = label }
}

/** Only a sign. As large as a finger, whatever it looks like. */
@Composable
fun Sign(icon: ImageVector, label: String, modifier: Modifier = Modifier, size: Dp = 48.dp, glyph: Dp = 24.dp, fill: Color = Color.Transparent, ink: Color = LocalContentColor.current, on: Boolean = true, act: () -> Unit) =
    Box(modifier.size(size).press(label, on, act = act).background(fill), Alignment.Center) { Icon(icon, size = glyph, color = if (on) ink else ink.copy(alpha = ink.alpha * .35f)) }

@Composable
fun Pill(text: String, modifier: Modifier = Modifier, strong: Boolean = false, danger: Boolean = false, icon: ImageVector? = null, on: Boolean = true, act: () -> Unit) {
    val c = colours
    val fill = when { !on -> c.track; danger -> c.bad; strong -> c.accent; else -> c.track }
    val ink = when { !on -> c.faint; danger -> c.onBad; strong -> c.onAccent; else -> c.text }
    Row(
        modifier.heightIn(min = 48.dp).press(on = on, act = act).background(fill).padding(horizontal = 20.dp, vertical = 12.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, size = 20.dp, color = ink)
        Words(text, Type.strong, color = ink, center = true)
    }
}

/** A square button with its name below the sign. */
@Composable
fun Tile(icon: ImageVector, text: String, modifier: Modifier = Modifier, on: Boolean = true, fill: Color? = null, ink: Color? = null, label: String = text, act: () -> Unit) {
    val c = colours
    val shape = RoundedCornerShape(Inner)
    val back by animateColorAsState(fill ?: c.card, Springs.retreat(), label = "tile")
    val color = (ink ?: c.text).let { if (on) it else it.copy(.38f) }
    Column(
        modifier.heightIn(min = 84.dp).press(label, on, shape = shape, act = act).background(back).border(1.dp, c.rim, shape).padding(horizontal = 6.dp, vertical = 14.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Icon(icon, color = color)
        Words(text, Type.label, color = color, lines = 2, center = true)
    }
}

@Composable
fun Heading(text: String, modifier: Modifier = Modifier, more: String? = null, act: (() -> Unit)? = null) {
    val c = colours
    Row(
        modifier.fillMaxWidth().then(if (act != null) Modifier.press(more, shape = RoundedCornerShape(14.dp), act = act) else Modifier).heightIn(min = if (act != null) 48.dp else 40.dp).padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Words(text, Type.strong, Modifier.weight(1f).semantics { heading() })
        if (act != null) Icon(Icons.Chevron, size = 20.dp, color = c.dim)
    }
}

/** The bar on top of a page. */
@Composable
fun Top(title: String, back: String?, icon: ImageVector = Icons.Back, onBack: () -> Unit, more: @Composable RowScope.() -> Unit = {}) = Row(
    Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(start = if (back == null) 22.dp else 6.dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically,
) {
    if (back != null) { Sign(icon, back, act = onBack); Spacer(Modifier.width(4.dp)) }
    Words(title, Type.title, Modifier.weight(1f).semantics { heading() }, lines = 1)
    more()
}

/**
 * Pulled with a finger, from 0 to 1. The thick one is the slider of the bar with its sign inside, the thin one is for songs. `value` is what
 * it is; while a finger is on it, it is where the finger is.
 */
@Composable
fun Slide(value: Float, label: String, said: (Float) -> String, modifier: Modifier = Modifier, on: Boolean = true, thick: Boolean = false, color: Color = colours.accent, icon: ImageVector? = null, ink: Color = colours.onAccent, moved: (Float) -> Unit = {}, done: (Float) -> Unit) {
    val c = colours
    var held by remember { mutableStateOf<Float?>(null) }
    val moving by rememberUpdatedState(moved)
    val ending by rememberUpdatedState(done)
    val at = (held ?: value).coerceIn(0f, 1f)
    val glide by animateFloatAsState(at, if (held != null || !thick) androidx.compose.animation.core.snap() else Springs.retreat(), label = "slide")
    val grown by animateFloatAsState(if (held != null) 1f else 0f, Springs.follow(), label = "held")
    Box(
        modifier.fillMaxWidth().heightIn(min = 48.dp)
            .semantics(mergeDescendants = true) {
                contentDescription = label
                stateDescription = said(at)
                progressBarRangeInfo = ProgressBarRangeInfo(at, 0f..1f)
                if (on) setProgress { ending(it.coerceIn(0f, 1f)); true } else disabled()
            }
            .pointerInput(on, thick) {
                if (!on) return@pointerInput
                val edge = if (thick) 0f else 7.dp.toPx()
                fun part(x: Float) = ((x - edge) / (size.width - 2 * edge)).coerceIn(0f, 1f)
                awaitEachGesture {
                    val down = awaitFirstDown()
                    // A finger that goes up or down wants to scroll the page.
                    val go = awaitHorizontalTouchSlopOrCancellation(down.id) { p, _ -> p.consume() }
                    if (go == null) {
                        // Lifted without going anywhere: that is a tap.
                        if (currentEvent.changes.all { !it.pressed && !it.isConsumed }) ending(part(down.position.x))
                        return@awaitEachGesture
                    }
                    held = part(go.position.x)
                    val end = horizontalDrag(go.id) { p -> p.consume(); part(p.position.x).let { held = it; moving(it) } }
                    val last = held
                    held = null
                    if (end && last != null) ending(last)
                }
            }
            .then(
                if (thick) Modifier.clip(CircleShape).background(c.track).drawBehind {
                    // Never narrower than the sign in it, so that nothing is left of it that is not round.
                    val w = size.height + (size.width - size.height) * glide
                    drawRoundRect(if (on) color else c.track, size = Size(w, size.height), cornerRadius = CornerRadius(size.height / 2))
                } else Modifier.drawBehind {
                    val edge = 7.dp.toPx()
                    val h = (4 + 2 * grown).dp.toPx()
                    val y = (size.height - h) / 2
                    val far = size.width - 2 * edge
                    val r = CornerRadius(h / 2)
                    drawRoundRect(c.track, Offset(edge, y), Size(far, h), r)
                    drawRoundRect(color, Offset(edge, y), Size(far * glide, h), r)
                    if (on) drawCircle(color, (6 + 2 * grown).dp.toPx(), Offset(edge + far * glide, size.height / 2))
                },
            ),
        Alignment.CenterStart,
    ) { if (thick && icon != null) Icon(icon, Modifier.padding(start = 13.dp), 22.dp, if (on) ink else c.faint) }
}

/** How far something is, or only that it goes on. */
@Composable
fun Bar(part: Float?, modifier: Modifier = Modifier) {
    val c = colours
    val k by animateFloatAsState(part ?: 0f, Springs.retreat(), label = "part")
    Box(modifier.fillMaxWidth().heightIn(min = 4.dp).clip(CircleShape).background(c.track).drawBehind {
        drawRoundRect(c.accent, size = Size(if (part == null) size.width * .3f else size.width * k, size.height), cornerRadius = CornerRadius(size.height / 2))
    })
}

@Composable
fun Switch(on: Boolean) {
    val c = colours
    val x by animateFloatAsState(if (on) 1f else 0f, Springs.follow(), label = "switch")
    val back by animateColorAsState(if (on) c.accent else c.track, label = "switch")
    Box(Modifier.size(50.dp, 30.dp).clip(CircleShape).background(back).drawBehind {
        val r = size.height / 2
        drawCircle(if (on) c.onAccent else c.text.copy(.75f), r - 5.dp.toPx(), Offset(r + (size.width - 2 * r) * x, r))
    })
}

/** One line of a list in a card. */
@Composable
fun Line(title: String, modifier: Modifier = Modifier, text: String? = null, icon: ImageVector? = null, end: @Composable RowScope.() -> Unit = {}) {
    val c = colours
    Row(modifier.fillMaxWidth().heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 10.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        if (icon != null) Box(Modifier.size(40.dp).clip(CircleShape).background(c.track), Alignment.Center) { Icon(icon, size = 21.dp) }
        Column(Modifier.weight(1f)) {
            Words(title, Type.strong)
            if (text != null) Words(text, Type.caption, color = c.dim)
        }
        end()
    }
}

/** Fades where there is more to scroll, and only there. */
fun Modifier.soft(above: () -> Boolean, below: () -> Boolean, far: Dp = 28.dp) = graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
    drawContent()
    val f = far.toPx()
    if (above()) drawRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black), 0f, f), size = Size(size.width, f), blendMode = BlendMode.DstIn)
    if (below()) drawRect(Brush.verticalGradient(listOf(Color.Black, Color.Transparent), size.height - f, size.height), Offset(0f, size.height - f), Size(size.width, f), blendMode = BlendMode.DstIn)
}

/** The same for a row that goes on to the side. */
fun Modifier.softSides(s: ScrollState, far: Dp = 28.dp) = graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
    drawContent()
    val f = far.toPx()
    if (s.canScrollBackward) drawRect(Brush.horizontalGradient(listOf(Color.Transparent, Color.Black), 0f, f), size = Size(f, size.height), blendMode = BlendMode.DstIn)
    if (s.canScrollForward) drawRect(Brush.horizontalGradient(listOf(Color.Black, Color.Transparent), size.width - f, size.width), Offset(size.width - f, 0f), Size(f, size.height), blendMode = BlendMode.DstIn)
}

@Composable
fun Scrolling(modifier: Modifier = Modifier, space: Dp = 12.dp, below: Dp = 0.dp, content: @Composable ColumnScope.() -> Unit) {
    val s = rememberScrollState()
    Column(modifier.soft({ s.canScrollBackward }, { s.canScrollForward }).verticalScroll(s).padding(bottom = below), Arrangement.spacedBy(space), content = content)
}

/** Asks before something that cannot be taken back. */
@Composable
fun Ask(title: String, text: String?, yes: String, danger: Boolean, no: () -> Unit, act: () -> Unit) = Dialog(no) { Question(title, text, yes, danger, no, act) }

@Composable
fun Question(title: String, text: String?, yes: String, danger: Boolean, no: () -> Unit, act: () -> Unit) {
    val c = colours
    CompositionLocalProvider(LocalContentColor provides c.text) {
        Column(Modifier.widthIn(max = 380.dp).fillMaxWidth().glass(c, fill = c.solid).padding(24.dp), Arrangement.spacedBy(8.dp)) {
            Words(title, Type.title)
            if (text != null) Words(text, color = c.dim)
            Row(Modifier.padding(top = 12.dp), Arrangement.spacedBy(10.dp)) {
                Pill("Cancel", Modifier.weight(1f), act = no)
                Pill(yes, Modifier.weight(1f), strong = !danger, danger = danger, act = act)
            }
        }
    }
}

/** Something large, a few words, and what can be done about it. */
@Composable
fun Empty(icon: ImageVector, title: String, text: String?, modifier: Modifier = Modifier, more: @Composable ColumnScope.() -> Unit = {}) = Column(
    modifier.fillMaxWidth().padding(24.dp), Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    val c = colours
    Box(Modifier.padding(bottom = 10.dp).size(72.dp).clip(CircleShape).background(c.track), Alignment.Center) { Icon(icon, size = 32.dp, color = c.dim) }
    Words(title, Type.title, center = true)
    if (text != null) Words(text, color = c.dim, center = true)
    more()
}

@Composable
fun BoxScope.Said(m: Model) {
    val c = colours
    val words = m.words ?: return
    androidx.compose.runtime.LaunchedEffect(words) { kotlinx.coroutines.delay(3500); m.quiet(words.first) }
    Words(
        words.second, Type.strong,
        Modifier.align(Alignment.BottomCenter).padding(24.dp).glass(c, CircleShape, c.solid).padding(horizontal = 22.dp, vertical = 14.dp)
            .semantics { liveRegion = androidx.compose.ui.semantics.LiveRegionMode.Polite },
        color = c.text, center = true,
    )
}

/** All sides that something of the system or the camera covers, but for the upper or the lower one. */
@Composable
fun WindowInsets.only(top: Boolean) = this.only(WindowInsetsSides.Horizontal + if (top) WindowInsetsSides.Top else WindowInsetsSides.Bottom)
