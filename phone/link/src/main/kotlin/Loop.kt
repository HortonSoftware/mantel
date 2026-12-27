package app.mantel.phone.link

import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit

/** The one thread of the desk. `stir` keeps the phone from falling asleep in the middle of something. */
class Loop(val desk: Desk, private val now: () -> Long, private val stir: () -> Unit = {}) {
    private val thread = ScheduledThreadPoolExecutor(1).apply { removeOnCancelPolicy = true }
    private var next: ScheduledFuture<*>? = null
    /** Closes the line that is open. */
    var hangUp: () -> Unit = {}

    fun run(what: (Desk) -> Unit) {
        stir()
        runCatching {
            thread.execute {
                what(desk)
                wind()
            }
        }
    }
    private fun wind() {
        next?.cancel(false)
        val due = desk.due() ?: return
        next = thread.schedule({
            if (desk.tick()) hangUp()
            // Not at once again if the line takes a moment to end.
            else wind()
        }, (due - now()).coerceAtLeast(1), TimeUnit.MILLISECONDS)
    }
    fun stop() { thread.shutdownNow() }
}
