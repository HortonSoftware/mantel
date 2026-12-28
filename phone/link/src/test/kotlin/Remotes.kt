package app.mantel.phone.link

import org.conscrypt.Conscrypt
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.security.Provider
import java.util.Base64
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The phone as a remote, and its lanes, against a made-up PC on 127.0.0.1, with the TLS of Java and with that of Android. */
class Remotes {
    private val pc = Made()
    private val all = """{"kind":"hello","version":1,"name":"PC","seen":0,"can":["answer","ring","clip","media","do","shots","files"]}"""

    private fun until(what: String = "it", f: () -> Boolean) {
        val end = System.nanoTime() + 10_000_000_000
        while (!f()) { check(System.nanoTime() < end) { "$what did not happen" }; Thread.sleep(5) }
    }
    private inner class Both(val phone: MadeUpPhone, val port: Int) {
        val remote = phone.desk.remote
        lateinit var line: MadeUpPc
        lateinit var life: String
        fun call(hello: String = all): MadeUpPc {
            line = MadeUpPc(port, pc)
            line.say(hello)
            life = line.hear("hello").getString("life")
            until("the line") { phone.desk.pc != null }
            return line
        }
        fun lane(what: String, id: String = ID, more: String = "", life: String = this.life) =
            MadeUpPc(port, pc).apply { say("""{"kind":"lane","version":1,"life":"$life","for":"$what","id":"$id"$more}""") }
        fun give(size: Int?, name: String = "harbour.jpg", id: String = ID, more: String = "") =
            lane("give", id, ""","name":${JSONObject.quote(name)},"type":"image/jpeg"${if (size != null) ""","size":$size""" else ""}$more""")
        fun transfer(state: Transfer.State): Transfer { until("$state") { remote.transfers.firstOrNull()?.state == state }; return remote.transfers.first() }
        fun failed(why: String) {
            assertEquals(why, transfer(Transfer.State.Failed).why)
            until("the half file goes") { phone.half.get() == 0 }
            assertEquals(emptyList(), phone.folder.list()!!.toList())
        }
        fun send(size: Long, stream: InputStream, name: String = "harbour.jpg") = remote.send(listOf(Gift(name, "image/jpeg", size) { stream }))
    }
    private fun each(test: Both.() -> Unit) = listOf<Provider?>(null, Conscrypt.newProvider()).forEach {
        val phone = MadeUpPhone(it)
        phone.pin = Pin(sha256(pc.certificate.encoded).hex(), "PC")
        try { Both(phone, phone.start()).run { call(); test(); runCatching { line.close() } } } finally { phone.stop() }
    }
    private class Closing(b: ByteArray) : java.io.ByteArrayInputStream(b) {
        val closed = AtomicInteger()
        override fun close() { closed.incrementAndGet() }
    }
    private fun MadeUpPc.kind() = hear()?.getString("kind")
    private fun MadeUpPc.no() = hear("no").getString("why")

    // On the line.

    @Test fun whatIsPlayingAndItsCover() = each {
        remote.watch(true, false)
        line.hear("watch").let { assertTrue(it.getBoolean("media")); assertFalse(it.getBoolean("pc")) }
        line.say("""{"kind":"playing","id":"9f","title":"Harbour","artist":"The Gulls","app":"Player","playing":true,"position":61000,"length":183000,"next":true,"prev":true,"seek":true,"cover":true}""")
        assertEquals("9f", line.hear("cover").getString("id"))
        line.say("""{"kind":"cover","id":"other","jpeg":"AAAA"}""")
        line.say("""{"kind":"cover","id":"9f","jpeg":"${Base64.getEncoder().encodeToString(ByteArray(60_001))}"}""")
        line.say("""{"kind":"cover","id":"9f","jpeg":"${Base64.getEncoder().encodeToString(content(300))}"}""")
        line.say("""{"kind":"volume","level":0.4,"muted":false}""")
        until { remote.volume == Volume(0.4f, false) }
        assertContentEquals(content(300), remote.cover)
        assertEquals(61000L to "Harbour", remote.playing!!.run { position to title })
        // The same song is not asked about twice.
        line.say("""{"kind":"playing","id":"9f","title":"Harbour","playing":false,"cover":true}""")
        until { remote.playing?.playing == false }
        assertNotNull(remote.cover)
        remote.press("seek", 61000.7)
        assertEquals("""61000""", line.hear().let { assertEquals("press", it!!.getString("kind")); it.get("value").toString() })
        remote.press("volume", 7.0)
        assertEquals(1.0, line.hear("press").getDouble("value"))
        remote.press("toggle")
        assertFalse(line.hear("press").has("value"))
        line.say("""{"kind":"playing"}""")
        until { remote.playing == null }
        assertNull(remote.cover)
    }

    @Test fun askedAndAnswered() = each {
        val said = CopyOnWriteArrayList<String>()
        remote.act("workspace", "w1") { said += "act $it" }
        val d = line.hear("do")
        assertEquals("workspace w1", d.getString("what") + " " + d.getString("id"))
        line.say("""{"kind":"did","n":${d.getInt("n")},"ok":true}""")
        remote.act("record") { said += "record $it" }
        line.say("""{"kind":"did","n":${line.hear("do").getInt("n")},"ok":false,"why":"off"}""")
        remote.remove("capture/41") { said += "remove $it" }
        val r = line.hear("remove")
        assertEquals("capture/41", r.getString("key"))
        line.say("""{"kind":"did","n":${r.getInt("n")},"ok":false,"why":"something new"}""")
        remote.shots("capture/41", 500) { s, why -> said += "shots ${s!!.files.map { it.key + it.video + it.seconds }} ${s.more} $why" }
        val s = line.hear("shots")
        assertEquals("capture/41" to 100, s.getString("before") to s.getInt("limit"))
        line.say("""{"kind":"shots","n":${s.getInt("n")},"files":[{"key":"a","kind":"picture","name":"shot","time":1,"width":2,"height":3,"bytes":4},{"key":"b","kind":"recording","seconds":83.5}],"more":true}""")
        until { said.size == 4 }
        assertEquals(listOf("act null", "record off", "remove failed", "shots [afalsenull, btrue83.5] true null"), said.toList())
        line.say("""{"kind":"pc","clip":true,"recording":true,"since":5,"workspaces":[{"id":"w1","name":"Work"}],"can":["clip","lock"]}""")
        until { remote.state == Pc(true, true, 5, listOf(Workspace("w1", "Work")), setOf("clip", "lock")) }
        line.say("""{"kind":"fresh"}""")
        until { remote.fresh == 1 }
    }

    @Test fun aBrokenLineAnswersEverythingWithAway() = each {
        val said = CopyOnWriteArrayList<String?>()
        remote.watch(false, true)
        remote.browse(true)
        val gift = Closing(content(9))
        remote.act("lock") { said += it }
        remote.remove("a") { said += it }
        remote.shots(null, 9) { _, why -> said += why }
        remote.thumb("a") { said += if (it == null) "away" else "?" }
        remote.fetch(Shot("a", false, "shot", 0, 0, 0, 1, null)) { said += it.why }
        send(9, gift)
        line.hear("offer")
        line.close()
        until { said.size == 5 && remote.transfers.all { it.why == "away" } && remote.transfers.size == 2 }
        assertEquals(List(5) { "away" }, said.toList())
        assertTrue(gift.closed.get() > 0)
        assertEquals(emptySet(), remote.can)
        // Asked while nobody is there, too.
        remote.act("lock") { said += it }
        remote.send(listOf(Gift("a", "", 1) { error("not opened for nothing") }))
        until { said.size == 6 && remote.transfers.size == 3 && remote.transfers.all { it.why == "away" } }
        // And what it wants to be told is said again.
        call()
        line.hear("watch").let { assertTrue(it.getBoolean("pc")); assertFalse(it.getBoolean("media")) }
        assertTrue(line.hear("browse").getBoolean("on"))
        until { remote.fresh == 2 }
    }

    /** While nobody looks the PC says nothing about new pictures. Whoever comes back has to look for them. */
    @Test fun whoeverComesBackLooksForNewPictures() = each {
        remote.watch(false, true)
        until { remote.fresh == 1 }
        remote.watch(true, false)
        until { !line.hear("watch").getBoolean("pc") }
        assertEquals(1, remote.fresh)
        remote.watch(true, true)
        until { remote.fresh == 2 }
        line.say("""{"kind":"fresh"}""")
        until { remote.fresh == 3 }
        // Music alone brings no pictures.
        remote.watch(false, true)
        until { !line.hear("watch").getBoolean("media") }
        assertEquals(3, remote.fresh)
    }

    /** A lane that breaks may be the first sign that the PC has gone. */
    @Test fun afterABrokenLaneThePcIsAskedWhetherItIsThere() = each {
        give(100).use { it.hear("go"); it.piece(content(10)) }
        line.hear("ping")
        assertEquals("failed", transfer(Transfer.State.Failed).why)
        // No answer.
        until("the line ends") { phone.desk.pc == null }
    }

    @Test fun anOldPcIsAskedForNothing() = each {
        line.close()
        until { phone.desk.pc == null }
        call("""{"kind":"hello","version":1,"name":"PC","seen":0,"can":["answer","ring","clip"]}""")
        val said = CopyOnWriteArrayList<String?>()
        remote.watch(true, true)
        remote.press("toggle")
        remote.act("lock") { said += it }
        remote.shots(null, 9) { _, why -> said += why }
        remote.browse(true)
        remote.thumb("a") { said += "off".takeIf { _ -> it == null } }
        remote.fetch(Shot("a", false, "shot", 0, 0, 0, 1, null)) { said += it.why }
        send(1, Closing(content(1)))
        until { said.size == 4 && remote.transfers.size == 2 }
        assertEquals(List(4) { "off" }, said.toList())
        phone.loop.run { it.check() }
        generateSequence { line.hear() }.map { it.getString("kind") }.takeWhile { it != "ping" }.forEach { assertTrue(it in listOf("record", "all"), it) }
    }

    // Files from the PC.

    @Test fun aFileFromThePcIsKept() = each {
        val b = content(600_000)
        repeat(2) { i ->
            val l = give(b.size.takeIf { i == 0 }, "C:\\boats/../harbour.jpg", ID.replaceRange(0, 1, "$i"))
            assertEquals("go", l.kind())
            val before = phone.stirred.get()
            l.piece(b.copyOfRange(0, 262_144))
            // Awake while it goes, although nobody says anything on the line.
            if (i == 0) until("awake") { phone.stirred.get() > before + 1 }
            l.piece(b.copyOfRange(262_144, 262_145))
            l.piece(b.copyOfRange(262_145, 500_000))
            l.piece(b.copyOfRange(500_000, 600_000))
            assertEquals(0, phone.folder.list()!!.count { it.startsWith("harbour") && !it.contains("(2)") && i == 0 }, "not before it is all there")
            l.sum(b)
            assertEquals("done", l.kind())
            val t = transfer(Transfer.State.Done)
            assertContentEquals(b, File(t.where!!).readBytes())
            assertEquals(if (i == 0) "harbour.jpg" else "harbour (2).jpg", File(t.where).name)
            assertEquals(600_000L, t.done)
            assertNull(l.kind().also { l.close() }.takeIf { it != null })
        }
        // One without anything in it.
        val l = give(0, "empty.txt", ID.replaceRange(0, 1, "9"))
        l.hear("go")
        l.sum(ByteArray(0))
        assertEquals("done", l.kind())
    }

    @Test fun nothingIsKeptOfAWrongFile() = each {
        fun wrong(size: Int?, why: String, what: (MadeUpPc) -> Unit) {
            give(size).use { l ->
                l.hear("go")
                what(l)
                assertEquals(why, l.no())
            }
            failed(why)
        }
        wrong(100, "failed") { it.piece(content(100)); it.send(MadeUpPc.number(0) + ByteArray(32)) }
        wrong(100, "failed") { it.piece(content(101)) }
        phone.writes = false
        wrong(100, "full") { it.piece(content(100)) }
        phone.writes = true
        phone.room = false
        give(100).use { assertEquals("full", it.hear()!!.getString("why")) }
        failed("full")
        phone.room = true
        give(null, more = ""","size":20000000001""").use { assertEquals("large", it.hear()!!.getString("why")) }
        failed("large")
        // Pieces that are none, a sender that has given up, and one that is gone in the middle.
        for (b in listOf(MadeUpPc.number(262_145), MadeUpPc.number(-7), MadeUpPc.number(-1), MadeUpPc.number(50) + ByteArray(7), ByteArray(0))) {
            give(100).use { l -> l.hear("go"); l.piece(content(10)); l.send(b); if (b.size != 4) l.close() else assertNull(runCatching { l.hear() }.getOrNull()) }
            until { remote.transfers.none { it.state == Transfer.State.Going } }
            failed("failed")
        }
    }

    @Test fun fetchedOnesBelongToTheirQuestion() = each {
        val got = CopyOnWriteArrayList<Transfer>()
        fun fetch(): Int {
            remote.fetch(Shot("capture/41", false, "shot", 0, 0, 0, 5, null)) { got += it }
            return line.hear("fetch").also { assertEquals("capture/41", it.getString("key")) }.getInt("n")
        }
        val n = fetch()
        val before = remote.transfers.first().id
        val l = give(5, "shot.png", more = ""","n":$n""")
        l.hear("go"); l.piece(content(5)); l.sum(content(5)); l.hear("done"); l.close()
        until { got.size == 1 }
        assertEquals(before to "shot.png", got[0].id to got[0].name)
        assertEquals(1, remote.transfers.size, "one entry for it, not two")
        line.say("""{"kind":"did","n":${fetch()},"ok":false,"why":"gone"}""")
        until { got.size == 2 }
        assertEquals("gone", got[1].why)
        // Not wanted any more before it came.
        val late = fetch()
        remote.stop(remote.transfers.first().id)
        until { got.size == 3 }
        give(5, more = ""","n":$late""").use { assertEquals("stopped", it.no()) }
    }

    @Test fun stoppedFromEitherSide() = each {
        val l = give(100)
        l.hear("go"); l.piece(content(10))
        remote.stop(transfer(Transfer.State.Going).id)
        assertEquals(ID, line.hear("withdraw").getString("id"))
        assertNull(runCatching { l.hear() }.getOrNull())
        failed("stopped")
        val m = give(100)
        m.hear("go"); m.piece(content(10))
        transfer(Transfer.State.Going)
        // The word of the line may come after the end of the lane.
        m.close()
        Thread.sleep(100)
        line.say("""{"kind":"withdraw","id":"$ID"}""")
        failed("stopped")
        // And one that breaks with the line is away.
        val o = give(100)
        o.hear("go"); o.piece(content(10))
        transfer(Transfer.State.Going)
        o.close(); line.close()
        failed("away")
    }

    @Test fun aSilentLaneIsDead() = each {
        phone.desk.far.dead = 1500
        val start = System.nanoTime()
        give(100).use { l ->
            l.hear("go")
            assertNull(runCatching { l.hear() }.getOrNull())
        }
        failed("failed")
        // This one takes nothing: more than fits between the two.
        send(-1, content(40_000_000).inputStream())
        lane("take", line.hear("offer").getString("id")).use { l ->
            l.hear("go")
            until { remote.transfers.first().state == Transfer.State.Failed }
        }
        assertTrue(System.nanoTime() - start < 9_000_000_000)
        assertNotNull(phone.desk.pc, "the line stays")
    }

    // Files for the PC.

    @Test fun aFileForThePc() = each {
        val b = content(700_000)
        val gift = Closing(b)
        send(b.size.toLong(), gift, "a/b/harbour\u202E.jpg")
        val o = line.hear("offer")
        assertEquals(listOf("harbour.jpg", "image/jpeg", 700_000), listOf("name", "type", "size").map(o::get))
        lane("take", o.getString("id")).use { l ->
            l.hear("go")
            assertContentEquals(b, l.file())
            // Another one for the same file, while this goes.
            lane("take", o.getString("id")).use { assertEquals("busy", it.no()) }
            assertEquals(Transfer.State.Going, remote.transfers.first().state, "not before the PC has it")
            l.say("""{"kind":"done"}""")
        }
        assertEquals(700_000L, transfer(Transfer.State.Done).done)
        assertTrue(gift.closed.get() > 0)
        lane("take", o.getString("id")).use { assertEquals("gone", it.no()) }
        // Without a size, and with nothing in it.
        send(-1, Closing(ByteArray(0)))
        val e = line.hear("offer")
        assertFalse(e.has("size"))
        lane("take", e.getString("id")).use { l -> l.hear("go"); assertEquals(0, l.file()!!.size); l.say("""{"kind":"done"}""") }
        transfer(Transfer.State.Done)
    }

    @Test fun giftsAreClosedWhateverHappens() = each {
        val gifts = ArrayList<Closing>()
        fun next(size: Long = 100, b: ByteArray = content(100)): String {
            send(size, Closing(b).also { gifts += it })
            return line.hear("offer").getString("id")
        }
        line.say("""{"kind":"no","id":"${next()}","why":"full"}""")
        assertEquals("full", transfer(Transfer.State.Failed).why)
        next()
        remote.stop(remote.transfers.first().id)
        line.hear("withdraw")
        assertEquals("stopped", transfer(Transfer.State.Failed).why)
        // The app was wrong about the size.
        lane("take", next(99)).use { l -> l.hear("go"); assertNull(l.file()) }
        assertEquals("failed", transfer(Transfer.State.Failed).why)
        // The PC says no in the middle, while it does not read any further.
        lane("take", next(-1, content(40_000_000))).use { l ->
            l.hear("go")
            l.say("""{"kind":"no","why":"full"}""")
            assertEquals("full", transfer(Transfer.State.Failed).why)
        }
        // It withdraws, and it hangs up.
        val w = next(-1, content(40_000_000))
        lane("take", w).use { l ->
            l.hear("go")
            line.say("""{"kind":"withdraw","id":"$w"}""")
            assertEquals("stopped", transfer(Transfer.State.Failed).why)
        }
        lane("take", next(-1, content(40_000_000))).use { it.hear("go"); it.take(1000) }
        assertEquals("failed", transfer(Transfer.State.Failed).why)
        // One that cannot be opened, and one that breaks while it is read.
        remote.send(listOf(Gift("a", "", 1) { throw SecurityException() }))
        until { remote.transfers.first().why == "gone" }
        send(-1, object : InputStream() { override fun read() = throw java.io.IOException() })
        lane("take", line.hear("offer").getString("id")).use { l -> l.hear("go"); assertNull(l.file()) }
        until { remote.transfers.none { it.state == Transfer.State.Going } }
        until("all are closed") { gifts.all { it.closed.get() > 0 } }
    }

    @Test fun moreThanTheLineHolds() = each {
        val closed = AtomicInteger()
        val opened = AtomicInteger()
        fun gift() = Gift("a", "", 1) { opened.incrementAndGet(); object : InputStream() { override fun read() = -1; override fun close() { closed.incrementAndGet() } } }
        remote.send(List(203) { gift() })
        until { remote.transfers.size == 203 }
        assertEquals(3, remote.transfers.count { it.why == "busy" })
        remote.send(List(60) { gift() })
        until { remote.transfers.size == 263 }
        assertEquals(200 + 60, opened.get())
        line.close()
        until { closed.get() == 260 && remote.transfers.count { it.why == "away" } == 200 }
        assertEquals(263, remote.transfers.size, "all can still be told")
        remote.send(List(200) { gift() })
        until { remote.transfers.size == 400 }
    }

    @Test fun progressIsNotToldTooOften() = each {
        val seen = CopyOnWriteArrayList<Long>()
        val l = give(null)
        l.hear("go")
        val start = System.nanoTime()
        while (System.nanoTime() - start < 1_200_000_000) {
            l.piece(content(1000))
            remote.transfers.first().done.let { if (it != seen.lastOrNull()) seen += it }
            Thread.sleep(2)
        }
        l.close()
        assertTrue(seen.size in 3..7, "$seen")
    }

    // Lanes.

    @Test fun lanesOnlyNextToTheLineOfTheSamePc() = each {
        lane("give", life = "another").use { assertEquals("busy", it.no()) }
        MadeUpPc(port, pc).use { it.say("""{"kind":"lane","version":2,"life":"$life","for":"give","id":"$ID"}"""); assertEquals("busy", it.no()) }
        lane("give", "../../boat").use { assertEquals("failed", it.no()) }
        lane("else").use { assertEquals("failed", it.no()) }
        lane("pictures").use { assertEquals("stopped", it.no()) }
        // Four, and not a fifth, but room again when one has gone.
        val four = List(4) { give(100, id = ID.replaceRange(0, 1, "$it")).apply { hear("go") } }
        give(100).use { assertEquals("busy", it.no()) }
        four[0].close()
        until("room") { give(100).use { it.hear()!!.getString("kind") == "go" } }
        // The line never waited for any of them.
        line.say("""{"kind":"ping","n":1}""")
        line.hear("pong")
        line.close()
        until { phone.desk.pc == null }
        four.drop(1).forEach { assertNull(runCatching { it.hear() }.getOrNull(), "they end with the line") }
        give(100).use { assertEquals("busy", it.no()) }
        // Somebody else, who gets through TLS only while somebody pairs.
        val other = Made()
        phone.door.pair()
        assertNull(runCatching { MadeUpPc(port, other).use { it.say("""{"kind":"lane","version":1,"life":"$life","for":"give","id":"$ID"}"""); it.hear() } }.getOrNull())
    }

    @Test fun theThreadsOfALaneEndWithIt() = each {
        fun all() = Thread.getAllStackTraces().keys.filter { it.isAlive && it.name in listOf("line", "says", "lane hears") }
        val before = all().toSet()
        fun ours() = all().count { it !in before }
        remote.browse(true)
        line.hear("browse")
        val p = lane("pictures").apply { hear("go") }
        val g = give(100).apply { hear("go") }
        send(-1, content(40_000_000).inputStream())
        val t = lane("take", line.hear("offer").getString("id")).apply { hear("go") }
        until("five of them") { ours() == 5 }
        listOf(p, g, t).forEach { it.close() }
        until("all have ended") { ours() == 0 }
        line.say("""{"kind":"ping","n":1}""")
        line.hear("pong")
    }

    @Test fun smallPicturesTheNewestFirst() = each {
        remote.browse(true)
        assertTrue(line.hear("browse").getBoolean("on"))
        val got = CopyOnWriteArrayList<String>()
        fun ask(i: Int) = remote.thumb("k$i") { got += "$i ${it?.size}" }
        val l = lane("pictures")
        l.hear("go")
        (1..200).forEach(::ask)
        // 24 are open, 100 wait, and those the person has scrolled past are dropped.
        until("dropped") { got.size == 76 }
        assertTrue(got.all { it.endsWith("null") })
        val first = List(24) { l.hear("thumb").getString("key") }
        // Whoever asks again gets the answer to the same question.
        val i = first[0].drop(1).toInt()
        remote.thumb("k$i") { got += "again ${it?.size}" }
        Thread.sleep(50)
        fun answer(key: String, n: Int) { l.say("""{"kind":"thumb","key":"$key","bytes":$n}"""); l.send(content(n)) }
        answer(first[0], 8123)
        assertEquals("k200", l.hear("thumb").getString("key"), "the newest")
        answer(first[1], 0)
        assertEquals("k199", l.hear("thumb").getString("key"))
        until { got.size == 79 }
        assertEquals(listOf("$i 8123", "again 8123", "${first[1].drop(1)} null"), got.drop(76))
        // The wrong one: nobody knows any more what is what.
        answer("k1", 5)
        assertNull(runCatching { l.hear() }.getOrNull())
        until { got.size == 79 + 24 }
        remote.browse(false)
        until("the rest") { got.size == 201 }
        assertFalse(line.hear("browse").getBoolean("on"))
    }

    @Test fun aSmallPictureThatIsTooLarge() = each {
        remote.browse(true)
        line.hear("browse")
        val l = lane("pictures")
        l.hear("go")
        val got = CopyOnWriteArrayList<ByteArray?>()
        remote.thumb("a") { got += it }
        l.hear("thumb")
        l.say("""{"kind":"thumb","key":"a","bytes":200001}""")
        until { got.size == 1 }
        assertNull(got[0])
        assertNull(runCatching { l.hear() }.getOrNull())
        assertNotNull(phone.desk.pc)
        // A new lane does it.
        val m = lane("pictures")
        m.hear("go")
        remote.thumb("a") { got += it }
        m.hear("thumb")
        m.say("""{"kind":"thumb","key":"a","bytes":200000}""")
        m.send(content(200_000))
        until { got.size == 2 }
        assertEquals(200_000, got[1]!!.size)
    }

    @Test fun namesAreNamesAndNoPaths() {
        for ((bad, good) in listOf(
            "harbour.jpg" to "harbour.jpg", "../../etc/hosts" to "hosts", "C:\\Boats\\sea.txt" to "sea.txt", ".." to "file", "" to "file", "a/" to "file",
            "con.txt" to "_con.txt", "COM1" to "_COM1", "nul" to "_nul", "console.txt" to "console.txt", "a\u0000b\nc.txt" to "abc.txt",
            "boat\u202Egpj.exe" to "boatgpj.exe", "a:b?.txt" to "a_b_.txt", "boat.txt. . " to "boat.txt", "\uD83D\uDEA2.png" to "\uD83D\uDEA2.png", "a\uD83D.png" to "a.png",
        )) assertEquals(good, Names.clean(bad))
        val long = Names.clean("\uD83D\uDEA2".repeat(90) + ".jpeg")
        assertTrue(long.toByteArray().size in 190..200 && long.endsWith("\uD83D\uDEA2.jpeg"), long)
        assertEquals("harbour (2).jpg", Names.numbered("harbour.jpg", 2))
        assertTrue(Names.numbered(long, 12).let { it.toByteArray().size <= 200 && it.endsWith(" (12).jpeg") })
        assertEquals("application/octet-stream", Names.type("image/jpeg\r\nx"))
    }

    private companion object { const val ID = "0123456789abcdef01234567" }
}
