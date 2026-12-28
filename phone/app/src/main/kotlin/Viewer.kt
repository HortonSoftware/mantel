package app.mantel.phone

import android.media.MediaPlayer
import android.net.Uri
import android.widget.VideoView
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animate
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.viewinterop.AndroidView
import app.mantel.phone.link.Shot
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** One picture after the other, as large as the screen. Always dark, whatever the rest looks like. */
@Composable
fun Viewer(m: Model, first: String) {
    val files = m.gallery.files
    val pager = rememberPagerState(files.indexOfFirst { it.key == first }.coerceAtLeast(0)) { m.gallery.files.size }
    var bars by remember { mutableStateOf(true) }
    var delete by remember { mutableStateOf(false) }
    val zoom = remember { Zoom() }
    BackHandler { m.open = null }
    // Newer ones may come in front of it, and it stays the same picture.
    LaunchedEffect(files) { m.open?.let { k -> files.indexOfFirst { it.key == k }.takeIf { it >= 0 && it != pager.currentPage }?.let { pager.scrollToPage(it) } } }
    LaunchedEffect(pager) { snapshotFlow { pager.settledPage }.collect { i -> zoom.reset(); m.gallery.files.getOrNull(i)?.let { m.open = it.key }; if (i > m.gallery.files.size - 10) m.gallery.older(true) } }
    val s = files.getOrNull(pager.currentPage) ?: return
    CompositionLocalProvider(LocalColours provides Dark, LocalContentColor provides Dark.text) {
        if (delete) Ask("Delete this from the PC?", null, "Delete", true, { delete = false }) { delete = false; m.remove(listOf(s)) }
        Box(Modifier.fillMaxSize().background(Color(0xFF07070A)).pointerInput(Unit) { detectTapGestures { } }) {
            HorizontalPager(pager, Modifier.fillMaxSize(), key = { m.gallery.files.getOrNull(it)?.key ?: it }, pageSpacing = 16.dp, userScrollEnabled = zoom.scale <= 1.01f) { i ->
                val shot = m.gallery.files.getOrNull(i) ?: return@HorizontalPager
                val now = i == pager.settledPage
                if (shot.video) Video(m, shot, now, bars) { bars = !bars } else Still(m, shot, now, zoom) { bars = !bars }
            }
            AnimatedVisibility(bars, Modifier.align(Alignment.TopCenter), fadeIn(), fadeOut()) {
                Row(
                    Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color(0xCC07070A), Color.Transparent))).windowInsetsPadding(WindowInsets.safeDrawing.only(top = true)).padding(horizontal = 6.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Sign(Icons.Back, "Back") { m.open = null }
                    Column(Modifier.weight(1f).padding(start = 6.dp)) {
                        Words("${day(s.time, m.host.now())}, ${clock(s.time)}", Type.strong, lines = 1)
                        Words("${s.width} × ${s.height} · ${size(s.bytes)}", Type.caption, color = Dark.dim, lines = 1)
                    }
                }
            }
            AnimatedVisibility(bars, Modifier.align(Alignment.BottomCenter), fadeIn(), fadeOut()) {
                Row(
                    Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, Color(0xCC07070A)))).windowInsetsPadding(WindowInsets.safeDrawing.only(top = false)).padding(16.dp),
                    Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
                ) {
                    val on = m.here || m.full[s.key] is Full.Ready
                    Under(Icons.Save, "Save to phone", on) { m.save(listOf(s)) }
                    Under(Icons.Share, "Share", on) { m.share(listOf(s)) }
                    Under(Icons.Delete, "Delete", m.here) { delete = true }
                }
            }
        }
    }
}
@Composable
private fun Under(icon: ImageVector, text: String, on: Boolean, act: () -> Unit) = Column(
    Modifier.widthIn(min = 96.dp).heightIn(min = 56.dp).press(on = on, shape = androidx.compose.foundation.shape.RoundedCornerShape(16.dp), act = act).padding(horizontal = 8.dp, vertical = 8.dp),
    Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally,
) {
    val ink = if (on) Dark.text else Dark.faint
    Icon(icon, color = ink)
    Words(text, Type.caption, color = ink)
}

/** How large a picture is and where, so that its edge is never inside the screen while it is larger than that. */
class Zoom {
    var scale by mutableFloatStateOf(1f)
        private set
    var at by mutableStateOf(Offset.Zero)
        private set
    fun reset() { scale = 1f; at = Offset.Zero }
    /** The box is another one: the phone was turned or folded. */
    fun into(box: Size, fits: Size) = change(1f, Offset.Zero, Offset.Zero, box, fits)
    /** `by` around `center`, both seen from the middle of the box. `fits`: the picture as it is at 1. */
    fun change(by: Float, center: Offset, pan: Offset, box: Size, fits: Size) {
        val new = (scale * by).coerceIn(1f, MOST)
        val k = new / scale
        val to = (at - center) * k + center + pan
        val x = ((fits.width * new - box.width) / 2).coerceAtLeast(0f)
        val y = ((fits.height * new - box.height) / 2).coerceAtLeast(0f)
        scale = new
        at = Offset(to.x.coerceIn(-x, x), to.y.coerceIn(-y, y))
    }
    companion object {
        const val MOST = 6f
        const val TAPPED = 2.5f
        fun fits(box: Size, w: Int, h: Int): Size {
            if (w <= 0 || h <= 0) return box
            val k = minOf(box.width / w, box.height / h)
            return Size(w * k, h * k)
        }
    }
}

/** The small one at once, and the real one as soon as it is here. */
@Composable
private fun Still(m: Model, s: Shot, now: Boolean, zoom: Zoom, tap: () -> Unit) {
    val small = small(m, s.key)
    val full = m.coming(s)
    var big by remember(s.key) { mutableStateOf<ImageBitmap?>(null) }
    // Not for those that are only passed by.
    LaunchedEffect(now, m.here, full is Full.Ready) { if (now && m.ready(s) == null) { if (full is Full.Failed && !m.here) return@LaunchedEffect; delay(250); if (m.full[s.key] is Full.Failed) m.full -= s.key; m.bring(s) } }
    LaunchedEffect(now, full is Full.Ready) { if (now && full is Full.Ready && big == null) m.host.aside { val b = m.host.picture(full.where); m.host.main { big = b } } }
    val scope = rememberCoroutineScope()
    val b = big ?: small
    Box(
        Modifier.fillMaxSize().semantics { contentDescription = called(s, m.host.now()); onClick("Show or hide the buttons") { tap(); true } }
            .onSizeChanged { if (now) it.toSize().let { box -> zoom.into(box, Zoom.fits(box, s.width, s.height)) } }
            .pointerInput(s.key) {
                // How large the box is counts when the finger is there: it changes when the phone is turned.
                detectTapGestures(onTap = { tap() }, onDoubleTap = { p ->
                    val box = size.toSize()
                    val fits = Zoom.fits(box, s.width, s.height)
                    val center = p - Offset(box.width / 2, box.height / 2)
                    val goal = if (zoom.scale > 1.01f) 1f else Zoom.TAPPED
                    scope.launch { animate(zoom.scale, goal, animationSpec = Springs.retreat()) { v, _ -> zoom.change(v / zoom.scale, center, Offset.Zero, box, fits) } }
                })
            }
            .pointerInput(s.key) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    val box = size.toSize()
                    val fits = Zoom.fits(box, s.width, s.height)
                    do {
                        val e = awaitPointerEvent()
                        val fingers = e.changes.count { it.pressed }
                        // One finger on a picture that is not enlarged turns the page.
                        if (fingers > 1 || (zoom.scale > 1.01f && fingers == 1)) {
                            val center = e.calculateCentroid(useCurrent = false)
                            if (center != Offset.Unspecified) zoom.change(e.calculateZoom(), center - Offset(box.width / 2, box.height / 2), e.calculatePan(), box, fits)
                            e.changes.forEach { if (it.positionChanged()) it.consume() }
                        }
                    } while (e.changes.any { it.pressed })
                }
            },
        Alignment.Center,
    ) {
        if (b != null) Image(
            b, null, Modifier.fillMaxSize().graphicsLayer { if (now) { scaleX = zoom.scale; scaleY = zoom.scale; translationX = zoom.at.x; translationY = zoom.at.y } },
            contentScale = ContentScale.Fit,
        )
        if (big == null && now) when (full) {
            is Full.Coming -> Ring(full.part, Modifier.size(44.dp))
            is Full.Failed -> Note(full.why)
            else -> {}
        }
    }
}
@Composable
private fun Note(text: String) = Words(text, Type.label, Modifier.clip(CircleShape).background(Color(0xCC101014)).padding(horizontal = 18.dp, vertical = 10.dp))

@Composable
private fun Ring(part: Float?, modifier: Modifier) = Box(modifier.clip(CircleShape).background(Color(0xCC101014)).drawBehind {
    val w = 3.dp.toPx()
    val pad = 7.dp.toPx()
    val s = Size(size.width - 2 * pad, size.height - 2 * pad)
    drawArc(Color.White.copy(.2f), 0f, 360f, false, Offset(pad, pad), s, style = Stroke(w))
    drawArc(Color.White, -90f, 360f * (part ?: .08f).coerceAtLeast(.04f), false, Offset(pad, pad), s, style = Stroke(w, cap = StrokeCap.Round))
})

/** A recording. It has to be here before it can be played. */
@Composable
private fun Video(m: Model, s: Shot, now: Boolean, bars: Boolean, tap: () -> Unit) {
    val small = small(m, s.key)
    val full = m.coming(s)
    /** Somebody wants to see it, and not only whoever swipes past it. */
    var wanted by remember(s.key) { mutableStateOf(false) }
    LaunchedEffect(now) { if (now) m.ready(s) }
    Box(Modifier.fillMaxSize().pointerInput(s.key) { detectTapGestures { tap() } }.semantics { contentDescription = called(s, m.host.now()) }, Alignment.Center) {
        if (small != null) Image(small, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        when {
            full is Full.Ready && wanted && now -> Film(full.where, bars, tap)
            full is Full.Coming -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Box(contentAlignment = Alignment.Center) {
                    Ring(full.part, Modifier.size(76.dp))
                    full.id?.let { id -> Sign(Icons.Close, "Stop", size = 76.dp, glyph = 28.dp) { wanted = false; m.stop(id) } }
                }
                val part = full.part
                Note(if (part != null) "${size((part * s.bytes).toLong())} of ${size(s.bytes)}" else size(s.bytes))
            }
            else -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Sign(Icons.Play, "Play", size = 76.dp, glyph = 36.dp, fill = Color(0xCC101014), on = m.here || full is Full.Ready) {
                    wanted = true
                    if (full is Full.Failed) m.full -= s.key
                    m.bring(s)
                }
                if (full is Full.Failed && full.why != why("stopped")) Note(full.why)
            }
        }
    }
}

@Composable
private fun Film(where: String, bars: Boolean, tap: () -> Unit) {
    var player by remember { mutableStateOf<MediaPlayer?>(null) }
    var view by remember { mutableStateOf<VideoView?>(null) }
    var plays by remember { mutableStateOf(true) }
    var at by remember { mutableLongStateOf(0) }
    var bad by remember { mutableStateOf(false) }
    val length = view?.takeIf { player != null }?.duration?.toLong() ?: 0
    // While the app is not in front Android takes the player away, and then it says 0.
    LaunchedEffect(view, plays) { while (plays) { view?.takeIf { it.isPlaying }?.let { at = it.currentPosition.toLong() }; delay(200) } }
    AndroidView(
        { context ->
            VideoView(context).apply {
                // Also when the person comes back: then it goes on where it was, or stands still there.
                setOnPreparedListener { player = it; if (at > 0) seekTo(at.toInt()); if (plays) start() }
                setOnCompletionListener { plays = false; at = duration.toLong() }
                setOnErrorListener { _, _, _ -> bad = true; true }
                setOnClickListener { tap() }
                setVideoURI(Uri.parse(where))
                view = this
            }
        },
        Modifier.fillMaxWidth().wrapContentHeight(), onRelease = { it.stopPlayback() },
    )
    if (bad) Note("This phone cannot play it")
    AnimatedVisibility(bars && !bad, enter = fadeIn(), exit = fadeOut()) {
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(top = false))) {
            Row(Modifier.align(Alignment.BottomCenter).padding(start = 16.dp, end = 22.dp, bottom = 96.dp).widthIn(max = 640.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Sign(if (plays) Icons.Pause else Icons.Play, if (plays) "Pause" else "Play", fill = Color(0x99101014)) {
                    view?.let { v -> if (plays) v.pause() else { if (length in 1..at + 100) v.seekTo(0); v.start() }; plays = !plays }
                }
                Slide(if (length > 0) at / length.toFloat() else 0f, "Position", { spoken((it * length).toLong()) }, Modifier.weight(1f), length > 0, color = Color.White) { p ->
                    at = (p * length).toLong()
                    view?.seekTo(at.toInt())
                }
                Words(span(at), Type.caption)
            }
        }
    }
}
