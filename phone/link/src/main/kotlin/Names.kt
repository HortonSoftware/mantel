package app.mantel.phone.link

/** What a file may be called that somebody else has named. */
object Names {
    private const val MOST = 200
    /** Those that turn the reading direction, and with it the ending: "gpj.exe" would look like "exe.jpg". */
    private val TURNS = setOf('\u061C', '\u200E', '\u200F') + ('\u202A'..'\u202E') + ('\u2066'..'\u2069')
    private val WINDOWS = Regex("(?i)(con|prn|aux|nul|conin\\$|conout\\$|(com|lpt)[0-9\u00B9\u00B2\u00B3])\\s*(\\..*)?")

    /** Never a path, at most 200 bytes, and the ending stays. */
    fun clean(name: String): String {
        // What came before a slash was a folder.
        val last = name.substringAfterLast('/').substringAfterLast('\\')
        val s = StringBuilder()
        var i = 0
        while (i < last.length) {
            val c = last[i]
            when {
                c.isHighSurrogate() && last.getOrNull(i + 1)?.isLowSurrogate() == true -> s.append(c).append(last[++i])
                c.isSurrogate() || c.isISOControl() || c in TURNS || c == '\u2028' || c == '\u2029' || c == '\uFEFF' -> Unit
                c in "<>:\"|?*" -> s.append('_')
                else -> s.append(c)
            }
            i++
        }
        // Windows drops dots and spaces at the end by itself, and then it is another name.
        var clean = s.toString().trimStart().trimEnd('.', ' ', '\u00A0')
        if (clean.isBlank()) return "file"
        if (WINDOWS.matches(clean)) clean = "_$clean"
        return short(clean, MOST)
    }
    /** The same name for one more: `harbour (2).jpg`. */
    fun numbered(name: String, n: Int): String {
        val more = " ($n)"
        val (stem, ending) = parts(short(name, MOST - more.length))
        return "$stem$more$ending"
    }
    private fun parts(name: String): Pair<String, String> {
        val dot = name.lastIndexOf('.')
        // Something that long after a dot is no ending.
        return if (dot <= 0 || bytes(name.substring(dot)) > 20) name to "" else name.substring(0, dot) to name.substring(dot)
    }
    private fun short(name: String, most: Int): String {
        if (bytes(name) <= most) return name
        val (stem, ending) = parts(name)
        var room = most - bytes(ending)
        val s = StringBuilder()
        var i = 0
        while (i < stem.length) {
            val c = String(Character.toChars(stem.codePointAt(i)))
            room -= bytes(c)
            if (room < 0) break
            s.append(c)
            i += c.length
        }
        return s.toString().trimEnd('.', ' ') + ending
    }
    private fun bytes(s: String) = s.toByteArray().size

    private val TYPE = Regex("[A-Za-z0-9.+_-]{1,60}/[A-Za-z0-9.+_-]{1,60}")
    fun type(type: String) = if (TYPE.matches(type)) type.lowercase() else "application/octet-stream"
}
