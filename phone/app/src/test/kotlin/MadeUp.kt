package app.mantel.phone

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.net.Uri
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import app.mantel.phone.link.DO
import app.mantel.phone.link.FILES
import app.mantel.phone.link.Gift
import app.mantel.phone.link.MEDIA
import app.mantel.phone.link.Pc
import app.mantel.phone.link.Playing
import app.mantel.phone.link.Remote
import app.mantel.phone.link.SHOTS
import app.mantel.phone.link.Shot
import app.mantel.phone.link.Shots
import app.mantel.phone.link.Store
import app.mantel.phone.link.Transfer
import app.mantel.phone.link.Volume
import app.mantel.phone.link.Workspace
import java.io.ByteArrayOutputStream
import java.io.File
import java.time.LocalDateTime
import java.time.ZoneId

val NOW: Long = LocalDateTime.of(2026, 5, 14, 16, 29).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()

/** A PC that is not there, for pictures and tests. It writes down what it is asked for. */
class MadeUpPc : Remote {
    val heard = ArrayList<String>()
    override var can = setOf(MEDIA, DO, SHOTS, FILES)
    override var playing: Playing? = Playing("a", "Northern Lights", "The Quiet Hours", "Player", true, 83_000, 214_000, 0, true, true, true, true)
    override var cover: ByteArray? = Drawn.cover
    override var volume: Volume? = Volume(.62f, false)
    override var state: Pc? = Pc(true, false, 0, listOf(Workspace("w1", "Work"), Workspace("w2", "Music"), Workspace("w3", "Garden plans"), Workspace("w4", "Games")), setOf("clip", "record", "lock", "sleep"))
    override var fresh = 1
    override var transfers = emptyList<Transfer>()
    var files = List(40) { i ->
        val video = i % 5 == 1
        Shot("capture/${100 - i}", video, "shot", NOW - 40 * 60_000L - i * 5 * 3_600_000L, 1920, 1080, if (video) 48_200_000L + i else 310_442L + i, if (video) 31.0 + 17 * i else null)
    }
    /** What an act, a fetch or a deletion fails with. */
    var no: String? = null
    /** What a list of pictures fails with. */
    var why: String? = null
    var answers = true

    override fun watch(media: Boolean, pc: Boolean) { heard += "watch $media $pc" }
    override fun press(what: String, value: Double?) { heard += if (value == null) "press $what" else "press $what $value" }
    override fun act(what: String, id: String?, then: (String?) -> Unit) { heard += listOfNotNull("act", what, id).joinToString(" "); then(no) }
    override fun shots(before: String?, limit: Int, then: (Shots?, String?) -> Unit) {
        heard += "shots $before"
        why?.let { return then(null, it) }
        val from = if (before == null) 0 else files.indexOfFirst { it.key == before } + 1
        then(Shots(files.drop(from).take(limit), files.size > from + limit), null)
    }
    override fun remove(key: String, then: (String?) -> Unit) { heard += "remove $key"; if (no == null) files = files.filter { it.key != key }; then(no) }
    override fun browse(on: Boolean) { heard += "browse $on" }
    override fun thumb(key: String, then: (ByteArray?) -> Unit) { heard += "thumb $key"; then(Drawn.desk(key.substringAfter('/').toInt())) }
    override fun send(gifts: List<Gift>) { gifts.forEach { g -> heard += "send ${g.name} ${g.type} ${g.size} ${g.open().use { it.readBytes().size }}" } }
    override fun fetch(shot: Shot, to: Store?, then: (Transfer) -> Unit) {
        heard += "fetch ${shot.key}"
        val t = Transfer("t", "shot.png", false, shot.bytes, key = shot.key)
        if (!answers) { transfers = listOf(t.copy(state = Transfer.State.Going, done = shot.bytes * 2 / 5)); return }
        then(if (no == null) t.copy(state = Transfer.State.Done, done = shot.bytes, where = "file:/${shot.key}") else t.copy(state = Transfer.State.Failed, why = no))
    }
    override fun stop(id: String) { heard += "stop $id" }
}

/** Everything happens at once and on one thread. */
class MadeUpHost(override val remote: MadeUpPc = MadeUpPc(), var link: Link = Link("Studio PC", "Studio PC")) : Host {
    val heard get() = remote.heard
    var files = emptyList<Saved>()
    override val version = "0.4.1"
    var clock = 0L
    val later = ArrayList<Pair<Long, () -> Unit>>()
    /** These are not there any more. */
    val gone = HashSet<String>()
    var held = emptySet<String>()
    /** So much later. */
    fun pass(ms: Long) {
        clock += ms
        later.filter { it.first <= clock }.forEach { later -= it; it.second() }
    }
    override fun link() = link
    override fun run() = clock
    override fun later(ms: Long, what: () -> Unit) { later += clock + ms to what }
    override fun there(where: String) = where !in gone
    override fun hold(where: Set<String>) { held = where }
    override fun now() = NOW
    override fun ask(what: (Remote) -> Unit) = what(remote)
    override fun main(what: () -> Unit) = what()
    override fun aside(what: () -> Unit) = what()
    override fun allow(n: Need) { heard += "allow $n" }
    override fun pair() { heard += "pair" }
    override fun same(yes: Boolean) { heard += "same $yes" }
    override fun forget() { heard += "forget" }
    override fun copy() { heard += "copy" }
    override fun silence() { heard += "silence" }
    override fun media(on: Boolean) { heard += "media $on" }
    override fun keys(on: Boolean) { heard += "keys $on" }
    override fun tile(what: String) { heard += "tile $what" }
    override fun fetch(shot: Shot, look: Boolean, then: (Transfer) -> Unit) { heard += "look $look"; remote.fetch(shot, null, then) }
    override fun keep(where: String) { heard += "keep $where" }
    override fun share(where: List<Pair<String, Shot>>) { heard += "share ${where.joinToString { it.first }}" }
    override fun saved() = files
    override fun small(s: Saved): Bitmap? = Drawn.desk(s.name.length).let { BitmapFactory.decodeByteArray(it, 0, it.size) }
    override fun open(s: Saved) { heard += "open ${s.name}" }
    override fun licences() = File("others.txt").readText() + "\n\n" + File("../../crates/compose/LICENSE-APACHE").readText()
    override fun picture(where: String): ImageBitmap? = Drawn.desk(where.substringAfterLast('/').toInt(), 1920, 1080).let { BitmapFactory.decodeByteArray(it, 0, it.size) }.asImageBitmap()
}

fun saved(n: Int) = List(n) { i ->
    val (name, type) = listOf("harbour.jpg" to "image/jpeg", "timetable.pdf" to "application/pdf", "boats at noon.png" to "image/png", "notes.txt" to "text/plain")[i % 4]
    Saved(Uri.parse("content://made.up/$i"), name, type, 310_442L * (i + 1), NOW - i * 7_000_000L)
}

/** Pictures that nobody has taken. */
object Drawn {
    private fun jpeg(w: Int, h: Int, draw: Canvas.() -> Unit): ByteArray {
        val b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        Canvas(b).draw()
        return ByteArrayOutputStream().also { b.compress(Bitmap.CompressFormat.JPEG, 90, it) }.toByteArray()
    }
    val cover by lazy {
        jpeg(512, 512) {
            drawPaint(Paint().apply { shader = LinearGradient(0f, 0f, 0f, 512f, 0xFFB9774F.toInt(), 0xFF6F7748.toInt(), Shader.TileMode.CLAMP) })
            drawPaint(Paint().apply { shader = RadialGradient(320f, 210f, 130f, 0xCCEFC7A5.toInt(), 0x00EFC7A5, Shader.TileMode.CLAMP) })
        }
    }
    private val walls = listOf(0xFF4C3BD0 to 0xFFE07A5F, 0xFF134E8A to 0xFF67B7D1, 0xFF2B2D42 to 0xFF8D5B8C, 0xFF14532D to 0xFFD9C36A, 0xFF7A2E4D to 0xFFF3A683, 0xFF1F2937 to 0xFF3B82F6)
    fun desk(n: Int, w: Int = 512, h: Int = 288) = jpeg(w, h) {
        val (a, b) = walls[n % walls.size]
        drawPaint(Paint().apply { shader = LinearGradient(0f, 0f, w.toFloat(), h.toFloat(), a.toInt(), b.toInt(), Shader.TileMode.CLAMP) })
        val k = w / 512f
        fun box(x: Float, y: Float, r: Float, d: Float, c: Long, round: Float = 9f) = drawRoundRect(RectF(x * k, y * k, r * k, d * k), round * k, round * k, Paint(Paint.ANTI_ALIAS_FLAG).apply { color = c.toInt() })
        val x = 36f + 23 * (n % 5)
        box(x, 34f, x + 290, 224f, if (n % 3 == 0) 0xF2F7F7FA else 0xF21A1A22)
        val ink = if (n % 3 == 0) 0x33000000L else 0x3DFFFFFFL
        box(x + 14, 48f, x + 90, 56f, ink, 4f)
        for (i in 0..6) box(x + 14, 74f + i * 20, x + 90 + (i * 53 + n * 31) % 170, 82f + i * 20, ink, 4f)
        box(150f, 262f, 362f, 281f, 0xCC14141C)
        for (i in 0..6) box(166f + i * 27, 266f, 177f + i * 27, 277f, walls[(i + n) % walls.size].second, 3f)
    }
}
