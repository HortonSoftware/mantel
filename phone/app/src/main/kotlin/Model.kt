package app.mantel.phone

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.LruCache
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import app.mantel.phone.link.FILES
import app.mantel.phone.link.Pairing
import app.mantel.phone.link.Pc
import app.mantel.phone.link.Playing
import app.mantel.phone.link.Remote
import app.mantel.phone.link.SHOTS
import app.mantel.phone.link.Shot
import app.mantel.phone.link.Transfer
import app.mantel.phone.link.Volume

/** What the person has to allow, in this order. */
enum class Need { Listen, Network, Background, Notices }

/** The connection, and what Android lets us do. */
data class Link(
    val pin: String? = null, val pc: String? = null, val pairing: Pairing = Pairing.Off, val addresses: List<String> = emptyList(),
    val trouble: String? = null, val missing: List<Need> = emptyList(), val ringing: Boolean = false, val media: Boolean = true, val keys: Boolean = true,
)

/** What the screens need from Android. In tests and pictures it is made up. Used on the main thread; answers come there, too. */
interface Host {
    val remote: Remote
    val version: String
    fun link(): Link
    /** A clock that nobody sets, and the one on the wall. */
    fun run(): Long
    fun now(): Long
    fun ask(what: (Remote) -> Unit)
    fun main(what: () -> Unit)
    /** The same after so many milliseconds. */
    fun later(ms: Long, what: () -> Unit)
    /** Something that takes a while, such as reading a picture. */
    fun aside(what: () -> Unit)
    fun allow(n: Need)
    fun pair()
    fun same(yes: Boolean)
    fun forget()
    fun copy()
    fun silence()
    fun media(on: Boolean)
    fun keys(on: Boolean)
    fun tile(what: String)
    fun fetch(shot: Shot, look: Boolean, then: (Transfer) -> Unit)
    /** Puts one that is here for looking at to the pictures of the phone. Takes a while. */
    fun keep(where: String)
    /** Whether one that was brought is still here. Android may clear them away at any time. */
    fun there(where: String): Boolean
    /** Only these must stay for now. */
    fun hold(where: Set<String>)
    /** Only while the app is in front. */
    fun share(where: List<Pair<String, Shot>>)
    fun saved(): List<Saved>
    fun small(s: Saved): Bitmap?
    fun open(s: Saved)
    fun picture(where: String): ImageBitmap?
    fun licences(): String
}

enum class Page { Home, Gallery, Settings, Licences, Here }
/** What the person is asked before it is done. */
enum class Asks { Sleep, Delete, Forget }

/** One picture or recording in full, on its way to being looked at. */
sealed interface Full {
    /** `id`: what stops it. */
    data class Coming(val id: String?, val part: Float?) : Full
    data class Ready(val where: String) : Full
    data class Failed(val why: String) : Full
}

/** All that the screens show. Only used on the main thread. */
class Model(val host: Host) {
    var link by mutableStateOf(host.link())
        private set
    var can by mutableStateOf(emptySet<String>())
        private set
    var playing by mutableStateOf<Playing?>(null)
        private set
    var art by mutableStateOf<ImageBitmap?>(null)
        private set
    /** Of the cover, for the card around it. */
    var tint by mutableStateOf<Color?>(null)
        private set
    var volume by mutableStateOf<Volume?>(null)
        private set
    var state by mutableStateOf<Pc?>(null)
        private set
    var transfers by mutableStateOf(emptyList<Transfer>())
        private set
    var saved by mutableStateOf(emptyList<Saved>())
        private set
    var page by mutableStateOf(Page.Home)
    /** These are here, so that they stay when the phone is folded or turned: a question, and where somebody is in the pictures. */
    var asks by mutableStateOf<Asks?>(null)
    var grid by mutableStateOf(LazyGridState())
        private set
    /** The one that fills the screen, by its key. */
    var open by mutableStateOf<String?>(null)
    /** Said for a moment. The number makes the same words new. */
    var words by mutableStateOf<Pair<Int, String>?>(null)
        private set
    /** Steps of the first start that the person has passed over. */
    var passed by mutableStateOf(emptySet<Need>())
    var begun by mutableStateOf(false)
    val full = mutableStateMapOf<String, Full>()
    val gallery = Gallery(this)
    val here get() = link.pc != null
    val going get() = transfers.filter { it.state == Transfer.State.Waiting || it.state == Transfer.State.Going }

    private var cover: ByteArray? = null
    private var fresh = -1
    /** The last file that has come. */
    private var came: String? = null
    private var front = true
    /** What is ready to be shared when the person is back. */
    private var pending: List<Pair<String, Shot>>? = null
    /** What was collected for sharing. The other app may still read it. */
    private val shared = HashSet<String>()
    private var sharing = 0
    /** What the finger wants, until the PC says how it is. */
    private var wanted: Long? = null
    private var sent = 0L
    private var said = 0

    init { refresh() }

    /** Something may be different. */
    fun refresh() {
        val r = host.remote
        val before = link.pc != null && SHOTS in can
        link = host.link()
        can = if (here) r.can else emptySet()
        playing = r.playing?.takeIf { here }
        state = r.state?.takeIf { here }
        if (!here && asks == Asks.Sleep) asks = null
        transfers = r.transfers
        val v = r.volume?.takeIf { here }
        // While somebody turns it, what the PC says is already old.
        if (wanted.let { it == null || host.run() - it >= HOLD || v == null }) { wanted = null; volume = v }
        if (r.cover !== cover) draw(r.cover)
        val now = here && SHOTS in can
        if (link.pin == null) gallery.empty()
        if (now && (!before || r.fresh != fresh)) { fresh = r.fresh; gallery.load() }
        if (now && !before) gallery.again()
        if (now != before) host.ask { it.browse(now) }
        val last = transfers.firstOrNull { !it.toPc && it.state == Transfer.State.Done }?.id
        if (last != came) { came = last; look() }
    }
    /** All pictures, from the newest on. */
    fun gallery() { grid = LazyGridState(); page = Page.Gallery }
    /** It was unfolded and is not any more. Whoever was in the pictures there still is. */
    fun narrow() { if (page == Page.Home && asks != Asks.Sleep && (gallery.chosen.isNotEmpty() || grid.firstVisibleItemIndex > 0)) page = Page.Gallery }
    /** The person has come back to the app, or goes. */
    fun front(on: Boolean) {
        front = on
        if (on) {
            for ((k, f) in full.toMap()) if (f is Full.Ready && !host.there(f.where)) full -= k
            refresh()
            look()
            pending?.let { pending = null; host.share(it) }
        }
        val b = on && here && SHOTS in can
        host.ask { it.browse(b) }
        if (b) gallery.again()
    }
    private fun look() = host.aside { val s = host.saved(); host.main { saved = s } }
    private fun draw(jpeg: ByteArray?) {
        cover = jpeg
        if (jpeg == null) { art = null; tint = null; return }
        host.aside {
            val b = runCatching { BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size) }.getOrNull()
            val t = b?.let(::tint)
            host.main { if (cover === jpeg) { art = b?.asImageBitmap(); tint = t } }
        }
    }

    fun say(what: String) { words = ++said to what }
    fun quiet(n: Int) { if (words?.first == n) words = null }

    fun press(what: String, value: Double? = null) = host.ask { it.press(what, value) }
    /** `end`: the finger has stopped here. Until then the PC hears of it only now and then. */
    fun turn(level: Float, end: Boolean = false) {
        val l = level.coerceIn(0f, 1f)
        val v = volume ?: return
        // The PC does the same: whoever turns it wants to hear it.
        volume = v.copy(level = l, muted = l <= .001f)
        val now = host.run()
        if (wanted == null) heed(HOLD)
        wanted = now
        if (!end && now - sent < 60) return
        sent = now
        press("volume", l.toDouble())
    }
    /** In the end the word of the PC counts, also if it has said it while the finger was there. */
    private fun heed(ms: Long): Unit = host.later(ms) {
        val left = wanted?.let { it + HOLD - host.run() } ?: return@later
        if (left > 0) heed(left) else refresh()
    }
    /** True: the PC has it, and the phone stays as loud as it is. */
    fun key(up: Boolean): Boolean {
        val v = volume?.takeIf { link.keys && here } ?: return false
        // Less than nothing would be heard.
        if (v.muted && !up) return true
        turn(v.level + if (up) .04f else -.04f, true)
        return true
    }
    fun act(what: String, id: String? = null, done: String? = null) = host.ask { r ->
        r.act(what, id) { no -> host.main { if (no != null) say(why(no)) else if (done != null) say(done) } }
    }
    fun stop(id: String) = host.ask { it.stop(id) }

    /** Where one is that was brought before, if it is still there. */
    fun ready(s: Shot): String? {
        val f = full[s.key] as? Full.Ready ?: return null
        if (host.there(f.where)) return f.where.also { hold() }
        full -= s.key
        return null
    }
    private fun hold() = host.hold(shared + setOfNotNull((full[open ?: ""] as? Full.Ready)?.where))
    /** Brings one for looking at it, once. */
    fun bring(s: Shot, then: ((String?) -> Unit)? = null) {
        ready(s)?.let { then?.invoke(it); return }
        if (full[s.key] is Full.Coming) {
            // Somebody else has asked already.
            if (then != null) waiting.getOrPut(s.key) { ArrayList() } += then
            return
        }
        if (FILES !in can) { full[s.key] = Full.Failed(why(if (here) "old" else "away")); then?.invoke(null); return }
        full[s.key] = Full.Coming(null, null)
        if (then != null) waiting.getOrPut(s.key) { ArrayList() } += then
        host.fetch(s, true) { t ->
            val w = t.where
            full[s.key] = if (t.state == Transfer.State.Done && w != null) Full.Ready(w) else Full.Failed(why(t.why))
            hold()
            waiting.remove(s.key)?.forEach { it(w) }
        }
    }
    private val waiting = HashMap<String, ArrayList<(String?) -> Unit>>()
    /** And how far it is. */
    fun coming(s: Shot): Full? = full[s.key].let { f -> 
        if (f is Full.Coming) going.firstOrNull { it.key == s.key }.let { Full.Coming(it?.id, it?.part) } else f
    }

    fun save(shots: List<Shot>) {
        if (shots.isEmpty()) return
        var left = shots.size
        var good = 0
        var no: String? = null
        fun one(bad: String?) {
            if (bad == null) good++ else no = bad
            if (--left > 0) return
            say(if (no == null) (if (good == 1) "Saved" else "$good saved") else if (shots.size == 1) no.orEmpty() else "${shots.size - good} not saved: $no")
            look()
        }
        for (s in shots) {
            val at = ready(s)
            if (at != null) host.aside {
                val r = runCatching { host.keep(at) }
                host.main { one(if (r.isSuccess) null else why(if (r.exceptionOrNull() is app.mantel.phone.link.NoRoom) "full" else null)) }
            } else if (FILES !in can) one(why(if (here) "old" else "away"))
            else {
                host.fetch(s, false) { t -> one(if (t.state == Transfer.State.Done) null else why(t.why)) }
            }
        }
    }
    fun share(shots: List<Shot>) {
        if (shots.isEmpty()) return
        val got = arrayOfNulls<String>(shots.size)
        var left = shots.size
        if (sharing++ == 0) shared.clear()
        if (shots.any { ready(it) == null }) say("Getting ${if (shots.size == 1) "it" else files(shots.size)}")
        shots.forEachIndexed { i, s ->
            // One that has failed before may work now.
            if (full[s.key] is Full.Failed) full -= s.key
            bring(s) { where ->
                got[i] = where
                if (where != null) { shared += where; hold() }
                if (--left == 0) {
                    sharing--
                    val all = shots.indices.mapNotNull { n -> got[n]?.let { it to shots[n] } }
                    if (all.size < shots.size) say(if (shots.size == 1) (full[s.key] as? Full.Failed)?.why ?: why(null) else "${files(shots.size - all.size)} did not come")
                    // It may have taken so long that the person is somewhere else by now.
                    if (all.isNotEmpty()) if (front) host.share(all) else pending = all
                }
            }
        }
    }
    fun remove(shots: List<Shot>) {
        var left = shots.size
        var no: String? = null
        for (s in shots) host.ask { r ->
            r.remove(s.key) { bad ->
                host.main {
                    if (bad == null || bad == "gone") gallery.gone(s.key) else no = why(bad)
                    if (--left == 0) say(no ?: if (shots.size == 1) "Deleted" else "${shots.size} deleted")
                }
            }
        }
    }

    private companion object {
        /** So long what the finger wants counts more than what the PC says. */
        const val HOLD = 600L
        /** The strongest colour of a cover, roughly. */
        fun tint(b: Bitmap): Color {
            val s = Bitmap.createScaledBitmap(b, 12, 12, true)
            var red = 0f; var green = 0f; var blue = 0f; var all = 0f
            for (x in 0 until 12) for (y in 0 until 12) {
                val c = Color(s.getPixel(x, y))
                val w = maxOf(c.red, c.green, c.blue) - minOf(c.red, c.green, c.blue) + .04f
                red += c.red * w; green += c.green * w; blue += c.blue * w; all += w
            }
            return Color(red / all, green / all, blue / all)
        }
    }
}
val Transfer.part get() = if (size > 0) (done / size.toFloat()).coerceIn(0f, 1f) else null

/** The saved pictures and recordings of the PC. */
class Gallery(private val m: Model) {
    var files by mutableStateOf(emptyList<Shot>())
        private set
    var more by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    /** Whether the PC has said anything yet. */
    var known by mutableStateOf(false)
        private set
    /** Older ones did not come. They are asked for again when the person goes on. */
    private var stuck = false
    var chosen by mutableStateOf(emptySet<String>())
    val picked get() = files.filter { it.key in chosen }

    fun load() {
        loading = true
        stuck = false
        m.host.ask { r ->
            r.shots(null, PAGE) { s, no ->
                m.host.main {
                    loading = false
                    trouble = no?.let(::why)
                    if (s != null) {
                        known = true
                        val (all, end) = merge(files, s.files, s.more)
                        files = all
                        if (end != null) more = end
                        tidy()
                    }
                }
            }
        }
    }
    /** `anew`: the person has just moved. */
    fun older(anew: Boolean = false) {
        val last = files.lastOrNull() ?: return
        if (anew) stuck = false
        if (!more || loading || stuck || !m.here) return
        loading = true
        m.host.ask { r ->
            r.shots(last.key, PAGE) { s, no ->
                m.host.main {
                    loading = false
                    // Something else may have been loaded meanwhile.
                    if (s != null && files.lastOrNull()?.key == last.key) {
                        val seen = files.mapTo(HashSet()) { it.key }
                        files = files + s.files.filter { it.key !in seen }
                        more = s.more && s.files.isNotEmpty()
                    } else if (no != null) stuck = true
                }
            }
        }
    }
    fun gone(key: String) {
        val i = files.indexOfFirst { it.key == key }
        files = files.filter { it.key != key }
        // Whoever looks at it sees the next one.
        if (m.open == key) m.open = (files.getOrNull(i) ?: files.lastOrNull())?.key
        tidy()
    }
    private fun tidy() {
        val there = files.mapTo(HashSet()) { it.key }
        chosen = chosen.filterTo(HashSet()) { it in there }
        if (m.open != null && m.open !in there) m.open = null
    }
    fun empty() { if (known) { files = emptyList(); known = false; more = false; chosen = emptySet(); small.evictAll(); m.full.clear() } }
    fun choose(key: String) { chosen = if (key in chosen) chosen - key else chosen + key }

    // Small pictures: those that can be seen are asked for, the last one first.

    private val small = object : LruCache<String, ImageBitmap>((Runtime.getRuntime().maxMemory() / 6).toInt().coerceAtMost(96_000_000)) {
        override fun sizeOf(key: String, b: ImageBitmap) = b.width * b.height * 4
    }
    private val none = HashSet<String>()
    private val line = LinkedHashMap<String, ArrayList<(ImageBitmap) -> Unit>>()
    private var asked = 0
    /** Goes up when it is worth asking again. */
    var round by mutableIntStateOf(0)
        private set

    fun small(key: String): ImageBitmap? = small.get(key)
    fun again() { none.clear(); asked = 0; round++ }
    fun wish(key: String, then: (ImageBitmap) -> Unit) {
        small.get(key)?.let { return then(it) }
        if (key in none) return
        line.getOrPut(key) { ArrayList() } += then
        next()
    }
    fun unwish(key: String, then: (ImageBitmap) -> Unit) { line[key]?.let { it -= then; if (it.isEmpty()) line -= key } }
    private fun next() {
        if (!m.here) return
        while (asked < OPEN && line.isNotEmpty()) {
            val (key, whom) = line.entries.last().let { it.key to it.value }
            line -= key
            asked++
            val turn = round
            m.host.ask { r ->
                r.thumb(key) { jpeg ->
                    m.host.aside {
                        val b = jpeg?.let { runCatching { BitmapFactory.decodeByteArray(it, 0, it.size) }.getOrNull()?.asImageBitmap() }
                        m.host.main {
                            if (turn == round) asked = (asked - 1).coerceAtLeast(0)
                            if (b != null) { small.put(key, b); whom.toList().forEach { it(b) } } else if (m.here) none += key
                            next()
                        }
                    }
                }
            }
        }
    }

    companion object {
        const val PAGE = 60
        /** Fewer than the lane takes, so that what comes into sight does not wait long. */
        const val OPEN = 12
    }
}

/** A file that is only here to be looked at. */
fun local(where: String) = where.startsWith("file:")
