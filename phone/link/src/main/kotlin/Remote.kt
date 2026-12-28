package app.mantel.phone.link

import java.io.InputStream

/** What the PC can do since 0.4.0, see docs/PHONE-LINK.md. */
const val MEDIA = "media"
const val DO = "do"
const val SHOTS = "shots"
const val FILES = "files"

/** What is playing on the PC. `at` is [Phone.run] when `position` was true. */
data class Playing(
    val id: String, val title: String, val artist: String, val app: String, val playing: Boolean,
    val position: Long, val length: Long, val at: Long,
    val next: Boolean, val prev: Boolean, val seek: Boolean, val cover: Boolean,
)
data class Volume(val level: Float, val muted: Boolean)
data class Workspace(val id: String, val name: String)
/** The buttons that make sense now. `since`: when the recording began, in milliseconds since 1970. */
data class Pc(val clip: Boolean, val recording: Boolean, val since: Long, val workspaces: List<Workspace>, val can: Set<String>)
/** A saved picture or recording of the PC. */
data class Shot(val key: String, val video: Boolean, val name: String, val time: Long, val width: Int, val height: Int, val bytes: Long, val seconds: Double?)
data class Shots(val files: List<Shot>, val more: Boolean)

/**
 * One file on its way, in either direction. `size` is -1 if nobody knows. `why` is set when it has failed, `where` when it is here: what
 * [Slot.finish] said. `key`: that of the saved picture, if somebody here has asked for it with [Remote.fetch].
 */
data class Transfer(
    val id: String, val name: String, val toPc: Boolean, val size: Long, val done: Long = 0, val state: State = State.Waiting,
    val why: String? = null, val where: String? = null, val key: String? = null,
) {
    enum class State { Waiting, Going, Done, Failed }
}
/** Something to send. It is opened once and right away, because the right to read it ends with the screen that got it, and always closed. */
class Gift(val name: String, val type: String, val size: Long, val open: () -> InputStream)

/** Where a file from the PC goes. Nothing shows under its name before `finish`, which says where it is. */
interface Slot {
    fun write(bytes: ByteArray, from: Int, count: Int)
    fun finish(): String
    fun drop()
}

/** What the lanes need from Android. */
interface Store {
    /** Throws [NoRoom] if it does not fit. */
    fun slot(name: String, type: String, size: Long): Slot
}
class NoRoom : java.io.IOException()

/**
 * All that a screen, a tile or a notice may want of the PC. [Desk] and the lanes fill it. Every state is replaced and never changed, so any
 * thread may read it; after each change [Phone.changed] is called. Everything may be called from any thread. Each `then` comes once, on the
 * thread of the loop, also if the PC goes away or never answers.
 */
interface Remote {
    /** The words of the PC, or empty while it is away. */
    val can: Set<String>
    val playing: Playing?
    /** JPEG, of the song that is playing. */
    val cover: ByteArray?
    val volume: Volume?
    val state: Pc?
    /** Goes up when the PC has other pictures and recordings. */
    val fresh: Int
    /** Those that go on, and the last 400 that have ended, the newest first. */
    val transfers: List<Transfer>

    /** Holds until something else is said, also when the PC comes back. So does [browse]. */
    fun watch(media: Boolean, pc: Boolean)
    fun press(what: String, value: Double? = null)
    /** `then` gets null if it was done, or else one of the words for why not. */
    fun act(what: String, id: String? = null, then: (String?) -> Unit)
    fun shots(before: String?, limit: Int, then: (Shots?, String?) -> Unit)
    fun remove(key: String, then: (String?) -> Unit)
    fun browse(on: Boolean)
    /** Small picture as JPEG, or null. */
    fun thumb(key: String, then: (ByteArray?) -> Unit)
    fun send(gifts: List<Gift>)
    /** `to`: where it goes, if not to the other files from the PC. `then` hears how it ended; until then it is one of [transfers]. */
    fun fetch(shot: Shot, to: Store? = null, then: (Transfer) -> Unit)
    fun stop(id: String)
}
