package app.mantel.phone

import app.mantel.phone.link.Gift
import app.mantel.phone.link.Pc
import app.mantel.phone.link.Playing
import app.mantel.phone.link.Remote
import app.mantel.phone.link.Shot
import app.mantel.phone.link.Shots
import app.mantel.phone.link.Store
import app.mantel.phone.link.Transfer
import app.mantel.phone.link.Volume

/**
 * The one place where the app gets its remote from. What stands here must know [Mantel.loop] and [Mantel.keep], which is the [Store] for
 * files from the PC. The app calls it on the thread of the loop only.
 */
fun plug(@Suppress("UNUSED_PARAMETER") mantel: Mantel): Remote = Nobody

/** A PC that can do nothing beyond the first version. */
object Nobody : Remote {
    override val can = emptySet<String>()
    override val playing: Playing? = null
    override val cover: ByteArray? = null
    override val volume: Volume? = null
    override val state: Pc? = null
    override val fresh = 0
    override val transfers = emptyList<Transfer>()
    override fun watch(media: Boolean, pc: Boolean) {}
    override fun press(what: String, value: Double?) {}
    override fun act(what: String, id: String?, then: (String?) -> Unit) = then("away")
    override fun shots(before: String?, limit: Int, then: (Shots?, String?) -> Unit) = then(null, "away")
    override fun remove(key: String, then: (String?) -> Unit) = then("away")
    override fun browse(on: Boolean) {}
    override fun thumb(key: String, then: (ByteArray?) -> Unit) = then(null)
    override fun send(gifts: List<Gift>) = gifts.forEach { g -> runCatching { g.open().close() } }
    override fun fetch(shot: Shot, then: (Transfer) -> Unit) = then(Transfer("", shot.name, false, shot.bytes, state = Transfer.State.Failed, why = "away"))
    override fun stop(id: String) {}
}
