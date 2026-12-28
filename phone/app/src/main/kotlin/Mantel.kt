package app.mantel.phone

import android.app.Application
import android.app.ForegroundServiceStartNotAllowedException
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.SharedPreferences
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.PersistableBundle
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.system.Os
import android.system.OsConstants
import android.widget.Toast
import app.mantel.phone.link.Desk
import app.mantel.phone.link.Door
import app.mantel.phone.link.Loop
import app.mantel.phone.link.PORT
import app.mantel.phone.link.Phone
import app.mantel.phone.link.Pin
import app.mantel.phone.link.Pins
import app.mantel.phone.link.Record
import app.mantel.phone.link.Remote
import app.mantel.phone.link.Shot
import app.mantel.phone.link.Transfer
import java.io.File
import java.net.Inet4Address
import java.net.NetworkInterface
import java.net.Socket
import java.util.UUID
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/** Everything that is there once. The screen and the listener come and go. */
class Mantel : Application(), Phone {
    private val power by lazy { getSystemService(PowerManager::class.java) }
    val notifications: NotificationManager by lazy { getSystemService(NotificationManager::class.java) }
    private val wake by lazy { power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mantel:link").apply { setReferenceCounted(false) } }
    val main = Handler(Looper.getMainLooper())
    /** For what may take a while: the key store, opening the door. */
    val work: ExecutorService = Executors.newSingleThreadExecutor()
    /** Files from the share menu are opened here. One that comes from a cloud holds up nothing else. */
    val opening: ExecutorService = Executors.newCachedThreadPool()

    /** Set while Android tells us about notifications. */
    @Volatile var listener: Listener? = null
    /** Set while it runs. Only used on the main thread. */
    var stay: Stay? = null
    /** Set while somebody looks. Only used on the main thread. */
    var screen: (() -> Unit)? = null
    @Volatile var trouble: String? = null
        private set
    @Volatile var door: Door? = null
        private set

    val pins = object : Pins {
        private val kept by lazy { getSharedPreferences("pairing", Context.MODE_PRIVATE) }
        override fun read() = kept.getString("print", null)?.let { Pin(it, kept.getString("name", null) ?: "PC") }
        override fun write(pin: Pin?) {
            kept.edit().putString("print", pin?.print).putString("name", pin?.name).commit()
            main.post(::settle)
        }
    }
    // Long enough for the network and Android to do their part, and it ends by itself.
    val loop by lazy { Loop(Desk(this, Record(File(filesDir, "record.jsonl"), System::currentTimeMillis)), ::run, stir = { wake.acquire(3000) }) }

    val prefs by lazy { Prefs(getSharedPreferences("settings", Context.MODE_PRIVATE)) }
    val keep by lazy { Keep(this) }
    /** What the PC can do, see [plug]. Its answers and all that is asked of it are on the thread of the loop. */
    val remote: Remote by lazy { plug(this) }
    val notes by lazy { Notes(this) }
    val playback by lazy { Playback(this) }
    /** Those that can be seen right now. Only used on the main thread. */
    val tiles = LinkedHashSet<PcTile>()
    var lit = true
        private set
    private var watched: Triple<Boolean, Boolean, Boolean>? = null

    fun ask(what: (Remote) -> Unit) = loop.run { what(remote) }
    /** Tells the PC what we want to hear: about music while the screen is on, about the rest while somebody looks at it. */
    fun watch() {
        val pc = screen != null || tiles.isNotEmpty()
        // The third is for a PC that has come back and knows nothing of it.
        val now = Triple(lit && (prefs.media || screen != null), lit && pc, remote.can.isNotEmpty())
        if (now == watched) return
        watched = now
        ask { it.watch(now.first, now.second) }
    }
    /** Brings a file of the PC. `look`: not to the pictures of the phone. `then` comes on the main thread, perhaps more than once. */
    fun fetch(shot: Shot, look: Boolean, then: (Transfer) -> Unit) {
        val want = keep.want(shot, look)
        ask { r ->
            r.fetch(shot) { t ->
                if (t.state == Transfer.State.Done || t.state == Transfer.State.Failed) {
                    val strays = keep.met(want, t.where)
                    if (strays.isNotEmpty()) main.post { notes.arrived(strays) }
                }
                main.post { then(t) }
            }
        }
    }
    fun toast(words: String) { main.post { Toast.makeText(this, words, Toast.LENGTH_SHORT).show() } }

    override fun onCreate() {
        super.onCreate()
        lit = power.isInteractive
        work.execute { runCatching { keep.tidy() } }
        notifications.createNotificationChannels(
            listOf(
                NotificationChannel(STAY, "Connection", NotificationManager.IMPORTANCE_MIN).apply { setShowBadge(false) },
                NotificationChannel(TEST, "Test", NotificationManager.IMPORTANCE_MIN).apply { setShowBadge(false) },
                NotificationChannel(RING, "Ringing", NotificationManager.IMPORTANCE_HIGH).apply {
                    // As loud as the alarm clock, which also rings when the phone is silent.
                    val sound = RingtoneManager.getActualDefaultRingtoneUri(this@Mantel, RingtoneManager.TYPE_ALARM) ?: Settings.System.DEFAULT_ALARM_ALERT_URI
                    setSound(sound, AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
                    vibrationPattern = longArrayOf(0, 600, 400)
                    setShowBadge(false)
                },
                NotificationChannel(Playback.PLAYING, "Playing on the PC", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) },
                NotificationChannel(Notes.FILES, "Files for the PC", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) },
                NotificationChannel(Notes.CAME, "Files from the PC", NotificationManager.IMPORTANCE_DEFAULT).apply { setSound(null, null) },
            ),
        )
        val idle = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                loop.run { it.idle() }
                if (lit != power.isInteractive) {
                    lit = !lit
                    watch()
                    playback.update()
                }
            }
        }
        val which = IntentFilter().apply {
            addAction(PowerManager.ACTION_DEVICE_IDLE_MODE_CHANGED)
            addAction(PowerManager.ACTION_DEVICE_LIGHT_IDLE_MODE_CHANGED)
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_SCREEN_ON)
        }
        registerReceiver(idle, which, RECEIVER_NOT_EXPORTED)
        val quiet = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) = when (i.action) {
                STOP -> notes.stop()
                SWIPED -> playback.swiped()
                else -> loop.run { it.silence() }
            }
        }
        registerReceiver(quiet, IntentFilter(QUIET).apply { addAction(STOP); addAction(SWIPED) }, RECEIVER_NOT_EXPORTED)
        settle()
    }

    /** Listens for the PC if there is one, and stays. Called whenever something about that may be different. */
    fun settle() {
        val paired = pins.read() != null
        if (paired) work.execute(::open)
        if (!wanted()) {
            // One that is only just starting looks for itself. Android ends an app that stops it before it is up.
            stay?.stopSelf()
        } else if (stay == null) {
            // Not from the background, unless the person allows us to work there. Then the next look at the screen does it.
            try { startForegroundService(Intent(this, Stay::class.java)) } catch (_: ForegroundServiceStartNotAllowedException) {}
        }
        changed()
    }
    fun wanted() = pins.read() != null && listener != null
    private fun open() {
        trouble = try {
            val d = door ?: run {
                val (keys, certificate) = Key.get()
                Door(loop, pins, name, keys, certificate, ::changed, ::tune).also { door = it }
            }
            d.open(PORT)
            null
        } catch (e: Exception) {
            // Only what kind it is. Nothing of ours goes into a log.
            "Cannot listen for the PC (${e.javaClass.simpleName})"
        }
        changed()
    }
    fun pair() = work.execute {
        open()
        if (trouble == null) door?.pair()
    }
    /** After the person has let us into the network: what was opened before may not know. */
    fun again() = work.execute {
        val was = door?.open == true
        door?.close()
        if (was) open()
    }
    fun forget() { door?.forget() ?: pins.write(null) }

    /** What was said and never arrived ends the line, and not only after a quarter of an hour. */
    private fun tune(s: Socket) {
        runCatching {
            ParcelFileDescriptor.fromSocket(s).use { Os.setsockoptInt(it.fileDescriptor, OsConstants.IPPROTO_TCP, OsConstants.TCP_USER_TIMEOUT, 30_000) }
        }
    }

    // What the desk needs.

    override val name: String by lazy {
        (Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL).filter { !it.isISOControl() }.take(60).ifBlank { "Phone" }
    }
    override fun addresses() = near().map { "$it:$PORT" }
    /** Our addresses in a home or private network. Those that a phone company gives are of no use to a PC. */
    fun near(): List<String> = runCatching {
        NetworkInterface.getNetworkInterfaces().asSequence()
            .filter { it.isUp && !it.isLoopback && NOT_THESE.none(it.name::startsWith) }
            .flatMap { it.inetAddresses.asSequence() }
            .filter { it is Inet4Address && !it.isLinkLocalAddress && Door.near(it) }
            .mapNotNull { it.hostAddress }.distinct().toList()
    }.getOrDefault(emptyList())
    override fun unrestricted() = power.isIgnoringBatteryOptimizations(packageName)
    override fun state() = when {
        power.isDeviceIdleMode -> "deep_idle"
        power.isDeviceLightIdleMode -> "light_idle"
        !power.isInteractive -> "screen_off"
        else -> "awake"
    }
    override fun cancel(keys: List<String>) = keys.forEach { k -> runCatching { listener?.cancelNotification(k) } }
    override fun trial(): Boolean {
        if (!notifications.areNotificationsEnabled()) return false
        for (which in TRIALS) {
            val n = Notification.Builder(this, TEST).setSmallIcon(R.drawable.sign).setContentTitle("Test").setGroup(which).setTimeoutAfter(60_000)
            notifications.notify(which, 1, n.build())
        }
        return true
    }
    override fun endTrial() = TRIALS.forEach { notifications.cancel(it, 1) }
    override val life = UUID.randomUUID().toString()
    override fun press(key: String, act: String, text: String?) = runCatching { listener?.press(key, act, text) }.getOrNull() ?: "refused"

    private val enough = Runnable { loop.run { it.silence() } }
    // Handlers stand still while the phone sleeps, and it must not ring for ever.
    private val ringing by lazy { power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mantel:ring").apply { setReferenceCounted(false) } }
    override fun ring(on: Boolean): Boolean {
        main.removeCallbacks(enough)
        if (!on) {
            notifications.cancel(RING, 1)
            if (ringing.isHeld) ringing.release()
            return true
        }
        if (!mayRing()) return false
        val stop = PendingIntent.getBroadcast(this, 0, Intent(QUIET).setPackage(packageName), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(this, RING).setSmallIcon(R.drawable.sign).setContentTitle("The PC is looking for this phone")
            .setCategory(Notification.CATEGORY_ALARM).setVisibility(Notification.VISIBILITY_PUBLIC).setContentIntent(stop).setDeleteIntent(stop)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build()).setTimeoutAfter(RINGS + 5000).build()
        // Again and again, until it is gone.
        n.flags = n.flags or Notification.FLAG_INSISTENT
        ringing.acquire(RINGS + 5000)
        notifications.notify(RING, 1, n)
        main.postDelayed(enough, RINGS)
        return true
    }
    private fun mayRing() = notifications.areNotificationsEnabled() && notifications.getNotificationChannel(RING)?.importance != NotificationManager.IMPORTANCE_NONE

    private val clipboard by lazy { getSystemService(ClipboardManager::class.java) }
    override fun copy(text: String, secret: Boolean) = runCatching {
        val clip = ClipData.newPlainText("Mantel", text)
        if (secret) clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        clipboard.setPrimaryClip(clip)
    }.isSuccess
    /** Only works while something of ours is in front. None: no text. */
    fun copied(): Pair<String, Boolean>? {
        val clip = runCatching { clipboard.primaryClip }.getOrNull()?.takeIf { it.itemCount > 0 } ?: return null
        val text = clip.getItemAt(0).text?.toString()?.ifEmpty { null } ?: return null
        return text to (clip.description.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) ?: false)
    }
    override fun given(how: String) {
        val words = when (how) {
            "done" -> "Copied to the PC"
            "away" -> "The PC is not connected"
            "old" -> "Mantel on the PC is too old for that"
            "empty" -> "No text is copied"
            "long" -> "That is too long"
            else -> "The PC did not take it"
        }
        toast(words)
    }

    override fun run() = SystemClock.elapsedRealtime()
    private val coming = AtomicBoolean()
    /** Often many times in a row, and then only looked at once. */
    override fun changed() {
        if (!coming.compareAndSet(false, true)) return
        main.post {
            coming.set(false)
            watch()
            playback.update()
            notes.update()
            tiles.forEach(PcTile::show)
            screen?.invoke()
        }
    }
    override fun forgotten() {
        pins.write(null)
        door?.hangUp()
    }

    fun mayListen() = notifications.isNotificationListenerAccessGranted(ComponentName(this, Listener::class.java))

    companion object {
        const val STAY = "stay"
        const val TEST = "test"
        const val RING = "ring"
        /** Somebody has found the phone. */
        const val QUIET = "app.mantel.phone.QUIET"
        /** Somebody has stopped the files that go to the PC, or does not want to see what is playing. */
        const val STOP = "app.mantel.phone.STOP"
        const val SWIPED = "app.mantel.phone.SWIPED"
        /** So long it rings at most. */
        const val RINGS = 120_000L
        /** Which side dismisses it. */
        val TRIALS = listOf("here", "there")
        private val NOT_THESE = listOf("rmnet", "ccmni", "v4-", "dummy")
    }
}

/** What the person has chosen. */
class Prefs(private val kept: SharedPreferences) {
    /** What is playing on the PC, in the notification shade. */
    var media: Boolean
        get() = kept.getBoolean("media", true)
        set(on) = kept.edit().putBoolean("media", on).apply()
    /** The volume keys turn the PC while the app is in front. */
    var keys: Boolean
        get() = kept.getBoolean("keys", true)
        set(on) = kept.edit().putBoolean("keys", on).apply()
}
