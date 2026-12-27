package app.mantel.phone

import android.app.Application
import android.app.ForegroundServiceStartNotAllowedException
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.system.Os
import android.system.OsConstants
import app.mantel.phone.link.Desk
import app.mantel.phone.link.Door
import app.mantel.phone.link.Loop
import app.mantel.phone.link.PORT
import app.mantel.phone.link.Phone
import app.mantel.phone.link.Pin
import app.mantel.phone.link.Pins
import app.mantel.phone.link.Record
import java.io.File
import java.net.Inet4Address
import java.net.NetworkInterface
import java.net.Socket
import java.util.concurrent.Executors

/** Everything that is there once. The screen and the listener come and go. */
class Mantel : Application(), Phone {
    private val power by lazy { getSystemService(PowerManager::class.java) }
    val notifications: NotificationManager by lazy { getSystemService(NotificationManager::class.java) }
    private val wake by lazy { power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mantel:link").apply { setReferenceCounted(false) } }
    private val main = Handler(Looper.getMainLooper())
    /** For what may take a while: the key store, opening the door. */
    private val work = Executors.newSingleThreadExecutor()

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

    override fun onCreate() {
        super.onCreate()
        notifications.createNotificationChannels(
            listOf(
                NotificationChannel(STAY, "Connection", NotificationManager.IMPORTANCE_MIN).apply { setShowBadge(false) },
                NotificationChannel(TEST, "Test", NotificationManager.IMPORTANCE_MIN).apply { setShowBadge(false) },
            ),
        )
        val idle = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) = loop.run { it.idle() }
        }
        val which = IntentFilter().apply {
            addAction(PowerManager.ACTION_DEVICE_IDLE_MODE_CHANGED)
            addAction(PowerManager.ACTION_DEVICE_LIGHT_IDLE_MODE_CHANGED)
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_SCREEN_ON)
        }
        registerReceiver(idle, which, RECEIVER_NOT_EXPORTED)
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
    override fun run() = SystemClock.elapsedRealtime()
    override fun changed() { main.post { screen?.invoke() } }
    override fun forgotten() {
        pins.write(null)
        door?.hangUp()
    }

    fun mayListen() = notifications.isNotificationListenerAccessGranted(ComponentName(this, Listener::class.java))

    companion object {
        const val STAY = "stay"
        const val TEST = "test"
        /** Which side dismisses it. */
        val TRIALS = listOf("here", "there")
        private val NOT_THESE = listOf("rmnet", "ccmni", "v4-", "dummy")
    }
}
