package app.mantel.phone

import android.media.AudioManager
import app.mantel.phone.link.DO
import app.mantel.phone.link.Pc
import app.mantel.phone.link.Playing
import app.mantel.phone.link.Shot
import app.mantel.phone.link.Transfer
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

// What can be thought through without Android.

/** Why something was not done, for people. */
fun why(word: String?) = when (word) {
    "away" -> "The PC is not connected"
    "busy" -> "The PC is busy, try again"
    "full" -> "There is no room left"
    "gone" -> "It is not there any more"
    "large" -> "It is too large"
    "off" -> "That is switched off on the PC"
    "stopped" -> "Stopped"
    "old" -> "Mantel on the PC is too old for that"
    else -> "That did not work"
}

private fun on(time: Long, zone: ZoneId) = Instant.ofEpochMilli(time).atZone(zone)
fun clock(time: Long, zone: ZoneId = ZoneId.systemDefault()): String = DateTimeFormatter.ofPattern("h:mm a", Locale.US).format(on(time, zone))
fun day(time: Long, now: Long, zone: ZoneId = ZoneId.systemDefault()): String {
    val that: LocalDate = on(time, zone).toLocalDate()
    val today = on(now, zone).toLocalDate()
    return when {
        that == today -> "Today"
        that == today.minusDays(1) -> "Yesterday"
        that.year == today.year -> DateTimeFormatter.ofPattern("EEEE, MMMM d", Locale.US).format(that)
        else -> DateTimeFormatter.ofPattern("MMMM d, yyyy", Locale.US).format(that)
    }
}
/** 61000 is 1:01. */
fun span(ms: Long): String {
    val s = ms.coerceAtLeast(0) / 1000
    return if (s >= 3600) "%d:%02d:%02d".format(Locale.US, s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(Locale.US, s / 60, s % 60)
}
/** The same for the ear. */
fun spoken(ms: Long): String {
    val s = ms.coerceAtLeast(0) / 1000
    fun some(n: Long, what: String) = if (n == 1L) "1 $what" else "$n ${what}s"
    return listOfNotNull((s / 3600).takeIf { it > 0 }?.let { some(it, "hour") }, (s / 60 % 60).takeIf { it > 0 }?.let { some(it, "minute") }, some(s % 60, "second")).joinToString(" ")
}
fun size(bytes: Long): String = when {
    bytes < 1000 -> "$bytes bytes"
    bytes < 1_000_000 -> "${bytes / 1000} KB"
    bytes < 1_000_000_000 -> "%.1f MB".format(Locale.US, bytes / 1e6)
    else -> "%.1f GB".format(Locale.US, bytes / 1e9)
}
fun files(n: Int) = if (n == 1) "1 file" else "$n files"

/** Where the song is by now. */
fun Playing.now(run: Long): Long {
    val at = if (playing) position + (run - at).coerceAtLeast(0) else position
    return if (length > 0) at.coerceIn(0, length) else at.coerceAtLeast(0)
}

/** The same song from another place on, until the PC says where it is. */
fun Playing.from(place: Long, run: Long) = copy(position = place, at = run)

/** Whether a volume key is for the PC. Not while the phone itself has something to turn: its music, a call, or that it rings. */
fun turns(music: Boolean, mode: Int, rings: Boolean) = !music && mode == AudioManager.MODE_NORMAL && !rings

/** By how much a picture is made smaller, so that Android can draw it: its memory counts, and its longer side. */
fun shrink(width: Int, height: Int): Int {
    var k = 1
    while (width.toLong() / k * (height / k) > 16_800_000 || maxOf(width, height) / k > 8192) k *= 2
    return k
}

/** The first page again, with what was already loaded behind it. */
fun merge(old: List<Shot>, page: List<Shot>, more: Boolean): Pair<List<Shot>, Boolean?> {
    if (!more || page.isEmpty()) return page to more
    val from = old.indexOfFirst { it.key == page.last().key }
    // Nothing in common any more: what lies between is not known.
    if (from < 0) return page to true
    val seen = page.mapTo(HashSet()) { it.key }
    // How much there is behind the old ones is as it was.
    return page + old.drop(from + 1).filter { it.key !in seen } to null
}
class Day(val title: String, val files: List<Shot>)
fun days(files: List<Shot>, now: Long, zone: ZoneId = ZoneId.systemDefault()) = files.groupBy { day(it.time, now, zone) }.map { Day(it.key, it.value) }

/** Why a button for the PC cannot be pressed now, or null. `state` is null as long as the PC has not said it. */
fun cannot(what: String, pc: Boolean, can: Set<String>, state: Pc?): String? = when {
    !pc -> "PC is away"
    DO !in can -> "Update the PC"
    state == null -> null
    what == "clip" && "clip" in state.can && !state.clip -> "Nothing to save"
    what !in state.can -> "Switched off"
    else -> null
}

/** Whether what is playing on the PC is shown in the notification shade: while it plays, and for a while after a pause that we saw. */
class Shown {
    private var id: String? = null
    private var played = false
    private var until = 0L
    /** The person has swiped it away. It comes back with the next song or when it plays again. */
    private var swiped = false

    fun see(p: Playing?, now: Long): Boolean {
        if (p == null) { id = null; played = false; until = 0; return false }
        if (p.id != id || (p.playing && !played)) swiped = false
        if (played && !p.playing) until = now + PAUSE
        id = p.id
        played = p.playing
        return !swiped && (p.playing || now < until)
    }
    fun swipe() { swiped = true }
    /** When to look again. */
    fun due(now: Long): Long? = (until - now).takeIf { !played && !swiped && it > 0 }

    companion object { const val PAUSE = 10 * 60_000L }
}

/** The files that go one way, from the first until none is left: that is one notice. `together`: so long after the last one, another still belongs to it. */
class Batch(private val toPc: Boolean, private val together: Long = -1) {
    private val old = HashSet<String>()
    private val mine = LinkedHashMap<String, Transfer>()
    private var number = 0
    private var told = false
    private var last = 0L

    /** `number`: which one it is. */
    class State(val all: List<Transfer>, val number: Int) {
        val over = all.none { it.state == Transfer.State.Waiting || it.state == Transfer.State.Going }
        val done = all.filter { it.state == Transfer.State.Done }
        val failed = all.filter { it.state == Transfer.State.Failed && it.why != "stopped" }
        val current = all.firstOrNull { it.state == Transfer.State.Going } ?: all.first()
        /** Null if that cannot be known. */
        val part: Float? get() {
            if (all.any { it.size < 0 }) return if (all.size == 1) null else done.size / all.size.toFloat()
            val size = all.sumOf { it.size }
            return if (size == 0L) null else all.sumOf { if (it.state == Transfer.State.Done) it.size else it.done.coerceAtMost(it.size) } / size.toFloat()
        }
    }

    /** Null: there is nothing to say. A batch that is over is told once. */
    fun see(all: List<Transfer>, now: Long = 0): State? {
        // The list has the newest first, a batch the order in which they were given.
        val listed = all.filter { it.toPc == toPc }.asReversed()
        val there = listed.mapTo(HashSet()) { it.id }
        old.retainAll(there)
        if (listed.any { it.id !in old && it.id !in mine }) {
            if (told && now - last > together) { old += mine.keys; mine.clear(); number++ }
            told = false
        }
        for (t in listed) if (t.id !in old) mine[t.id] = t
        // One that has ended may not be listed any more, and still counts. What has not ended and is not listed does not go on either.
        mine.values.removeAll { it.id !in there && (it.state == Transfer.State.Waiting || it.state == Transfer.State.Going) }
        if (mine.isEmpty() || told) return null
        val s = State(mine.values.toList(), number)
        if (s.over) { told = true; last = now }
        return s
    }
}

/** Title and text of the notice about files for the PC. */
fun words(s: Batch.State): Pair<String, String?> {
    val one = s.all.singleOrNull()
    return when {
        !s.over -> if (one != null) "Sending ${one.name}" to null else "Sending ${(s.done.size + s.failed.size + 1).coerceAtMost(s.all.size)} of ${s.all.size}" to s.current.name
        s.failed.isNotEmpty() -> (if (one != null) "Not sent" else "${s.failed.size} of ${s.all.size} not sent") to why(s.failed.first().why)
        s.done.isEmpty() -> "Stopped" to null
        else -> (if (s.done.size == 1) "Sent" else "${files(s.done.size)} sent") to s.done.singleOrNull()?.name
    }
}
