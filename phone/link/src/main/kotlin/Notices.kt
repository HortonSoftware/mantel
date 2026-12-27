package app.mantel.phone.link

import org.json.JSONArray
import org.json.JSONObject
import java.security.MessageDigest

/** A notification as Android gives it, with only what matters here. */
data class Seen(
    /** Android's own name for it. It can have words of the app in it, so it never leaves the phone. */
    val key: String,
    val pkg: String,
    val app: String,
    val title: String,
    val text: String,
    val posted: Long,
    val group: String? = null,
    /** Stands for its group and says nothing of its own. */
    val summary: Boolean = false,
    val clearable: Boolean = true,
    /** Something that goes on, or of the phone's own system. */
    val leftOut: Boolean = false,
    val quiet: Boolean = false,
    /** The app says that a new version of it is no news. */
    val once: Boolean = false,
    val trial: String? = null,
)

/** The same as the PC gets it. */
data class Notice(val seen: Seen, val id: String, val time: Long) {
    fun json(): JSONObject = JSONObject().apply {
        put("id", id)
        put("app", seen.app.cut(80))
        put("package", seen.pkg)
        put("title", seen.title.cut(200))
        if (seen.text.isNotEmpty()) put("text", seen.text.cut(1000))
        put("time", time)
        put("stamp", seen.posted)
        // The name of a group can have the name of a person in it.
        seen.group?.let { put("group", short(it)) }
        put("dismissable", seen.clearable)
        if (seen.quiet) put("quiet", true)
        seen.trial?.let { put("trial", it) }
    }

    /** What the PC would see. The time alone does not count, unless the app wants to be noticed again. */
    fun same(o: Notice) = json().apply { remove("stamp") }.toString() == o.json().apply { remove("stamp") }.toString()
}

/** Not in the middle of a letter that takes two places. */
private fun String.cut(most: Int): String {
    if (length <= most) return this
    val end = if (this[most - 1].isHighSurrogate()) most - 1 else most
    return substring(0, end)
}

fun sha256(vararg parts: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").run { parts.forEach(::update); digest() }
fun ByteArray.hex() = joinToString("") { "%02x".format(it) }
fun String.unhex(): ByteArray? =
    if (length % 2 != 0 || !all { it in '0'..'9' || it in 'a'..'f' }) null else ByteArray(length / 2) { substring(2 * it, 2 * it + 2).toInt(16).toByte() }

/** Stays the same for the same thing and says nothing about it. */
fun short(text: String) = sha256(text.toByteArray()).hex().take(24)

sealed interface Change {
    data class Posted(val notice: Notice) : Change
    data class Removed(val id: String, val trial: String?) : Change
}

sealed interface Way {
    data class Cancel(val keys: List<String>) : Way
    data object Missing : Way
    data object Newer : Way
}

/** Which notifications there are, and which of them the PC gets. Times are of a clock that nobody sets. */
class Shelf {
    private val raw = LinkedHashMap<String, Seen>()
    private val times = HashMap<String, Long>()
    /** Summaries without a group, and since when. Mostly the rest of the group is just coming or going. */
    private val lone = HashMap<String, Long>()
    private var sent = LinkedHashMap<String, Notice>()

    /** Everything, when Android begins to tell. */
    fun all(list: List<Seen>, now: Long): List<Change> {
        raw.clear()
        list.forEach(::keep)
        times.keys.retainAll(raw.keys)
        // They have been there for a while, so nothing is coming.
        return refresh(now, 0)
    }
    fun posted(s: Seen, now: Long): List<Change> {
        keep(s)
        return refresh(now)
    }
    fun removed(key: String, now: Long): List<Change> {
        raw.remove(key)
        times.remove(key)
        return refresh(now)
    }
    fun notices(): List<Notice> = sent.values.toList()

    private fun keep(s: Seen) {
        val before = raw.put(s.key, s)
        // An app that only changes a number does not want to be noticed again.
        val quiet = before != null && (s.once || (before.title == s.title && before.text == s.text))
        times[s.key] = if (quiet) times[s.key] ?: s.posted else s.posted
    }

    fun refresh(now: Long, patience: Long = PATIENCE): List<Change> {
        val filled = raw.values.filter { !it.summary && it.group != null }.mapTo(HashSet()) { it.group }
        val alone = raw.values.filter { it.summary && it.group !in filled }.mapTo(HashSet()) { it.key }
        lone.keys.retainAll(alone)
        val wanted = LinkedHashMap<String, Notice>()
        for (s in raw.values) {
            if (s.leftOut) continue
            if (s.summary) {
                if (s.key !in alone) continue
                if (now - lone.getOrPut(s.key) { now } < patience && short(s.key) !in sent) continue
            }
            val n = Notice(s, short(s.key), times[s.key] ?: s.posted)
            wanted[n.id] = n
        }
        val out = ArrayList<Change>()
        for ((id, n) in sent) if (id !in wanted) out += Change.Removed(id, n.seen.trial)
        for ((id, n) in wanted) {
            val before = sent[id]
            if (before == null || !before.same(n)) out += Change.Posted(n) else wanted[id] = before
        }
        sent = wanted
        return out
    }
    /** When `refresh` may find something new by itself. */
    fun due(): Long? = lone.filterKeys { short(it) !in sent && raw[it]?.leftOut == false }.values.minOrNull()?.plus(PATIENCE)

    /** What has to be cancelled for the PC to be right that this one is gone. */
    fun dismiss(id: String, stamp: Long): Way {
        val n = sent[id] ?: return Way.Missing
        if (n.seen.posted != stamp) return Way.Newer
        val keys = arrayListOf(n.seen.key)
        val group = n.seen.group
        if (group != null && raw.values.none { it.group == group && !it.summary && it.key != n.seen.key }) {
            // The last of a group. Android would leave the summary behind as a notification of its own.
            raw.values.filter { it.group == group && it.summary && it.clearable && it.key != n.seen.key }.mapTo(keys) { it.key }
        }
        return Way.Cancel(keys)
    }

    companion object { const val PATIENCE = 1500L }
}

fun List<Notice>.json() = JSONArray(map { it.json() })
