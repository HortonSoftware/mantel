package app.mantel.phone.link

import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit

/**
 * The one thread of the desk. `stir` keeps the phone from falling asleep in the middle of something. The door calls it for
 * what is said or heard and for nothing else: some notifications change every second, and most of that is not for the PC.
 */
class Loop(val desk: Desk, private val now: () -> Long, val stir: () -> Unit = {}) {
    private val thread = ScheduledThreadPoolExecutor(1).apply { removeOnCancelPolicy = true }
    private var next: ScheduledFuture<*>? = null
    /** Closes the line that is open. */
    var hangUp: () -> Unit = {}

    fun run(what: (Desk) -> Unit) {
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
