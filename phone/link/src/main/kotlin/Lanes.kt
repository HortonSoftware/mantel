package app.mantel.phone.link

import org.json.JSONObject
import java.io.IOException
import java.net.Socket
import java.security.MessageDigest
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** One more connection, for what would hold up the line. It runs on the thread that the door has for it. */
internal abstract class Lane(protected val far: Far, protected val line: Line, private val raw: Socket) {
    /** When there was last something to be heard or said. */
    @Volatile protected var last = System.nanoTime()
    /** Whether silence means that nobody is there. */
    protected abstract val waits: Boolean
    /** The phone stays awake for it. */
    protected open val file get() = true

    abstract fun run()
    /** From any thread. False: it is too late for that. */
    open fun stop(): Boolean { end(); return true }
    fun end() {
        // This one first: it also ends what somebody is waiting for.
        runCatching { raw.close() }
        line.close()
    }
    /** Every second. */
    fun tick(stir: () -> Unit) {
        if (file) stir()
        if (waits && System.nanoTime() - last > far.dead * 1_000_000) end()
    }
    protected fun moved() { last = System.nanoTime() }
    protected fun word(kind: String, why: String? = null) = line.now(JSONObject().put("kind", kind).apply { if (why != null) put("why", why) })
    /** The PC hangs up when it has read our last word. Doing it first could throw the word away on the way. */
    protected fun goodbye() {
        val end = System.nanoTime() + GOODBYE * 1_000_000
        val rest = ByteArray(16 * 1024)
        runCatching {
            line.timeout(GOODBYE.toInt())
            while (System.nanoTime() < end && line.read(rest, 0, rest.size) > 0) {}
        }
    }
    protected fun full(into: ByteArray, count: Int) {
        var have = 0
        while (have < count) {
            val n = line.read(into, have, count - have)
            if (n < 0) throw IOException("cut off")
            have += n
            moved()
        }
    }

    companion object {
        const val PIECE = 262_144
        /** Ours are smaller, so that a slow network has moved one long before the PC gives up on us. */
        const val OURS = 65_536
        const val GAVE_UP = -1
        const val GOODBYE = 5000L
        /** When a lane breaks, the line says in a moment whether somebody has stopped it or the PC is away. */
        const val GRACE = 500L
        /** Between two words about how far it is. */
        const val TOLD = 250_000_000L
    }
}

/** How far a file is, for the screen, and not more often than somebody can see. */
private class Progress(private val far: Far, private val job: Job) {
    var total = 0L
        private set
    private var told = System.nanoTime()
    fun add(n: Int) {
        total += n
        val now = System.nanoTime()
        if (now - told < Lane.TOLD) return
        told = now
        far.moved(job, total)
    }
}

/** A file from the PC. */
internal class Into(far: Far, line: Line, raw: Socket, private val job: Job, private val store: Store) : Lane(far, line, raw) {
    /** It ends for a reason that the PC gets to know. */
    private class Ends(val why: String) : Exception()

    private val phase = AtomicInteger(GOING)
    override val waits get() = phase.get() != PLACING
    override fun stop(): Boolean {
        if (!phase.compareAndSet(GOING, STOPPED) && phase.get() != STOPPED) return false
        end()
        return true
    }
    private fun <T> kept(what: () -> T): T = try { what() } catch (_: NoRoom) { throw Ends("full") } catch (_: Exception) { throw Ends("failed") }

    override fun run() {
        var slot: Slot? = null
        val so = Progress(far, job)
        fun drop() { slot?.let { runCatching { it.drop() } }; slot = null }
        try {
            val size = job.transfer.size
            val s = kept { store.slot(job.transfer.name, job.type, size) }
            slot = s
            word("go")
            val sum = MessageDigest.getInstance("SHA-256")
            val piece = ByteArray(PIECE)
            while (true) {
                full(piece, 4)
                val n = length(piece)
                if (n == 0) break
                if (n !in 1..PIECE) throw IOException(if (n == GAVE_UP) "given up" else "no piece")
                if (so.total + n > if (size >= 0) size else Far.LARGEST) throw Ends(if (size >= 0) "failed" else "large")
                full(piece, n)
                sum.update(piece, 0, n)
                kept { s.write(piece, 0, n) }
                // Our own disk is not the PC being silent.
                moved()
                so.add(n)
            }
            full(piece, 32)
            if (!MessageDigest.isEqual(piece.copyOf(32), sum.digest())) throw Ends("failed")
            if (!phase.compareAndSet(GOING, PLACING)) throw IOException("stopped")
            val where = kept { s.finish() }
            slot = null
            moved()
            phase.set(OVER)
            far.ended(this, job, null, so.total, where)
            runCatching { word("done") }
            goodbye()
        } catch (e: Ends) {
            drop()
            moved()
            phase.set(OVER)
            far.ended(this, job, e.why, so.total)
            runCatching { word("no", e.why) }
            goodbye()
        } catch (_: IOException) {
            drop()
            end()
            far.left(this)
            Thread.sleep(GRACE)
            far.ended(this, job, "failed", so.total)
        } finally {
            drop()
        }
    }

    private companion object {
        const val GOING = 0
        /** From here on it cannot be stopped: it will have its name at any moment. */
        const val PLACING = 1
        const val STOPPED = 2
        const val OVER = 3
    }
}

/** A file for the PC. */
internal class Out(far: Far, line: Line, raw: Socket, private val job: Job) : Lane(far, line, raw) {
    /** The file cannot be read to its end. */
    private class GivesUp(val why: String) : Exception()

    override val waits get() = true

    override fun run() {
        val from = job.stream!!
        val so = Progress(far, job)
        // The PC may say no while we are still sending. Ends with the socket.
        val said = CompletableFuture<JSONObject?>()
        var all = false
        try {
            word("go")
            thread(name = "lane hears", isDaemon = true) {
                val m = runCatching { line.hear() }.getOrNull()
                said.complete(m)
                // We may be waiting for it to read more, and it will not.
                if (m?.optString("kind") != "done") end()
            }
            val size = job.transfer.size
            val sum = MessageDigest.getInstance("SHA-256")
            val piece = ByteArray(4 + OURS)
            while (!said.isDone) {
                val n = try { from.read(piece, 4, OURS) } catch (_: Exception) { throw GivesUp("failed") }
                if (n < 0) { all = true; break }
                if (n == 0) continue
                if (so.total + n > Far.LARGEST) throw GivesUp("large")
                // The app that it is from was wrong about the size, and the PC would not take it.
                if (size >= 0 && so.total + n > size) throw GivesUp("failed")
                length(piece, n)
                sum.update(piece, 4, n)
                line.send(piece, 4 + n)
                moved()
                so.add(n)
            }
            if (all) line.send(ByteArray(4) + sum.digest(), 36)
            moved()
            end(said.get(), all, so.total)
        } catch (e: GivesUp) {
            runCatching { line.send(ByteArray(4).also { length(it, GAVE_UP) }, 4) }
            far.ended(this, job, e.why, so.total)
            // It hangs up when it has read that.
            runCatching { said.get(GOODBYE, TimeUnit.MILLISECONDS) }
        } catch (_: IOException) {
            // It may have told us why before it hung up.
            end(runCatching { said.get(1, TimeUnit.SECONDS) }.getOrNull(), all, so.total)
        } finally {
            from.quietly()
        }
    }
    private fun end(said: JSONObject?, all: Boolean, total: Long) {
        end()
        when (said?.optString("kind")) {
            "done" -> far.ended(this, job, if (all) null else "failed", total)
            "no" -> far.ended(this, job, Far.why(said), total)
            else -> {
                far.left(this)
                Thread.sleep(GRACE)
                far.ended(this, job, "failed", total)
            }
        }
    }
}

/** The small pictures. Stays open while somebody looks at them. */
internal class Pictures(far: Far, line: Line, raw: Socket) : Lane(far, line, raw) {
    /** Questions without an answer. Only changed on the thread of the loop. */
    @Volatile private var open = 0
    override val waits get() = open > 0
    override val file get() = false

    fun ask(key: String) {
        if (open == 0) moved()
        open++
        line.say(JSONObject().put("kind", "thumb").put("key", key))
    }
    fun answered() { open-- }

    override fun run() {
        try {
            word("go")
            line.write()
            far.ready(this)
            while (true) {
                val m = line.hear() ?: break
                if (m.optString("kind") != "thumb") continue
                val n = m.optInt("bytes", -1)
                if (n !in 0..MOST) throw IOException("too large")
                val jpeg = ByteArray(n)
                full(jpeg, n)
                moved()
                far.thumbed(this, m.optString("key"), jpeg.takeIf { n > 0 })
            }
        } finally {
            far.left(this)
        }
    }

    private companion object { const val MOST = 200_000 }
}

private fun length(b: ByteArray) = b.take(4).fold(0) { n, x -> (n shl 8) or (x.toInt() and 0xff) }
private fun length(b: ByteArray, n: Int) { for (i in 0..3) b[i] = (n ushr (24 - 8 * i)).toByte() }
