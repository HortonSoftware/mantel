package app.mantel.phone

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.provider.MediaStore
import android.system.ErrnoException
import android.system.OsConstants
import android.webkit.MimeTypeMap
import app.mantel.phone.link.NoRoom
import app.mantel.phone.link.Slot
import app.mantel.phone.link.Store
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.util.UUID

/** A file that has come from the PC and is on this phone. */
data class Saved(val uri: Uri, val name: String, val type: String, val size: Long, val time: Long) {
    val picture get() = type.startsWith("image/")
    val video get() = type.startsWith("video/")
}

/**
 * Where files from the PC go: to the pictures, videos and downloads of the phone. Our own files need no permission. Those that somebody only
 * wants to look at go to [looks], a folder that Android and we clear by ourselves.
 */
class Keep(private val context: Context) : Store {
    private val resolver: ContentResolver get() = context.contentResolver
    private val folder = File(context.cacheDir, LOOKS)
    /** Those that somebody looks at or shares right now. They stay, whatever else has to go. */
    @Volatile var held = emptySet<String>()

    override fun slot(name: String, type: String, size: Long): Slot { fits(size); return Shelf(name, type) }
    val looks = object : Store {
        override fun slot(name: String, type: String, size: Long): Slot { fits(size); return Look(name) }
    }
    private fun fits(size: Long) { if (size > 0 && size > context.filesDir.usableSpace - SPARE) throw NoRoom() }

    private abstract class Writing : Slot {
        abstract val out: OutputStream
        override fun write(bytes: ByteArray, from: Int, count: Int) = try {
            out.write(bytes, from, count)
        } catch (e: IOException) {
            throw if ((e.cause as? ErrnoException)?.errno == OsConstants.ENOSPC) NoRoom() else e
        }
    }

    /** In a folder of its own, so it can keep its name. */
    private inner class Look(name: String) : Writing() {
        private val own = File(folder, UUID.randomUUID().toString()).apply { mkdirs() }
        private val file = File(own, name.replace('/', '_').ifBlank { "file" })
        private val part = File(own, "part")
        override val out = part.outputStream()
        override fun finish(): String {
            out.close()
            if (!part.renameTo(file)) throw IOException("not renamed")
            clear()
            return Uri.fromFile(file).toString()
        }
        override fun drop() { runCatching { out.close() }; own.deleteRecursively() }
    }

    private inner class Shelf(name: String, type: String) : Writing() {
        private val uri = make(name, type)
        override val out: OutputStream = try {
            resolver.openOutputStream(uri, "w") ?: throw IOException("nowhere to write")
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            throw e
        }
        override fun finish(): String {
            out.close()
            if (resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null) != 1) throw IOException("not kept")
            return uri.toString()
        }
        override fun drop() { runCatching { out.close() }; runCatching { resolver.delete(uri, null, null) } }
    }
    private fun make(name: String, said: String): Uri {
        // The ending says more than a sender that did not know.
        val type = said.takeIf { '/' in it && it != ANY } ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: ANY
        fun put(at: Uri, folder: String, type: String) = resolver.insert(at, ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, type)
            put(MediaStore.MediaColumns.RELATIVE_PATH, "$folder/Mantel")
            // Nobody sees it before it is whole.
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }) ?: throw IOException("no place")
        // Android does not take every kind of picture for one.
        return try {
            when {
                type.startsWith("image/") -> put(PICTURES, "Pictures", type)
                type.startsWith("video/") -> put(VIDEOS, "Movies", type)
                else -> put(DOWNLOADS, "Download", type)
            }
        } catch (_: IllegalArgumentException) { put(DOWNLOADS, "Download", ANY) }
    }

    /** Puts one that was only for looking at to the others. */
    fun save(look: String, type: String): String {
        val file = File(Uri.parse(look).path ?: throw IOException("not a file"))
        val slot = Shelf(file.name, type)
        try {
            file.inputStream().use { from ->
                val bytes = ByteArray(1 shl 16)
                while (true) { val n = from.read(bytes); if (n < 0) break; slot.write(bytes, 0, n) }
            }
            return slot.finish()
        } catch (e: Exception) {
            slot.drop()
            throw e
        }
    }

    /** What is left over from a crash, and what nobody has looked at since yesterday. Before the first file comes. */
    fun tidy() {
        val mine = Bundle().apply {
            putString(ContentResolver.QUERY_ARG_SQL_SELECTION, "${MediaStore.MediaColumns.IS_PENDING}=1 AND ${MediaStore.MediaColumns.OWNER_PACKAGE_NAME}=?")
            putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, arrayOf(context.packageName))
            putInt(MediaStore.QUERY_ARG_MATCH_PENDING, MediaStore.MATCH_INCLUDE)
        }
        for (at in listOf(PICTURES, VIDEOS, DOWNLOADS)) runCatching { resolver.delete(at, mine) }
        folder.listFiles()?.filter { File(it, "part").exists() }?.forEach { it.deleteRecursively() }
        clear()
    }
    /** What nobody has looked at since yesterday goes, and then the oldest, until there is room. The newest stays, however large it is. */
    fun clear(room: Long = MOST) {
        var left = room
        folder.listFiles().orEmpty().sortedByDescending { it.lastModified() }.forEachIndexed { i, one ->
            val files = one.listFiles().orEmpty()
            left -= files.sumOf { it.length() }
            if (files.any { Uri.fromFile(it).toString() in held }) return@forEachIndexed
            if (System.currentTimeMillis() - one.lastModified() > DAY || (left < 0 && i > 0)) one.deleteRecursively()
        }
    }
    /** The pairing has ended, and with it the right to have these here. */
    fun empty() { held = emptySet(); folder.deleteRecursively() }

    /** What is here from the PC, the newest first. After the app was installed anew Android does not know that they were ours. */
    fun saved(): List<Saved> = listOf(PICTURES, VIDEOS, DOWNLOADS).flatMap { at ->
        runCatching { read(at, "${MediaStore.MediaColumns.OWNER_PACKAGE_NAME}=?", arrayOf(context.packageName)) }.getOrDefault(emptyList())
    }.sortedByDescending { it.time }.take(300)
    fun saved(where: String): Saved? = runCatching { read(Uri.parse(where), null, null).firstOrNull() }.getOrNull()
    private fun read(at: Uri, which: String?, with: Array<String>?): List<Saved> {
        val columns = arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.MIME_TYPE, MediaStore.MediaColumns.SIZE, MediaStore.MediaColumns.DATE_ADDED)
        return resolver.query(at, columns, which, with, null)?.use { c ->
            buildList {
                while (c.moveToNext()) add(
                    Saved(if (which == null) at else Uri.withAppendedPath(at, c.getLong(0).toString()), c.getString(1).orEmpty(), c.getString(2) ?: ANY, c.getLong(3), c.getLong(4) * 1000),
                )
            }
        }.orEmpty()
    }

    companion object {
        const val LOOKS = "looks"
        const val ANY = "application/octet-stream"
        private const val DAY = 86_400_000L
        /** So much stays for looking at again. */
        private const val MOST = 500_000_000L
        /** Never down to the last byte. */
        private const val SPARE = 100_000_000L
        private val PICTURES get() = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        private val VIDEOS get() = MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        private val DOWNLOADS get() = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    }
}
