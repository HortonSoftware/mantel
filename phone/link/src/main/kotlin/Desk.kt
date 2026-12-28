package app.mantel.phone.link

import org.json.JSONArray
import org.json.JSONObject

const val VERSION = 1
const val PORT = 28417
/** What a side can do beyond the first version: pressing buttons with an answer, ringing, sharing what was copied. */
const val ANSWER = "answer"
const val RING = "ring"
const val CLIP = "clip"
/** Letters in a shared text. In JSON it still fits into a line. */
const val MOST_CLIP = 100_000

/** What the desk needs from Android. */
interface Phone {
    val name: String
    /** Where the PC can find us, such as "192.0.2.7:28417". */
    fun addresses(): List<String>
    /** Whether Android lets us work while the phone is idle. */
    fun unrestricted(): Boolean
    /** "awake", "screen_off", "light_idle" or "deep_idle". */
    fun state(): String
    fun cancel(keys: List<String>)
    /** Posts the two for a test. False if we may not. */
    fun trial(): Boolean
    /** Takes away what is left of them. */
    fun endTrial()
    /** Milliseconds of a clock that nobody sets and that goes on while the phone sleeps. */
    fun run(): Long
    /** Another one each time the app starts. */
    val life: String
    /** Presses a button of the notification with this key. "done": its app has it. "missing" or "refused": it has not. */
    fun press(key: String, act: String, text: String?): String
    /** Rings also when the phone is silent, until told otherwise. False if we may not. */
    fun ring(on: Boolean): Boolean
    /** Puts text from the PC on the clipboard. */
    fun copy(text: String, secret: Boolean): Boolean
    /** How `Desk.give` went: "done", "away", "old", "empty", "long" or "failed". */
    fun given(how: String)
    /** Something is different on the screen. */
    fun changed()
    /** The PC has ended the pairing. */
    fun forgotten()
}

/**
 * What there is and what was dismissed. Everything runs on one thread. It has no line and no clock of its own, so recorded
 * conversations can be played with it. `store`: where files go. Without one it is what the app was before 0.4.0, and has no use for a
 * remote.
 */
class Desk(private val phone: Phone, private val record: Record, private val store: Store? = null) {
    private class Sent(val since: Long, val what: String, val state: String, val trial: Boolean)
    private class Asked(val n: Long, val since: Long, val state: String)

    private val shelf = Shelf()
    private var say: ((JSONObject) -> Unit)? = null
    private var n = 0L
    private val sent = LinkedHashMap<Long, Sent>()
    private val asked = LinkedHashMap<String, Asked>()
    private var ping: Pair<Long, Long>? = null
    internal val far: Far = Far(phone, store, { check() }) { ++n }
    /** The PC, for whoever wants something of it. From any thread. */
    val remote: Remote get() = far
    /** What the PC can do. */
    private var can = emptySet<String>()
    /** What became of the last answers of the PC, by the name that it gave each. Kept over a broken line, so nothing happens twice. */
    private val pressed = object : LinkedHashMap<String, String>() {
        override fun removeEldestEntry(e: MutableMap.MutableEntry<String, String>) = size > 200
    }
    /** Shared text that the PC has not confirmed, and until when. */
    private var giving: Pair<Long, Long>? = null
    @Volatile var ringing = false
        private set
    /** Whether Android tells us about notifications. */
    @Volatile var access = false
        private set
    /** The name of the PC, while it is there. */
    @Volatile var pc: String? = null
        private set

    private fun message(kind: String) = JSONObject().put("kind", kind)
    private fun tell(m: JSONObject) { say?.invoke(m) }

    // What Android says.

    fun listening(all: List<Seen>?) {
        val on = all != null
        if (on != access) {
            access = on
            tell(message("access").put("on", on))
        }
        if (all != null) {
            val before = asked.keys.toList()
            shelf.all(all, phone.run())
            before.forEach { id -> if (shelf.notices().none { it.id == id }) confirm(id, "done") }
            tell(message("all").put("notices", shelf.notices().json(ANSWER in can)))
        }
        phone.changed()
    }
    fun posted(s: Seen) = pass(shelf.posted(s, phone.run()))
    fun removed(key: String) = pass(shelf.removed(key, phone.run()))
    fun idle() = record.add("idle", state = phone.state())

    private fun pass(changes: List<Change>) {
        for (c in changes) when (c) {
            is Change.Posted -> send("posted", c.notice.seen.trial != null) { put("notice", c.notice.json(ANSWER in can)) }
            is Change.Removed -> if (!confirm(c.id, "done")) send("removed", c.trial != null) { put("id", c.id) }
        }
    }
    private fun send(kind: String, trial: Boolean, more: JSONObject.() -> Unit) {
        if (say == null) return
        val number = ++n
        sent[number] = Sent(phone.run(), kind, phone.state(), trial)
        tell(message(kind).put("n", number).apply(more))
    }
    /** Tells the PC how its dismissal went, if there was one. */
    private fun confirm(id: String, how: String): Boolean {
        val a = asked.remove(id) ?: return false
        tell(message("dismissed").put("n", a.n).put("how", how).put("state", a.state))
        // The PC has done its part of the test. Now ours, after the word about it.
        if (id == trial) { trial = null; phone.endTrial() }
        return true
    }
    private var trial: String? = null

    // What the PC says.

    /** The PC is there and has said hello. */
    fun open(hello: JSONObject, say: (JSONObject) -> Unit) {
        closed()
        this.say = say
        can = hello.optJSONArray("can")?.let { a -> (0 until a.length()).mapTo(HashSet()) { a.optString(it) } }.orEmpty()
        pc = hello.optString("name").filter { !it.isISOControl() }.take(60).ifBlank { "PC" }
        record.add("up", state = phone.state())
        tell(message("hello").put("version", VERSION).put("name", phone.name).put("addresses", JSONArray(phone.addresses()))
            .put("access", access).put("unrestricted", phone.unrestricted())
            .put("can", JSONArray(listOf(ANSWER, RING, CLIP) + if (store != null) listOf(MEDIA, DO, SHOTS, FILES) else emptyList())).put("life", phone.life))
        tell(message("record").put("lines", record.after(hello.optLong("seen"))))
        if (access) tell(message("all").put("notices", shelf.notices().json(ANSWER in can)))
        far.open(can, ::tell)
        phone.changed()
    }

    fun hear(m: JSONObject) {
        if (say == null) return
        val number = m.optLong("n")
        when (m.optString("kind")) {
            "got" -> sent.remove(number)?.let { record.add(it.what, phone.run() - it.since, it.state, it.trial) }
            "dismiss" -> dismiss(number, m.optString("id"), m.optLong("stamp"))
            "ping" -> tell(message("pong").put("n", number).put("state", phone.state()))
            "pong" -> if (ping?.first == number) ping = null
            "record" -> tell(message("record").put("lines", record.after(m.optLong("seen"))))
            "try" -> {
                phone.endTrial()
                tell(message("tried").put("n", number).put("ok", phone.trial()))
            }
            "answer" -> tell(message("answered").put("n", number).put("how", answer(m)))
            "asked" -> {
                // What was said on the line before and is not here does not come any more.
                val how = pressed.getOrPut(m.optString("once")) { if (m.optString("life") == phone.life) "never" else "lost" }
                tell(message("answered").put("n", number).put("how", how))
            }
            "ring" -> {
                val on = m.optBoolean("on")
                val may = phone.ring(on)
                ringing = on && may
                tell(message("ringing").put("on", ringing).apply { if (!may) put("may", false) })
                phone.changed()
            }
            "clip" -> {
                val text = m.optString("text")
                val ok = text.isNotEmpty() && text.length <= 2 * MOST_CLIP && phone.copy(text, m.optBoolean("secret"))
                tell(message("taken").put("n", number).put("ok", ok))
            }
            "taken" -> if (giving?.first == number) {
                giving = null
                phone.given(if (m.optBoolean("ok")) "done" else "failed")
            }
            "forget" -> phone.forgotten()
            else -> far.hear(m)
        }
    }
    private fun answer(m: JSONObject): String {
        val once = m.optString("once")
        pressed[once]?.let { return it }
        val n = shelf.notices().firstOrNull { it.id == m.optString("id") }
        val act = n?.seen?.acts?.firstOrNull { it.id == m.optString("act") }
        val text = m.optString("text")
        val how = when {
            n == null -> "missing"
            // A reply goes to the same conversation, whatever was said there since. Anything else is about what the person has seen.
            act == null || (!act.text && n.seen.posted != m.optLong("stamp")) -> "newer"
            act.text && text.isBlank() -> "refused"
            else -> {
                // Whatever happens now, it is not done again.
                pressed[once] = "lost"
                phone.press(n.seen.key, act.id, text.takeIf { act.text })
            }
        }
        pressed[once] = how
        return how
    }
    /** Somebody has stopped it here, or it has rung for long enough. */
    fun silence() {
        if (!ringing) return
        ringing = false
        phone.ring(false)
        tell(message("ringing").put("on", false))
        phone.changed()
    }
    /** Somebody wants the PC to have this text. */
    fun give(text: String?, secret: Boolean) {
        val why = when {
            say == null -> "away"
            CLIP !in can -> "old"
            text.isNullOrEmpty() -> "empty"
            text.length > MOST_CLIP -> "long"
            else -> null
        }
        if (why != null) return phone.given(why)
        giving = ++n to phone.run() + SILENCE
        tell(message("clip").put("n", n).put("text", text).apply { if (secret) put("secret", true) })
    }
    private fun dismiss(number: Long, id: String, stamp: Long) {
        val state = phone.state()
        fun answer(how: String) = tell(message("dismissed").put("n", number).put("how", how).put("state", state))
        when (val way = shelf.dismiss(id, stamp)) {
            Way.Missing -> answer("missing")
            Way.Newer -> answer("newer")
            is Way.Cancel -> {
                asked[id] = Asked(number, phone.run(), state)
                if (shelf.notices().any { it.id == id && it.seen.trial != null }) trial = id
                // Android says when it is really gone, and only then the PC hears it.
                phone.cancel(way.keys)
            }
        }
    }

    /** Is the PC still there? Asked when somebody looks at the screen, never at intervals. */
    fun check() {
        if (say == null || ping != null) return
        ping = ++n to phone.run() + SILENCE
        tell(message("ping").put("n", n))
    }

    /** What is due. True: the PC does not answer, so the line should be closed. */
    fun tick(): Boolean {
        val now = phone.run()
        asked.filterValues { it.since + CANCEL <= now }.keys.toList().forEach { confirm(it, "kept") }
        shelf.due()?.let { if (it <= now) pass(shelf.refresh(now)) }
        far.tick(now)
        // A PC that does not answer this is not there either.
        return ping?.let { it.second <= now } ?: false || giving?.let { it.second <= now } ?: false
    }
    /** When `tick` has something to do again. */
    fun due(): Long? = listOfNotNull(asked.values.minOfOrNull { it.since + CANCEL }, shelf.due(), ping?.second, giving?.second, far.due()).minOrNull()

    fun closed() {
        if (say == null) return
        say = null
        pc = null
        ping = null
        can = emptySet()
        if (giving != null) phone.given("away")
        giving = null
        if (ringing) phone.ring(false)
        ringing = false
        far.closed()
        // Nobody confirmed these. The next look brings it in order.
        sent.values.forEach { record.add(it.what, null, null, it.trial) }
        sent.clear()
        asked.clear()
        trial = null
        phone.endTrial()
        record.add("down", state = phone.state())
        phone.changed()
    }

    companion object {
        /** So long may Android take to cancel one. */
        const val CANCEL = 5000L
        const val SILENCE = 8000L
    }
}
