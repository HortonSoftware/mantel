package app.mantel.phone

import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat

/** From here on there is room for the pictures beside the buttons. */
private val WIDE = 660.dp

@Composable
fun App(m: Model) = Ground {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val below = WindowInsets.safeDrawing.asPaddingValues().calculateBottomPadding()
        val wide = maxWidth >= WIDE
        // Nearly square is a phone that is unfolded: half of it for each, so that nothing lies on the hinge.
        val left = if (maxWidth / maxHeight in .8f..1.25f) maxWidth / 2 else (maxWidth * .4f).coerceIn(340.dp, 420.dp)
        // Room for a large cover above the buttons, without having to scroll for them.
        val tall = maxHeight >= 800.dp && LocalDensity.current.fontScale <= 1.2f
        Edges(!colours.dark && m.open == null)
        var was by remember { mutableStateOf(wide) }
        LaunchedEffect(wide) { if (was && !wide) m.narrow(); was = wide }
        when {
            m.link.pin == null -> First(m)
            wide -> Row(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(top = true))) {
                Column(Modifier.width(left).fillMaxHeight().padding(start = 20.dp, end = 12.dp)) {
                    Status(m, true)
                    Scrolling(Modifier.weight(1f), below = below + 16.dp) { Controls(m, tall, true) }
                }
                Box(Modifier.weight(1f).fillMaxHeight().padding(end = 4.dp)) { Pages(m, true, below) }
            }
            else -> Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(top = true))) { Pages(m, false, below) }
        }
        // It stays what it was while it fades away.
        var last by remember { mutableStateOf<String?>(null) }
        if (m.open != null) last = m.open
        AnimatedVisibility(m.open != null, Modifier, fadeIn(Springs.retreat()) + scaleIn(Springs.follow(), .94f), fadeOut(Springs.retreat()) + scaleOut(Springs.retreat(), .96f)) {
            last?.let { Viewer(m, it) }
        }
        Box(Modifier.fillMaxSize().padding(bottom = below)) { Said(m) }
    }
}

/** Whether what Android writes at the edges has to be dark. */
@Composable
private fun Edges(light: Boolean) {
    val view = LocalView.current
    val window = LocalActivity.current?.window ?: return
    SideEffect {
        WindowCompat.getInsetsController(window, view).run { isAppearanceLightStatusBars = light; isAppearanceLightNavigationBars = light }
    }
}

@Composable
private fun Pages(m: Model, wide: Boolean, below: Dp) {
    // Beside the buttons there are always pictures, so that is home there.
    val page = if (wide && m.page == Page.Home) Page.Gallery else m.page
    BackHandler(m.page != Page.Home && !(wide && page == Page.Gallery)) { m.page = if (page == Page.Licences) Page.Settings else Page.Home }
    AnimatedContent(
        page, Modifier.fillMaxSize(),
        {
            val way = if (targetState == Page.Home || (wide && targetState == Page.Gallery) || initialState == Page.Licences) -1 else 1
            (fadeIn(Springs.retreat()) + slideInHorizontally(Springs.retreat()) { way * it / 10 }) togetherWith (fadeOut(Springs.retreat()) + slideOutHorizontally(Springs.retreat()) { -way * it / 10 })
        },
        label = "page",
    ) {
        when (it) {
            Page.Home -> Home(m, below)
            Page.Gallery -> if (wide && !m.here && m.gallery.files.isEmpty() && m.saved.isNotEmpty()) Here(m, below, false) else Pictures(m, !wide, below)
            Page.Settings -> Settings(m, below)
            Page.Licences -> Licences(m, below)
            Page.Here -> Here(m, below, true)
        }
    }
}
