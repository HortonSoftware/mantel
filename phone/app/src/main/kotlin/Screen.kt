package app.mantel.phone

import android.Manifest
import android.annotation.SuppressLint
import android.app.StatusBarManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.util.Size
import android.view.KeyEvent
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.FileProvider
import app.mantel.phone.link.Pairing
import app.mantel.phone.link.Remote
import app.mantel.phone.link.Shot
import app.mantel.phone.link.Transfer
import java.io.File
import java.util.concurrent.Executors

/** The app itself. What it shows is in [Model], how it looks in [App]. */
class Screen : ComponentActivity(), Host {
    private val mantel get() = application as Mantel
    private lateinit var model: Model
    private var asked = 0L
    private val reading = Executors.newFixedThreadPool(3)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        model = Model(this)
        if (savedInstanceState == null) go(intent)
        setContent { Theme { App(model) } }
    }
    override fun onNewIntent(intent: Intent) { super.onNewIntent(intent); go(intent) }
    private fun go(i: Intent) { if (i.action == HERE) { model.open = null; model.page = Page.Here } }
    override fun onResume() {
        super.onResume()
        mantel.screen = ::show
        mantel.settle()
        mantel.watch()
        // Somebody looks, so what is said here should be true.
        mantel.loop.run { it.check() }
        mantel.work.execute { runCatching { mantel.keep.clear() } }
        show()
        model.front(true)
    }
    override fun onPause() {
        mantel.screen = null
        mantel.watch()
        model.front(false)
        super.onPause()
    }
    override fun onDestroy() { reading.shutdown(); super.onDestroy() }
    private fun show() {
        model.refresh()
        val busy = model.link.pairing.let { it is Pairing.Waiting || it is Pairing.Compare || it is Pairing.Said }
        window.run { if (busy) addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }

    /** The volume keys turn the PC, unless the phone has something to turn itself. */
    @SuppressLint("RestrictedApi")
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val up = event.keyCode == KeyEvent.KEYCODE_VOLUME_UP
        if ((up || event.keyCode == KeyEvent.KEYCODE_VOLUME_DOWN) && getSystemService(AudioManager::class.java).run { turns(isMusicActive, mode, model.link.ringing) }) {
            // The end of a press belongs to its beginning, or Android would beep.
            if (event.action == KeyEvent.ACTION_DOWN) { ours = model.key(up); if (ours) return true } else if (ours) return true
        }
        return super.dispatchKeyEvent(event)
    }
    private var ours = false

    // What the screens need.

    override val remote: Remote get() = mantel.remote
    override val version: String by lazy { packageManager.getPackageInfo(packageName, 0).versionName.orEmpty() }
    override fun link(): Link {
        val pc = mantel.loop.desk.pc
        val pairing = mantel.door?.pairing ?: Pairing.Off
        return Link(
            pin = mantel.pins.read()?.name, pc = pc, pairing = pairing, addresses = if (pc == null) mantel.near() else emptyList(), trouble = mantel.trouble,
            missing = buildList {
                if (!mantel.mayListen()) add(Need.Listen)
                if (Build.VERSION.SDK_INT >= 37 && !has(Manifest.permission.ACCESS_LOCAL_NETWORK)) add(Need.Network)
                if (!mantel.unrestricted()) add(Need.Background)
                if (!has(Manifest.permission.POST_NOTIFICATIONS)) add(Need.Notices)
            },
            ringing = mantel.loop.desk.ringing, media = mantel.prefs.media, keys = mantel.prefs.keys,
        )
    }
    override fun run() = SystemClock.elapsedRealtime()
    override fun now() = System.currentTimeMillis()
    override fun ask(what: (Remote) -> Unit) = mantel.ask(what)
    override fun main(what: () -> Unit) { mantel.main.post(what) }
    override fun later(ms: Long, what: () -> Unit) { mantel.main.postDelayed(what, ms) }
    override fun aside(what: () -> Unit) { runCatching { reading.execute(what) } }

    override fun allow(n: Need) = when (n) {
        Need.Listen -> startActivity(
            Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, ComponentName(this, Listener::class.java).flattenToString()),
        )
        Need.Network -> ask(Manifest.permission.ACCESS_LOCAL_NETWORK)
        Need.Background -> {
            // The person installs this by hand, and without it the link sleeps when the phone does.
            @SuppressLint("BatteryLife")
            val i = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", packageName, null))
            startActivity(i)
        }
        Need.Notices -> ask(Manifest.permission.POST_NOTIFICATIONS)
    }
    private fun has(permission: String) = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
    private fun ask(permission: String) {
        asked = SystemClock.elapsedRealtime()
        requestPermissions(arrayOf(permission), 1)
    }
    @Deprecated("The way with a contract needs a place for each permission")
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
        @Suppress("DEPRECATION")
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        when {
            grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED -> if (permissions[0] == Manifest.permission.ACCESS_LOCAL_NETWORK) mantel.again()
            // Android did not even ask, because the person said no before. Then only its settings help.
            grantResults.isNotEmpty() && SystemClock.elapsedRealtime() - asked < 400 ->
                startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
        show()
    }
    override fun pair() { mantel.pair() }
    override fun same(yes: Boolean) { mantel.door?.say(yes) }
    override fun forget() = mantel.forget()
    override fun copy() = startActivity(Intent(this, GiveCopied::class.java))
    override fun silence() = mantel.loop.run { it.silence() }
    override fun media(on: Boolean) { mantel.prefs.media = on; mantel.changed() }
    override fun keys(on: Boolean) { mantel.prefs.keys = on; mantel.changed() }
    override fun tile(what: String) {
        val (tile, label, icon) = when (what) {
            "clip" -> Triple(ClipTile::class.java, R.string.clip, R.drawable.clip)
            "lock" -> Triple(LockTile::class.java, R.string.lock, R.drawable.lock)
            else -> Triple(CopyTile::class.java, R.string.tile, R.drawable.sign)
        }
        getSystemService(StatusBarManager::class.java).requestAddTileService(ComponentName(this, tile), getString(label), Icon.createWithResource(this, icon), mainExecutor) {
            if (it == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED) model.say("It is there already")
        }
    }

    override fun fetch(shot: Shot, look: Boolean, then: (Transfer) -> Unit) = mantel.fetch(shot, look, then)
    override fun keep(where: String) { mantel.keep.save(where, Keep.ANY) }
    override fun there(where: String) = !local(where) || File(Uri.parse(where).path.orEmpty()).exists()
    override fun hold(where: Set<String>) { mantel.keep.held = where }
    override fun share(where: List<Pair<String, Shot>>) {
        val all = where.mapNotNull { (w, s) ->
            val uri = Uri.parse(w)
            val at = if (local(w)) runCatching { FileProvider.getUriForFile(this, "$packageName.looks", File(uri.path.orEmpty())) }.getOrNull() ?: return@mapNotNull null else uri
            Saved(at, s.name, contentResolver.getType(at) ?: if (s.video) "video/*" else "image/*", s.bytes, s.time)
        }
        if (all.isEmpty()) model.say(why("gone")) else startActivity(Notes.share(all))
    }
    override fun saved() = mantel.keep.saved()
    override fun small(s: Saved): Bitmap? = runCatching { contentResolver.loadThumbnail(s.uri, Size(256, 256), null) }.getOrNull()
    override fun open(s: Saved) {
        // The system does not say more about a file that nothing here can open.
        runCatching { startActivity(Notes.view(s)) }.onFailure { model.say("No app here opens that") }
    }
    override fun licences() = assets.open("licences.txt").use { it.readBytes().decodeToString() }
    override fun picture(where: String): ImageBitmap? = runCatching {
        fun read(o: BitmapFactory.Options) = contentResolver.openInputStream(Uri.parse(where))?.use { BitmapFactory.decodeStream(it, null, o) }
        val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        read(o)
        read(BitmapFactory.Options().apply { inSampleSize = shrink(o.outWidth, o.outHeight) })?.asImageBitmap()
    }.getOrNull()

    companion object { const val HERE = "app.mantel.phone.HERE" }
}
