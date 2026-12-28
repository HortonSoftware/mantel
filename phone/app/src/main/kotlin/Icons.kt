package app.mantel.phone

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** Our own signs, with thin round lines like those of the bar. */
object Icons {
    private val ink = SolidColor(Color.White)
    private fun icon(lines: String = "", filled: String = "") = ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f).apply {
        if (filled.isNotEmpty()) addPath(addPathNodes(filled), fill = ink)
        if (lines.isNotEmpty()) addPath(addPathNodes(lines), stroke = ink, strokeLineWidth = 1.7f, strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round)
    }.build()
    private fun circle(x: Float, y: Float, r: Float) = "M${x - r} ${y}a$r $r 0 1 0 ${2 * r} 0a$r $r 0 1 0 ${-2 * r} 0z"
    private const val SPEAKER = "M4 9.5v5h3.2l4.3 3.8V5.7L7.2 9.5z"

    /** The same as `drawable/sign.xml`. */
    val Mantel = icon(filled = "M3 14h18v3h-18z M6 7h4v6h-4z M12 9h6v4h-6z")
    val Play = icon(filled = "M8 5.6v12.8a1 1 0 0 0 1.5 .86l10.4 -6.4a1 1 0 0 0 0 -1.72L9.5 4.74A1 1 0 0 0 8 5.6z")
    val Pause = icon(filled = "M7.6 5h1.4a1.3 1.3 0 0 1 1.3 1.3v11.4a1.3 1.3 0 0 1 -1.3 1.3H7.6a1.3 1.3 0 0 1 -1.3 -1.3V6.3A1.3 1.3 0 0 1 7.6 5z M15 5h1.4a1.3 1.3 0 0 1 1.3 1.3v11.4a1.3 1.3 0 0 1 -1.3 1.3H15a1.3 1.3 0 0 1 -1.3 -1.3V6.3A1.3 1.3 0 0 1 15 5z")
    val Next = icon(filled = "M5.6 6.1v11.8a.9 .9 0 0 0 1.4 .75l8.3 -5.9a.9 .9 0 0 0 0 -1.5L7 5.35A.9 .9 0 0 0 5.6 6.1z M17.4 5.2a.9 .9 0 0 1 .9 .9v11.8a.9 .9 0 0 1 -1.8 0V6.1a.9 .9 0 0 1 .9 -.9z")
    val Previous = icon(filled = "M18.4 6.1v11.8a.9 .9 0 0 1 -1.4 .75l-8.3 -5.9a.9 .9 0 0 1 0 -1.5L17 5.35A.9 .9 0 0 1 18.4 6.1z M6.6 5.2a.9 .9 0 0 0 -.9 .9v11.8a.9 .9 0 0 0 1.8 0V6.1a.9 .9 0 0 0 -.9 -.9z")
    val Volume = icon("$SPEAKER M14.8 9.3a4 4 0 0 1 0 5.4 M17.4 6.9a7.4 7.4 0 0 1 0 10.2")
    val Muted = icon("$SPEAKER M15.6 9.8l4.4 4.4 M20 9.8l-4.4 4.4")
    val Clip = icon("M4.5 12a7.5 7.5 0 1 0 2.4 -5.5 M6.7 3.2v3.6h3.6 M12 8.2v4.1l2.7 1.7")
    val Record = icon(circle(12f, 12f, 8.2f), circle(12f, 12f, 4f))
    val Stop = icon(filled = "M8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2H8a2 2 0 0 1 -2 -2V8a2 2 0 0 1 2 -2z")
    val Lock = icon("M6.7 10.5h10.6a1.7 1.7 0 0 1 1.7 1.7v6.1a1.7 1.7 0 0 1 -1.7 1.7H6.7A1.7 1.7 0 0 1 5 18.3v-6.1a1.7 1.7 0 0 1 1.7 -1.7z M8.2 10.5V7.8a3.8 3.8 0 0 1 7.6 0v2.7", circle(12f, 15.2f, 1.2f))
    val Moon = icon("M19.5 14.2A8 8 0 0 1 9.8 4.5a8 8 0 1 0 9.7 9.7z")
    val Settings = icon("M4 8h7.8 M17 8h3 M4 16h3 M12.2 16H20 ${circle(14.4f, 8f, 2.5f)} ${circle(9.6f, 16f, 2.5f)}")
    val Close = icon("M6.5 6.5l11 11 M17.5 6.5l-11 11")
    val Check = icon("M5.5 12.5l4.3 4.3L18.5 7.8")
    val Back = icon("M19 12H5.5 M11.2 6l-6 6 6 6")
    val Chevron = icon("M9.5 6.5l5.5 5.5 -5.5 5.5")
    val Save = icon("M12 4.5v10.3 M7.7 10.8l4.3 4.3 4.3 -4.3 M5.5 19.3h13")
    val Share = icon("${circle(6.4f, 12f, 2.4f)} ${circle(17f, 6.2f, 2.4f)} ${circle(17f, 17.8f, 2.4f)} M8.6 10.8l6.3 -3.4 M8.6 13.2l6.3 3.4")
    val Delete = icon("M5 7h14 M9.5 7V5.3a1 1 0 0 1 1 -1h3a1 1 0 0 1 1 1V7 M6.8 7l.8 11.4a1.5 1.5 0 0 0 1.5 1.4h5.8a1.5 1.5 0 0 0 1.5 -1.4L17.2 7 M10.3 10.8v5.2 M13.7 10.8v5.2")
    val Monitor = icon("M4.7 4.8h14.6A1.7 1.7 0 0 1 21 6.5v7.8a1.7 1.7 0 0 1 -1.7 1.7H4.7A1.7 1.7 0 0 1 3 14.3V6.5a1.7 1.7 0 0 1 1.7 -1.7z M8.8 19.6h6.4 M12 16v3.6")
    val Phone = icon("M8.7 3.5h6.6A1.7 1.7 0 0 1 17 5.2v13.6a1.7 1.7 0 0 1 -1.7 1.7H8.7A1.7 1.7 0 0 1 7 18.8V5.2a1.7 1.7 0 0 1 1.7 -1.7z M11 17.7h2")
    val Picture = icon("M5.7 5h12.6A1.7 1.7 0 0 1 20 6.7v10.6a1.7 1.7 0 0 1 -1.7 1.7H5.7A1.7 1.7 0 0 1 4 17.3V6.7A1.7 1.7 0 0 1 5.7 5z M4.5 16.6l4 -4 3.4 3.4 2.6 -2.6 5 4.6", circle(15.2f, 9.2f, 1.4f))
    val Bell = icon("M6.4 10a5.6 5.6 0 0 1 11.2 0v3.4l1.6 3.1H4.8l1.6 -3.1z M9.9 19.2a2.2 2.2 0 0 0 4.2 0")
    val Network = icon("M3.6 9.6a12.3 12.3 0 0 1 16.8 0 M6.6 12.9a7.9 7.9 0 0 1 10.8 0", circle(12f, 17.2f, 1.6f))
    val Copy = icon("M10 8.5h7.5a1.5 1.5 0 0 1 1.5 1.5v8a1.5 1.5 0 0 1 -1.5 1.5H10A1.5 1.5 0 0 1 8.5 18v-8A1.5 1.5 0 0 1 10 8.5z M15.5 5.6A1.5 1.5 0 0 0 14 4.5H6.5A1.5 1.5 0 0 0 5 6v8a1.5 1.5 0 0 0 1 1.4")
    val Note = icon("M9.3 17.3V6.2l9.2 -1.9v11 ${circle(6.9f, 17.3f, 2.4f)} ${circle(16.1f, 15.3f, 2.4f)}")
    val File = icon("M7.2 3.8h6.3L18.5 8.8v9.7a1.7 1.7 0 0 1 -1.7 1.7H7.2a1.7 1.7 0 0 1 -1.7 -1.7V5.5a1.7 1.7 0 0 1 1.7 -1.7z M13.3 4v5h5")
    val ToPc = icon("M12 19V5.5 M6.5 11l5.5 -5.5 5.5 5.5")
    val ToPhone = icon("M12 5v13.5 M6.5 13l5.5 5.5 5.5 -5.5")
}
