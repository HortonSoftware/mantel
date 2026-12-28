package app.mantel.phone

import android.app.Notification
import android.app.NotificationManager
import android.app.Service
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import app.mantel.phone.link.Seen
import app.mantel.phone.link.site

/** Android tells it about every notification. What it hides, such as codes for signing in, stays hidden. */
class Listener : NotificationListenerService() {
    private val mantel get() = application as Mantel
    private val names = HashMap<String, String>()

    override fun onListenerConnected() {
        mantel.listener = this
        val all = runCatching { activeNotifications }.getOrNull().orEmpty().mapNotNull { seen(it, currentRanking) }
        mantel.loop.run { it.listening(all) }
        mantel.settle()
    }
    override fun onListenerDisconnected() {
        gone()
        // Android lets go now and then. If the person has taken the access away, this does nothing.
        requestRebind(ComponentName(this, Listener::class.java))
    }
    override fun onDestroy() {
        gone()
        super.onDestroy()
    }
    private fun gone() {
        if (mantel.listener !== this) return
        mantel.listener = null
        mantel.loop.run { it.listening(null) }
        mantel.settle()
    }
    override fun onNotificationPosted(n: StatusBarNotification, ranking: RankingMap) {
        seen(n, ranking)?.let { s -> mantel.loop.run { it.posted(s) } }
    }
    override fun onNotificationRemoved(n: StatusBarNotification, ranking: RankingMap, reason: Int) {
        val key = n.key
        mantel.loop.run { it.removed(key) }
    }

    /** Presses a button of one that is still there. */
    fun press(key: String, act: String, text: String?): String {
        val s = getActiveNotifications(arrayOf(key))?.firstOrNull() ?: return "missing"
        val f = Buttons.of(s).firstOrNull { it.act.id == act } ?: return "newer"
        return if (Buttons.press(this, f, text)) "done" else "refused"
    }

    /** Only what matters. None: an app may put anything into a notification, also what cannot be read. */
    internal fun seen(s: StatusBarNotification, ranking: RankingMap?): Seen? = runCatching {
        val n = s.notification
        val x = n.extras
        val own = s.packageName == packageName
        val trial = if (own && n.channelId == Mantel.TEST) s.tag else null
        val flags = n.flags
        val goesOn = flags and (Notification.FLAG_ONGOING_EVENT or Notification.FLAG_FOREGROUND_SERVICE) != 0 ||
            n.category == Notification.CATEGORY_TRANSPORT || x.containsKey(Notification.EXTRA_MEDIA_SESSION)
        val (lines, mine) = Buttons.lines(n)
        val rank = Ranking().takeIf { ranking?.getRanking(s.key, it) == true }
        fun words(vararg which: String) = which.firstNotNullOfOrNull { k -> x.getCharSequence(k)?.toString()?.trim()?.ifEmpty { null } }
        Seen(
            key = s.key,
            pkg = s.packageName,
            app = names.getOrPut(s.packageName) { called(s.packageName) },
            title = words(Notification.EXTRA_TITLE, Notification.EXTRA_TITLE_BIG).orEmpty().take(MOST),
            text = (words(Notification.EXTRA_BIG_TEXT, Notification.EXTRA_TEXT) ?: x.getCharSequenceArray(Notification.EXTRA_TEXT_LINES)?.joinToString("\n").orEmpty()).take(MOST),
            posted = s.postTime,
            group = if (s.isGroup) s.groupKey else null,
            summary = flags and Notification.FLAG_GROUP_SUMMARY != 0,
            clearable = s.isClearable,
            leftOut = goesOn || system(s) || (own && trial == null),
            quiet = rank != null && (rank.importance < NotificationManager.IMPORTANCE_DEFAULT || !rank.matchesInterruptionFilter()),
            // What the person has just written is no news either.
            once = mine || flags and Notification.FLAG_ONLY_ALERT_ONCE != 0,
            trial = trial,
            acts = if (goesOn) emptyList() else Buttons.of(s).map { it.act },
            lines = lines,
            site = site(s.packageName, s.tag),
            stays = flags and Notification.FLAG_AUTO_CANCEL == 0,
        )
    }.getOrNull()
    /** Of the phone itself and not of an app. Those have small numbers. */
    private fun system(s: StatusBarNotification) = s.packageName == "android" || s.packageName == "com.android.systemui" || s.uid % 100_000 < 10_000
    private fun called(pkg: String) = try {
        packageManager.run { getApplicationLabel(getApplicationInfo(pkg, PackageManager.ApplicationInfoFlags.of(0))).toString() }
    } catch (_: PackageManager.NameNotFoundException) { pkg }

    private companion object { const val MOST = 4000 }
}

/** Android lets a service that is seen work on while the phone sleeps. It does nothing else. */
class Stay : Service() {
    override fun onBind(i: Intent?) = null
    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        val n = Notification.Builder(this, Mantel.STAY).setSmallIcon(R.drawable.sign).setContentTitle("Ready for the PC").setOngoing(true)
            .setContentIntent(android.app.PendingIntent.getActivity(this, 0, Intent(this, Screen::class.java), android.app.PendingIntent.FLAG_IMMUTABLE))
        // Android may say no even now. Then the listener goes on without it.
        try {
            startForeground(1, n.build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (_: IllegalStateException) {
            stopSelf()
        } catch (_: SecurityException) {
            stopSelf()
        }
        (application as Mantel).run { if (wanted()) stay = this@Stay else stopSelf() }
        return START_NOT_STICKY
    }
    override fun onDestroy() {
        (application as Mantel).stay = null
        super.onDestroy()
    }
}
