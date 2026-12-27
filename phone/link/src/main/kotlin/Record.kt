package app.mantel.phone.link

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/** When the link was up and how long things took. No contents, no names, no addresses. */
class Record(private val file: File?, private val clock: () -> Long) {
    private val lines = ArrayDeque<JSONObject>()
    private var written = 0
    private var last = 0L

    init {
        // A line that was cut off is passed over.
        file?.takeIf { it.exists() }?.forEachLine { l -> runCatching { JSONObject(l) }.getOrNull()?.let(lines::add) }
        written = lines.size
        while (lines.size > MOST) lines.removeFirst()
        last = lines.lastOrNull()?.optLong("n") ?: 0
    }

    fun add(what: String, ms: Long? = null, state: String? = null, trial: Boolean = false) {
        val l = JSONObject().put("n", ++last).put("at", clock()).put("what", what)
        if (ms != null) l.put("ms", ms)
        if (state != null) l.put("state", state)
        if (trial) l.put("trial", true)
        lines += l
        while (lines.size > MOST) lines.removeFirst()
        // A full disk leaves a hole and breaks nothing.
        runCatching {
            if (file == null) return
            if (++written < 2 * MOST) file.appendText("$l\n") else {
                val new = File(file.path + ".new")
                new.writeText(lines.joinToString("") { "$it\n" })
                Files.move(new.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING)
                written = lines.size
            }
        }
    }

    /** What came after `seen`. A PC that has seen more than there is remembers an app that was installed before. */
    fun after(seen: Long) = JSONArray(lines.filter { it.getLong("n") > seen || seen > last })

    companion object { const val MOST = 3000 }
}
