package app.mantel.phone

import android.app.Notification
import android.app.PendingIntent
import android.content.ClipData
import android.content.Intent
import android.util.Size
import app.mantel.phone.link.Transfer

/** The notices about files, in both directions. Only used on the main thread, but for the pictures. */
class Notes(private val mantel: Mantel) {
    private val going = Batch(true)
    private val coming = Batch(false)
    private var last: Triple<String, String?, Int>? = null
    private var number = 0
    private val here = HashSet<String>()

    fun update() {
        val all = mantel.remote.transfers
        going.see(all)?.let(::sending)
        coming.see(all)?.takeIf { it.over }?.let { s -> arrived(s.done.mapNotNull { it.where }.filterNot(mantel.keep::wasAsked)) }
    }
    /** The share menu has given us some, and it takes a moment to open them. */
    fun started(what: String) {
        if (mantel.notifications.areNotificationsEnabled()) post("Sending $what", null, null, true) else mantel.toast("Sending")
    }
    fun failed(word: String) {
        mantel.notifications.cancel(FILES, 1)
        mantel.toast(why(word))
    }

    private fun sending(s: Batch.State) {
        val (title, text) = words(s)
        if (s.over && s.done.isEmpty() && s.failed.isEmpty()) return mantel.notifications.cancel(FILES, 1).also { last = null }
        // Without the permission for notices this is all that the person hears.
        if (s.over && !mantel.notifications.areNotificationsEnabled()) mantel.toast(if (s.failed.isEmpty()) title else "$title: $text")
        // Not more often than it can be seen.
        val now = Triple(title, text, s.part?.let { (it * 100).toInt() } ?: -1)
        if (!s.over && now == last) return
        last = if (s.over) null else now
        post(title, text, s.part, !s.over, stays = s.failed.isNotEmpty())
    }
    private fun post(title: String, text: String?, part: Float?, goesOn: Boolean, stays: Boolean = false) {
        val n = Notification.Builder(mantel, FILES).setSmallIcon(if (goesOn) android.R.drawable.stat_sys_upload else R.drawable.sign).setContentTitle(title).setContentText(text)
            .setOngoing(goesOn).setOnlyAlertOnce(true).setShowWhen(!goesOn).setContentIntent(open(null))
        if (goesOn) {
            val stop = PendingIntent.getBroadcast(mantel, 0, Intent(Mantel.STOP).setPackage(mantel.packageName), PendingIntent.FLAG_IMMUTABLE)
            n.setProgress(100, ((part ?: 0f) * 100).toInt(), part == null).setCategory(Notification.CATEGORY_PROGRESS)
                .addAction(Notification.Action.Builder(null, "Stop", stop).build())
        } else if (!stays) n.setTimeoutAfter(6000)
        mantel.notifications.notify(FILES, 1, n.build())
    }
    fun stop() {
        val ids = mantel.remote.transfers.filter { it.toPc && (it.state == Transfer.State.Waiting || it.state == Transfer.State.Going) }.map { it.id }
        mantel.ask { r -> ids.forEach(r::stop) }
    }

    /** Files from the PC that nobody here has asked for. */
    fun arrived(where: List<String>) {
        val new = where.filter(here::add)
        if (new.isEmpty()) return
        val id = 1 + number++ % 5
        mantel.work.execute {
            // One that was taken for something else to look at still has to go where it belongs.
            val files = new.mapNotNull { w ->
                runCatching { mantel.keep.saved(if (w.startsWith("file:")) mantel.keep.save(w, Keep.ANY) else w) }.getOrNull()
            }
            if (files.isNotEmpty()) runCatching { mantel.notifications.notify(CAME, id, came(files, id)) }
        }
    }
    private fun came(files: List<Saved>, id: Int): Notification {
        val one = files.singleOrNull()
        val seen = files.firstOrNull { it.picture || it.video }
        val picture = seen?.let { runCatching { mantel.contentResolver.loadThumbnail(it.uri, Size(1024, 1024), null) }.getOrNull() }
        val from = mantel.loop.desk.pc ?: "the PC"
        // An app that is not there would leave the person with nothing.
        val look = one?.let(::view)?.takeIf { it.resolveActivity(mantel.packageManager) != null }
        val opens = if (look != null) PendingIntent.getActivity(mantel, 10 + id, look, ONCE) else open(Screen.HERE)
        val n = Notification.Builder(mantel, CAME).setSmallIcon(android.R.drawable.stat_sys_download_done).setContentTitle(one?.name ?: "${files.size} files from $from")
            .setContentText(if (one != null) "From $from" else files.joinToString { it.name }).setContentIntent(opens).setAutoCancel(true)
            .addAction(Notification.Action.Builder(null, "Open", opens).build())
            .addAction(Notification.Action.Builder(null, "Share", PendingIntent.getActivity(mantel, 20 + id, share(files), ONCE)).build())
        if (picture != null) n.setLargeIcon(picture).setStyle(Notification.BigPictureStyle().bigPicture(picture).bigLargeIcon(null as android.graphics.Bitmap?))
        return n.build()
    }
    private fun open(where: String?) = PendingIntent.getActivity(mantel, if (where == null) 0 else 1, Intent(mantel, Screen::class.java).setAction(where), ONCE)

    companion object {
        const val FILES = "files"
        const val CAME = "came"
        private const val ONCE = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT

        fun view(f: Saved): Intent = Intent(Intent.ACTION_VIEW).setDataAndType(f.uri, f.type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        fun share(files: List<Saved>): Intent {
            val kinds = files.map { it.type }.distinct()
            val type = kinds.singleOrNull() ?: kinds.map { it.substringBefore('/') }.distinct().singleOrNull()?.plus("/*") ?: "*/*"
            val i = if (files.size == 1) Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, files[0].uri)
            else Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(files.map { it.uri }))
            i.setType(type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            // The right to read goes along with these.
            i.clipData = ClipData(null, arrayOf(type), ClipData.Item(files[0].uri)).apply { files.drop(1).forEach { addItem(ClipData.Item(it.uri)) } }
            return Intent.createChooser(i, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }
}
