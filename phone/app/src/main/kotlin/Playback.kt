package app.mantel.phone

import android.app.Notification
import android.app.PendingIntent
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import app.mantel.phone.link.MEDIA
import app.mantel.phone.link.Playing

/**
 * What is playing on the PC, in the notification shade. Only used on the main thread.
 *
 * The session is never made active. Android gives the volume keys, the buttons of a headset and the display of a car to active ones only, so
 * those stay with the music of the phone. The notice has the session by its token and works all the same. No sound is ever played here.
 */
class Playback(private val mantel: Mantel) {
    /** Everything that can be seen, so that nothing is told again without a reason. */
    private data class Told(val p: Playing, val cover: ByteArray?, val pc: String?) {
        override fun equals(other: Any?) = other is Told && p == other.p && cover === other.cover && pc == other.pc
        override fun hashCode() = p.hashCode()
    }
    private val main = Handler(Looper.getMainLooper())
    private val shown = Shown()
    private val later = Runnable(::update)
    private var session: MediaSession? = null
    private var told: Told? = null
    private var art: Pair<ByteArray, Bitmap?>? = null

    fun update() {
        main.removeCallbacks(later)
        val r = mantel.remote
        // While the screen is off nobody tells us, so nothing is known.
        if (!mantel.lit) return hide()
        val now = mantel.run()
        val p = r.playing.takeIf { MEDIA in r.can }
        val see = shown.see(p, now)
        if (p == null || !see || !mantel.prefs.media) return hide()
        shown.due(now)?.let { main.postDelayed(later, it) }
        val new = Told(p, r.cover, mantel.loop.desk.pc)
        if (new == told) return
        told = new
        show(new)
    }
    fun swiped() { shown.swipe(); hide() }

    private fun hide() {
        if (told == null) return
        told = null
        mantel.notifications.cancel(PLAYING, 1)
        session?.release()
        session = null
    }
    private fun show(t: Told) {
        val p = t.p
        val s = session ?: MediaSession(mantel, "mantel").also { it.setCallback(pressed, main); session = it }
        val cover = t.cover?.let { c -> art?.takeIf { it.first === c }?.second ?: runCatching { BitmapFactory.decodeByteArray(c, 0, c.size) }.getOrNull().also { b -> art = c to b } }
        s.setMetadata(
            MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, p.title).putString(MediaMetadata.METADATA_KEY_ARTIST, p.artist.ifEmpty { p.app })
                .putLong(MediaMetadata.METADATA_KEY_DURATION, if (p.length > 0) p.length else -1).putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover).build(),
        )
        s.setPlaybackState(state(p))
        val open = PendingIntent.getActivity(mantel, 0, Intent(mantel, Screen::class.java), PendingIntent.FLAG_IMMUTABLE)
        val away = PendingIntent.getBroadcast(mantel, 0, Intent(Mantel.SWIPED).setPackage(mantel.packageName), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(mantel, PLAYING).setSmallIcon(R.drawable.sign).setContentTitle(p.title).setContentText(p.artist.ifEmpty { p.app })
            .setSubText(t.pc).setLargeIcon(cover).setContentIntent(open).setDeleteIntent(away).setShowWhen(false).setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_TRANSPORT).setStyle(Notification.MediaStyle().setMediaSession(s.sessionToken))
        mantel.notifications.notify(PLAYING, 1, n.build())
    }

    private val pressed = object : MediaSession.Callback() {
        override fun onPlay() = toggle(true)
        override fun onPause() = toggle(false)
        override fun onSkipToNext() = press("next")
        override fun onSkipToPrevious() = press("prev")
        override fun onSeekTo(to: Long) = press("seek", to.toDouble())
        // From a headset, if Android should ever send one here all the same.
        override fun onMediaButtonEvent(i: Intent) = true
    }
    /** The PC only knows "the other way", so a press that comes late must not do the opposite. */
    private fun toggle(play: Boolean) { if (mantel.remote.playing?.playing == !play) press("toggle") }
    private fun press(what: String, value: Double? = null) = mantel.ask { it.press(what, value) }

    companion object {
        const val PLAYING = "playing"
        fun state(p: Playing): PlaybackState {
            var can = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE
            if (p.next) can = can or PlaybackState.ACTION_SKIP_TO_NEXT
            if (p.prev) can = can or PlaybackState.ACTION_SKIP_TO_PREVIOUS
            if (p.seek && p.length > 0) can = can or PlaybackState.ACTION_SEEK_TO
            return PlaybackState.Builder().setActions(can)
                .setState(if (p.playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED, p.position, if (p.playing) 1f else 0f, p.at).build()
        }
    }
}
