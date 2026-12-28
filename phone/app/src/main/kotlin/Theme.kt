package app.mantel.phone

import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The same parts as in `crates/kit/src/tokens.rs` and `crates/shapes/src/color.rs`, for the hand instead of the pointer. */
@Immutable
class Colours(
    val dark: Boolean,
    val text: Color, val dim: Color, val faint: Color,
    val card: Color, val track: Color, val raised: Color, val rim: Color,
    val accent: Color, val onAccent: Color,
    val good: Color, val warn: Color, val bad: Color, val onBad: Color,
    /** Behind everything, and what lies over the rest. */
    val ground: Color, val solid: Color,
    /** The light behind the glass: top left, top right, below. */
    val glow: List<Color>,
)

private const val HUE = 247f
val Dark = Colours(
    dark = true,
    text = Color(0xFFF6F6F8), dim = Color.White.copy(.68f), faint = Color.White.copy(.42f),
    card = Color.White.copy(.075f), track = Color.White.copy(.13f), raised = Color.White.copy(.17f), rim = Color.White.copy(.10f),
    accent = Color(0xFF8B7CFF), onAccent = Color(0xFF101014),
    good = Color(0xFF4ADE80), warn = Color(0xFFFBBF24), bad = Color(0xFFF87171), onBad = Color(0xFF101014),
    ground = Color.hsl(HUE, .20f, .065f), solid = Color.hsl(HUE, .16f, .13f),
    glow = listOf(Color(0xFF4A37C8).copy(.50f), Color(0xFFB0407A).copy(.26f), Color(0xFF1D5FD0).copy(.34f)),
)
val Light = Colours(
    dark = false,
    text = Color(0xFF16161A), dim = Color.Black.copy(.64f), faint = Color.Black.copy(.44f),
    card = Color.White.copy(.56f), track = Color.Black.copy(.08f), raised = Color.White.copy(.92f), rim = Color.White.copy(.75f),
    accent = Color(0xFF6F56E8), onAccent = Color.White,
    good = Color(0xFF16A34A), warn = Color(0xFFB45309), bad = Color(0xFFDC2626), onBad = Color.White,
    ground = Color.hsl(HUE, .30f, .945f), solid = Color.hsl(HUE, .30f, .975f),
    glow = listOf(Color(0xFFFFC2A0).copy(.60f), Color(0xFFB4C8FF).copy(.75f), Color(0xFFB9E3EC).copy(.70f)),
)
val LocalColours = staticCompositionLocalOf { Dark }
val colours: Colours @Composable get() = LocalColours.current

object Type {
    val display = TextStyle(fontSize = 28.sp, lineHeight = 34.sp, fontWeight = FontWeight.SemiBold)
    val title = TextStyle(fontSize = 20.sp, lineHeight = 26.sp, fontWeight = FontWeight.SemiBold)
    val strong = TextStyle(fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold)
    val body = TextStyle(fontSize = 15.sp, lineHeight = 21.sp)
    val label = TextStyle(fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.SemiBold)
    val caption = TextStyle(fontSize = 13.sp, lineHeight = 18.sp)
}

@Composable
fun Theme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val c = if (dark) Dark else Light
    val scheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = c.accent, onPrimary = c.onAccent, background = c.ground, onBackground = c.text, surface = c.solid, onSurface = c.text,
        onSurfaceVariant = c.dim, error = c.bad, onError = c.onBad,
    )
    MaterialTheme(scheme) {
        CompositionLocalProvider(LocalColours provides c, LocalContentColor provides c.text, LocalTextStyle provides Type.body, content = content)
    }
}

/** What shines through the cards. It stands still. */
@Composable
fun Ground(content: @Composable () -> Unit) {
    val c = colours
    Box(
        Modifier.fillMaxSize().background(c.ground).drawBehind {
            val r = maxOf(size.width, size.height)
            fun light(color: Color, x: Float, y: Float, far: Float) {
                val at = Offset(size.width * x, size.height * y)
                drawRect(Brush.radialGradient(listOf(color, color.copy(alpha = color.alpha * .45f), Color.Transparent), at, far * r))
            }
            light(c.glow[0], .05f, .05f, .62f)
            light(c.glow[1], 1.05f, .30f, .50f)
            light(c.glow[2], .20f, 1.02f, .60f)
        },
    ) { content() }
}

val Round = 28.dp
val Inner = 20.dp
