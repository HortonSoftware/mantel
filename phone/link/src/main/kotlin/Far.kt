package app.mantel.phone.link

import org.json.JSONArray
import org.json.JSONObject
import java.io.InputStream
import java.net.Socket
import java.security.SecureRandom
import java.util.Base64
import kotlin.concurrent.thread

/** A file that goes on. `wire`: what the two call it, once both know. */
internal class Job(var transfer: Transfer, var wire: String?, var type: String, val stream: InputStream? = null, val n: Long? = null, val to: Store? = null, val then: ((Transfer) -> Unit)? = null) {
    var lane: Lane? = null
}
/** Whether a lane is taken, and if not, why. */
internal class Admitted(val lane: Lane?, val why: String = "busy")

/** The PC as the phone sees it. Everything that changes does so on the thread of the loop. The files themselves go over a [Lane] each. */
internal class Far(private val phone: Phone, private val store: Store?, private val doubt: () -> Unit, private val next: () -> Long) : Remote {
    private class Ask(val until: Long, val then: (JSONObject?, String?) -> Unit)
    private class Thumb(val key: String, val then: ArrayList<(ByteArray?) -> Unit>)

    /** Onto the thread of the loop. False: it has ended. */
    @Volatile var run: (() -> Unit) -> Boolean = { it(); true }
    /** So long a lane may be silent, in milliseconds. Shorter in tests. */
    @Volatile var dead = 30_000L
    /** What a new file is called between the two. The recorded conversations have names of their own. */
    @Volatile var id: () -> String = { ByteArray(12).also(random::nextBytes).hex() }

    @Volatile override var can = emptySet<String>()
        private set
    @Volatile override var playing: Playing? = null
        private set
    @Volatile override var cover: ByteArray? = null
        private set
    @Volatile override var volume: Volume? = null
        private set
    @Volatile override var state: Pc? = null
        private set
    @Volatile override var fresh = 0
        private set
    @Volatile override var transfers = emptyList<Transfer>()
        private set

    private var say: ((JSONObject) -> Unit)? = null
    /** What somebody here wants to be told, and what of it the PC knows. */
    private var wants = false to false
    private var watched = false to false
    /** The song whose cover was asked for. */
    private var covered: String? = null
    private val asks = LinkedHashMap<Long, Ask>()

    private val going = LinkedHashMap<String, Job>()
    private val past = ArrayDeque<Transfer>()
    private val lanes = HashSet<Lane>()

    private var browsing = false
    /** When the PC was last asked for the lane of the pictures. */
    private var browsed = 0L
    private var pictures: Pictures? = null
    /** Asked on the lane, the oldest first, which is the order of the answers. */
    private val open = ArrayDeque<Thumb>()
    /** Not asked yet, the newest last. */
    private val waiting = LinkedHashMap<String, Thumb>()

    private fun message(kind: String) = JSONObject().put("kind", kind)
    private fun away(vararg words: String) = when {
        say == null -> "away"
        !can.containsAll(words.asList()) -> "off"
        else -> null
    }

    // The line.

    fun open(can: Set<String>, say: (JSONObject) -> Unit) {
        this.say = say
        this.can = can
        watched = false to false
        watching()
        if (browsing) browse()
    }
    fun closed() {
        if (say == null) return
        say = null
        can = emptySet()
        playing = null
        cover = null
        covered = null
        volume = null
        state = null
        val unanswered = asks.values.toList()
        asks.clear()
        noThumbs()
        // One that is just being put in its place is here, whatever becomes of the line.
        settle(going.values.filter { it.lane?.stop() != false }.map { it to "away" })
        lanes.clear()
        unanswered.forEach { a -> runCatching { a.then(null, "away") } }
    }
    fun hear(m: JSONObject) {
        val n = m.optLong("n")
        when (m.optString("kind")) {
            "playing" -> playing(m)
            "cover" -> {
                if (m.optString("id") != playing?.id) return
                val jpeg = runCatching { Base64.getDecoder().decode(m.optString("jpeg")) }.getOrNull()
                cover = jpeg?.takeIf { it.size in 1..COVER } ?: return
            }
            "volume" -> volume = Volume(m.optDouble("level", 0.0).toFloat().coerceIn(0f, 1f), m.optBoolean("muted"))
            "pc" -> state = Pc(
                m.optBoolean("clip"), m.optBoolean("recording"), m.optLong("since"),
                m.optJSONArray("workspaces").objects().take(100).map { Workspace(it.optString("id"), it.optString("name").tidy()) },
                m.optJSONArray("can")?.let { a -> (0 until a.length()).mapTo(LinkedHashSet()) { a.optString(it) } }.orEmpty(),
            )
            "fresh" -> fresh++
            "did" -> {
                val ok = m.optBoolean("ok")
                asks.remove(n)?.let { return it.then(if (ok) m else null, if (ok) null else why(m)) }
                if (!ok) going.values.firstOrNull { it.n == n && it.lane == null }?.let { settle(it, why(m)) }
                return
            }
            "shots" -> { asks.remove(n)?.then?.invoke(m, null); return }
            "no" -> return over(m, why(m)) { it.transfer.toPc }
            "withdraw" -> return over(m, "stopped") { true }
            else -> return
        }
        phone.changed()
    }
    private fun over(m: JSONObject, why: String, which: (Job) -> Boolean) {
        val id = m.optString("id")
        val job = going.values.firstOrNull { it.wire == id && which(it) } ?: return
        if (job.lane?.stop() != false) settle(job, why)
    }
    private fun playing(m: JSONObject) {
        val id = m.optString("id")
        if (id != playing?.id) { cover = null; covered = null }
        playing = if (id.isEmpty()) null else Playing(
            id, m.optString("title").tidy(), m.optString("artist").tidy(), m.optString("app").tidy(), m.optBoolean("playing"),
            m.optLong("position").coerceAtLeast(0), m.optLong("length").coerceAtLeast(0), phone.run(),
            m.optBoolean("next"), m.optBoolean("prev"), m.optBoolean("seek"), m.optBoolean("cover"),
        )
        if (playing?.cover == true && covered != id) {
            covered = id
            say?.invoke(message("cover").put("id", id))
        }
    }

    // What somebody here wants.

    override fun watch(media: Boolean, pc: Boolean) { run { wants = media to pc; watching() } }
    private fun watching() {
        val now = (wants.first && MEDIA in can) to (wants.second && (DO in can || SHOTS in can))
        if (now == watched) return
        // Nobody has told us what happened meanwhile.
        val again = now.second && !watched.second && SHOTS in can
        watched = now
        say?.invoke(message("watch").put("media", now.first).put("pc", now.second))
        if (again) { fresh++; phone.changed() }
    }
    override fun press(what: String, value: Double?) {
        run {
            if (away(MEDIA) != null || value?.isFinite() == false) return@run
            val m = message("press").put("n", next()).put("what", what)
            if (value != null) if (what == "seek") m.put("value", value.toLong().coerceAtLeast(0)) else m.put("value", value.coerceIn(0.0, 1.0))
            say?.invoke(m)
        }
    }
    private fun ask(word: String, m: JSONObject, then: (JSONObject?, String?) -> Unit) {
        val asked = run {
            val why = away(word)
            if (why != null) return@run then(null, why)
            val n = next()
            asks[n] = Ask(phone.run() + ANSWER_WITHIN, then)
            say?.invoke(m.put("n", n))
        }
        if (!asked) then(null, "away")
    }
    override fun act(what: String, id: String?, then: (String?) -> Unit) =
        ask(DO, message("do").put("what", what).apply { if (id != null) put("id", id) }) { _, why -> then(why) }
    override fun remove(key: String, then: (String?) -> Unit) = ask(SHOTS, message("remove").put("key", key)) { _, why -> then(why) }
    override fun shots(before: String?, limit: Int, then: (Shots?, String?) -> Unit) =
        ask(SHOTS, message("shots").apply { if (before != null) put("before", before) }.put("limit", limit.coerceIn(1, 100))) { m, why ->
            then(m?.let { Shots(it.optJSONArray("files").objects().filter { f -> f.optString("key").isNotEmpty() }.map(::shot), it.optBoolean("more")) }, why)
        }
    private fun shot(f: JSONObject) = Shot(
        f.optString("key"), f.optString("kind") != "picture", f.optString("name").tidy(), f.optLong("time"), f.optInt("width"), f.optInt("height"),
        f.optLong("bytes"), if (f.has("seconds")) f.optDouble("seconds").takeIf { it.isFinite() } else null,
    )

    // Small pictures.

    override fun browse(on: Boolean) {
        run {
            if (on == browsing) return@run
            browsing = on
            if (on) return@run browse()
            noThumbs()
            if (away(SHOTS) == null) say?.invoke(message("browse").put("on", false))
        }
    }
    private fun browse() {
        if (away(SHOTS) != null) return
        browsed = phone.run()
        say?.invoke(message("browse").put("on", true))
    }
    override fun thumb(key: String, then: (ByteArray?) -> Unit) {
        val asked = run {
            if (!browsing || away(SHOTS) != null) return@run then(null)
            open.firstOrNull { it.key == key }?.let { it.then += then; return@run }
            // Asked again: it is the newest now.
            val t = waiting.remove(key) ?: Thumb(key, ArrayList())
            t.then += then
            waiting[key] = t
            // The person has scrolled on.
            if (waiting.size > WAITING) waiting.remove(waiting.keys.first())?.then?.forEach { it(null) }
            // The lane broke, and the line did not.
            if (pictures == null && phone.run() - browsed > BROWSE_AGAIN) browse()
            pump()
        }
        if (!asked) then(null)
    }
    private fun pump() {
        val lane = pictures ?: return
        while (open.size < OPEN && waiting.isNotEmpty()) {
            val t = waiting.remove(waiting.keys.last())!!
            open += t
            lane.ask(t.key)
        }
    }
    private fun noThumbs() {
        val none = open + waiting.values
        open.clear()
        waiting.clear()
        pictures?.stop()
        pictures = null
        none.forEach { t -> t.then.forEach { runCatching { it(null) } } }
    }
    fun ready(lane: Pictures) {
        run {
            // Closed meanwhile, or the PC has called again.
            if (lane !in lanes) { lane.stop(); return@run }
            pictures = lane
            pump()
        }
    }
    fun thumbed(lane: Pictures, key: String, jpeg: ByteArray?) {
        run {
            if (lane !== pictures) return@run
            // In the order of the questions, or nobody knows what is what.
            if (open.firstOrNull()?.key != key) { lane.stop(); return@run }
            lane.answered()
            open.removeFirst().then.forEach { runCatching { it(jpeg) } }
            pump()
        }
    }

    // Files.

    override fun send(gifts: List<Gift>) {
        val words = can
        val none = if (words.isEmpty()) "away" else if (FILES !in words) "off" else null
        val jobs = gifts.mapIndexed { i, g ->
            var why = none ?: if (i >= LINE) "busy" else if (g.size > LARGEST) "large" else null
            val stream = if (why != null) null else try { g.open() } catch (_: Exception) { why = "gone"; null }
            val id = id()
            Job(Transfer(id, Names.clean(g.name), true, g.size.coerceAtLeast(-1)), id, Names.type(g.type), stream) to why
        }
        val there = run {
            var line = going.values.count { it.transfer.toPc }
            val not = ArrayList<Pair<Job, String>>()
            for ((job, before) in jobs) {
                val t = job.transfer
                going[t.id] = job
                val why = before ?: away(FILES) ?: if (line >= LINE) "busy" else null
                if (why != null) { not += job to why; continue }
                line++
                say?.invoke(message("offer").put("id", t.id).put("name", t.name).put("type", job.type).apply { if (t.size >= 0) put("size", t.size) })
            }
            if (not.isEmpty()) publish() else settle(not)
        }
        if (!there) jobs.forEach { (j, _) -> j.stream?.quietly() }
    }
    override fun fetch(shot: Shot, to: Store?, then: (Transfer) -> Unit) {
        val first = Transfer(id(), Names.clean(shot.name), false, shot.bytes, key = shot.key)
        val asked = run {
            val n = next()
            val job = Job(first, null, Names.type(""), n = n, to = to, then = then)
            val why = away(SHOTS, FILES) ?: if (going.values.count { !it.transfer.toPc } >= LINE) "busy" else null
            going[first.id] = job
            if (why != null) return@run settle(job, why)
            say?.invoke(message("fetch").put("n", n).put("key", shot.key))
            publish()
        }
        if (!asked) then(first.copy(state = Transfer.State.Failed, why = "away"))
    }
    override fun stop(id: String) {
        run {
            val job = going[id] ?: return@run
            // Too late: it is just being put in its place.
            if (job.lane?.stop() == false) return@run
            job.wire?.let { say?.invoke(message("withdraw").put("id", it)) }
            settle(job, "stopped")
        }
    }
    private fun settle(job: Job, why: String) = settle(listOf(job to why))
    /** They have ended, one without a `why` well. */
    private fun settle(jobs: List<Pair<Job, String?>>, done: Long? = null, where: String? = null) {
        val ended = jobs.filter { (j, _) -> going.remove(j.transfer.id) != null }
        for ((j, why) in ended) {
            j.transfer = j.transfer.copy(state = if (why == null) Transfer.State.Done else Transfer.State.Failed, why = why, where = where, done = done ?: j.transfer.done)
            past.addFirst(j.transfer)
            // While a lane reads from it, closing may take a moment.
            if (j.lane == null) j.stream?.quietly() else j.stream?.let { thread(isDaemon = true) { it.quietly() } }
        }
        while (past.size > PAST) past.removeLast()
        if (ended.isNotEmpty()) publish()
        ended.forEach { (j, _) -> j.then?.let { runCatching { it(j.transfer) } } }
    }
    private fun publish() {
        transfers = going.values.map { it.transfer }.asReversed() + past
        phone.changed()
    }
    private fun going(job: Job, lane: Lane) {
        job.lane = lane
        job.transfer = job.transfer.copy(state = Transfer.State.Going)
        publish()
    }

    /** The PC, which the door knows, wants a lane. */
    fun lane(first: JSONObject, line: Line, raw: Socket): Admitted {
        if (say == null || first.optInt("version") != VERSION || first.optString("life") != phone.life || lanes.size >= LANES) return Admitted(null)
        val id = first.optString("id")
        val lane = when (first.optString("for")) {
            "give" -> {
                if (store == null) return Admitted(null, "off")
                if (id.length != 24 || id.unhex() == null) return Admitted(null, "failed")
                if (going.values.any { it.wire == id }) return Admitted(null)
                val n = first.optLong("n")
                val asked = if (first.has("n")) going.values.firstOrNull { it.n == n && it.lane == null } ?: return Admitted(null, "stopped") else null
                val size = first.optLong("size", -1).coerceAtLeast(-1)
                val name = Names.clean(first.optString("name"))
                val job = asked ?: Job(Transfer(id, name, false, size), id, "").also { going[id] = it }
                job.wire = id
                job.type = Names.type(first.optString("type"))
                job.transfer = job.transfer.copy(name = name, size = size)
                if (size > LARGEST) { settle(job, "large"); return Admitted(null, "large") }
                Into(this, line, raw, job, job.to ?: store).also { going(job, it) }
            }
            "take" -> {
                val job = going.values.firstOrNull { it.wire == id && it.transfer.toPc } ?: return Admitted(null, "gone")
                if (job.lane != null) return Admitted(null)
                Out(this, line, raw, job).also { going(job, it) }
            }
            "pictures" -> {
                if (!browsing) return Admitted(null, "stopped")
                // The PC has one. If it calls again, the old one is dead.
                pictures?.let { it.stop(); lost(it) }
                Pictures(this, line, raw)
            }
            else -> return Admitted(null, "failed")
        }
        lanes += lane
        return Admitted(lane)
    }
    fun moved(job: Job, done: Long) {
        run {
            if (job.transfer.id !in going) return@run
            job.transfer = job.transfer.copy(done = done)
            publish()
        }
    }
    fun ended(lane: Lane, job: Job, why: String?, done: Long, where: String? = null) {
        run {
            lanes -= lane
            settle(listOf(job to why), done, where)
        }
    }
    /** Its lane broke. If nobody has said why by now, the PC may be gone, and the line would find that out much later. */
    fun broke(lane: Lane, job: Job, done: Long) {
        run {
            if (job.transfer.id in going) doubt()
            lanes -= lane
            settle(listOf(job to "failed"), done)
        }
    }
    /** The lane is no more. What became of its file is said later. */
    fun left(lane: Lane) {
        run {
            if (lane === pictures) doubt()
            lost(lane)
        }
    }
    private fun lost(lane: Lane) {
        lanes -= lane
        if (lane !== pictures) return
        pictures = null
        val none = open.toList()
        open.clear()
        browsed = phone.run()
        none.forEach { t -> t.then.forEach { runCatching { it(null) } } }
    }

    // Time.

    /** Also a PC that is there may never answer. */
    fun tick(now: Long) {
        asks.filterValues { it.until <= now }.keys.toList().forEach { n -> runCatching { asks.remove(n)?.then?.invoke(null, "failed") } }
        if (lonely()?.let { it <= now } == true) {
            val none = waiting.values.toList()
            waiting.clear()
            none.forEach { t -> t.then.forEach { runCatching { it(null) } } }
        }
    }
    private fun lonely() = if (pictures == null && waiting.isNotEmpty()) browsed + LANE_WITHIN else null
    fun due(): Long? = listOfNotNull(asks.values.minOfOrNull { it.until }, lonely()).minOrNull()

    companion object {
        const val LANES = 4
        /** So many files may wait in each direction. */
        const val LINE = 200
        /** As many as can end at once when the line breaks. Fewer, and nobody could say how many of them did not go. */
        const val PAST = 2 * LINE
        const val LARGEST = 20_000_000_000
        /** So many small pictures are asked for at the same time, and so many more may wait for that. */
        const val OPEN = 24
        const val WAITING = 100
        const val COVER = 60_000
        const val ANSWER_WITHIN = 60_000L
        const val LANE_WITHIN = 30_000L
        const val BROWSE_AGAIN = 5000L

        private val WHY = setOf("away", "busy", "failed", "full", "gone", "large", "off", "stopped")
        fun why(m: JSONObject) = m.optString("why").takeIf { it in WHY } ?: "failed"
        private val random = SecureRandom()
    }
}

private fun String.tidy() = filter { !it.isISOControl() }.take(300)
private fun JSONArray?.objects() = if (this == null) emptyList() else (0 until length()).mapNotNull(::optJSONObject)
internal fun InputStream.quietly() { runCatching { close() } }
