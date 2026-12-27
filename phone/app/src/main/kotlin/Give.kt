package app.mantel.phone

import android.annotation.SuppressLint
import android.app.Activity
import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

/** "Mantel" in the share menu: the text goes to the PC. Nothing is to be seen of it but what Android says at the end. */
class Give : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        // Not once more if Android puts it up again.
        if (state == null && intent.action == Intent.ACTION_SEND) {
            val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
            (application as Mantel).loop.run { it.give(text, false) }
        }
        finish()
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
            state = if ((application as Mantel).loop.desk.pc != null) Tile.STATE_INACTIVE else Tile.STATE_UNAVAILABLE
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
