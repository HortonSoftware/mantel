package app.mantel.phone

import android.annotation.SuppressLint
import android.app.Activity
import android.app.PendingIntent
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.provider.OpenableColumns
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.view.WindowManager
import app.mantel.phone.link.FILES
import app.mantel.phone.link.Gift

/** "Mantel" in the share menu: files and text go to the PC. Nothing is to be seen of it but a notice. */
class Give : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        // It is only there because the right to read the files ends with it. What is below can be used meanwhile.
        window.addFlags(WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE)
        // Not once more if Android puts it up again.
        if (state != null) return finish()
        val mantel = application as Mantel
        val files = streams(intent, packageName)
        val stream = intent.hasExtra(Intent.EXTRA_STREAM)
        if (files.isEmpty()) {
            val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
            if (stream) mantel.toast("That cannot be sent") else mantel.loop.run { it.give(text, false) }
            return finish()
        }
        val word = when {
            mantel.loop.desk.pc == null -> "away"
            FILES !in mantel.remote.can -> "old"
            else -> null
        }
        if (word != null) { mantel.toast(why(word)); return finish() }
        if (files.size > MOST) mantel.toast("Only the first $MOST")
        val end = CancellationSignal()
        // Whatever still hangs in the other app, there is nothing to wait for here.
        end.setOnCancelListener { mantel.main.post(::finish) }
        mantel.notes.started(files(files.size.coerceAtMost(MOST)), end)
        val late = Runnable { if (mantel.notes.opened(end)) { end.cancel(); mantel.notes.failed("gone") } }
        mantel.main.postDelayed(late, LONGEST)
        val type = intent.type
        // Some come from a cloud first, and that takes a while.
        mantel.opening.execute {
            val gifts = files.take(MOST).mapNotNull { if (end.isCanceled) null else gift(contentResolver, it, type, end) }
            mantel.main.post {
                mantel.main.removeCallbacks(late)
                when {
                    // Stopped, or it took too long. Both have been said.
                    !mantel.notes.opened(end) -> mantel.opening.execute { gifts.forEach { g -> runCatching { g.open().close() } } }
                    gifts.isEmpty() -> mantel.notes.failed("gone")
                    else -> {
                        if (gifts.size < files.size.coerceAtMost(MOST)) mantel.toast("Some of them could not be opened")
                        mantel.ask { it.send(gifts) }
                    }
                }
                finish()
            }
        }
    }

    companion object {
        /** So many may wait in line. */
        const val MOST = 200
        /** An app that has not handed over its files by then never will. */
        const val LONGEST = 5 * 60_000L

        /** Never a file of ours: an app could name one that it may not read itself. */
        fun streams(i: Intent, own: String): List<Uri> = runCatching {
            when (i.action) {
                Intent.ACTION_SEND -> listOfNotNull(i.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java))
                Intent.ACTION_SEND_MULTIPLE -> i.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java).orEmpty().filterNotNull()
                else -> emptyList()
            }.filter { it.scheme == "content" && it.authority?.substringAfterLast('@')?.startsWith(own) == false }.distinct()
        }.getOrDefault(emptyList())

        /** Opens it now, while we may. Null: it is gone, or not for us. */
        fun gift(from: ContentResolver, uri: Uri, said: String?, end: CancellationSignal? = null): Gift? = runCatching {
            var name: String? = null
            var size = -1L
            runCatching {
                from.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null, end)?.use { c ->
                    if (c.moveToFirst()) {
                        name = c.getColumnIndex(OpenableColumns.DISPLAY_NAME).takeIf { it >= 0 }?.let(c::getString)
                        size = c.getColumnIndex(OpenableColumns.SIZE).takeIf { it >= 0 && !c.isNull(it) }?.let(c::getLong) ?: -1
                    }
                }
            }
            val type = from.getType(uri) ?: said ?: Keep.ANY
            // What the file itself says counts more than what an app has written into a list.
            val file = runCatching { from.openAssetFileDescriptor(uri, "r", end) }.getOrNull()
            if (end?.isCanceled == true) { file?.close(); return null }
            val stream = file?.createInputStream() ?: from.openInputStream(uri) ?: return null
            if (file != null) size = file.length
            Gift(name?.ifBlank { null } ?: uri.lastPathSegment?.substringAfterLast('/')?.ifBlank { null } ?: "file", type, if (size < 0) -1 else size) { stream }
        }.getOrNull()
    }
}

/** What was copied goes to the PC. Android only lets an app that is in front read it, so this is, for a moment. */
class GiveCopied : Activity() {
    private var done = false
    override fun onWindowFocusChanged(on: Boolean) {
        super.onWindowFocusChanged(on)
        if (!on || done) return
        done = true
        val mantel = application as Mantel
        val clip = mantel.copied()
        mantel.loop.run { it.give(clip?.first, clip?.second ?: false) }
        finish()
    }
}

/** The same from the quick settings. */
class CopyTile : TileService() {
    override fun onStartListening() {
        qsTile?.apply {
            val pc = (application as Mantel).loop.desk.pc
            state = if (pc != null) Tile.STATE_INACTIVE else Tile.STATE_UNAVAILABLE
            subtitle = if (pc == null) cannot("", false, emptySet(), null) else null
            updateTile()
        }
    }
    override fun onClick() {
        // What was copied is nobody's business while the phone is locked.
        if (isLocked) unlockAndRun(::open) else open()
    }
    @SuppressLint("StartActivityAndCollapseDeprecated")
    private fun open() {
        val i = Intent(this, GiveCopied::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Build.VERSION.SDK_INT >= 34) startActivityAndCollapse(PendingIntent.getActivity(this, 1, i, PendingIntent.FLAG_IMMUTABLE))
        else @Suppress("DEPRECATION") startActivityAndCollapse(i)
    }
}

/** A tile that presses something on the PC, and says below its name why it cannot. */
abstract class PcTile(private val what: String, private val done: String) : TileService() {
    private val mantel get() = application as Mantel
    private var busy = false

    override fun onStartListening() {
        // The PC only says which buttons make sense while somebody wants to know.
        mantel.tiles += this
        mantel.watch()
        show()
    }
    override fun onStopListening() {
        mantel.tiles -= this
        mantel.watch()
        busy = false
    }
    override fun onDestroy() { mantel.tiles -= this; super.onDestroy() }
    fun show() {
        if (busy) return
        val r = mantel.remote
        val no = cannot(what, mantel.loop.desk.pc != null, r.can, r.state)
        put(no, if (no == null) Tile.STATE_INACTIVE else Tile.STATE_UNAVAILABLE)
    }
    private fun put(words: String?, how: Int) = qsTile?.run { subtitle = words; state = how; updateTile() }
    override fun onClick() {
        if (busy) return
        busy = true
        put(null, Tile.STATE_ACTIVE)
        val end = Runnable { busy = false; show() }
        // In case no answer comes at all.
        mantel.main.postDelayed(end, 10_000)
        mantel.ask { r ->
            r.act(what) { no ->
                mantel.main.post {
                    mantel.main.removeCallbacks(end)
                    put(if (no == null) done else "Not done", Tile.STATE_INACTIVE)
                    // Two words are not enough for a reason.
                    if (no != null) mantel.toast(why(no))
                    mantel.main.postDelayed(end, 2500)
                }
            }
        }
    }
}
class ClipTile : PcTile("clip", "Saved")
class LockTile : PcTile("lock", "Locked")
