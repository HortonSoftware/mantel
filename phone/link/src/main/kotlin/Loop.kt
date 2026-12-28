package app.mantel.phone.link

import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit

/**
 * The one thread of the desk. `stir` keeps the phone from falling asleep in the middle of something. The door calls it for
 * what is said or heard, and every second while a file is going, and for nothing else: some notifications change every second,
 * and most of that is not for the PC.
 *
 * All of it together: `Loop(Desk(phone, record, store), phone::run, stir)`, then `Door(loop, …)`, and [Desk.remote] is for the screens.
 */
class Loop(val desk: Desk, private val now: () -> Long, val stir: () -> Unit = {}) {
    private val thread = ScheduledThreadPoolExecutor(1).apply { removeOnCancelPolicy = true }
    private var next: ScheduledFuture<*>? = null
    /** Closes the line that is open. */
    var hangUp: () -> Unit = {}

    init { desk.far.run = { f -> take { f() } } }

    fun run(what: (Desk) -> Unit) { take(what) }
    /** False: it has been stopped. */
    internal fun take(what: (Desk) -> Unit) = runCatching {
        thread.execute {
            what(desk)
            wind()
        }
    }.isSuccess
    private fun wind() {
        next?.cancel(false)
        val due = desk.due() ?: return
        next = thread.schedule({
            if (desk.tick()) hangUp()
            // Not at once again if the line takes a moment to end.
            else wind()
        }, (due - now()).coerceAtLeast(1), TimeUnit.MILLISECONDS)
    }
    fun stop() {
        // Whoever still waits for something is told.
        runCatching { thread.submit(Runnable { desk.closed() }).get(2, TimeUnit.SECONDS) }
        thread.shutdownNow()
    }
}
