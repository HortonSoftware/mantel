package app.mantel.phone.link

import java.io.File
import java.net.InetAddress
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

class Pure {
    private fun one(key: String, title: String = "Boat", posted: Long = 1, group: String? = null, summary: Boolean = false, once: Boolean = false, leftOut: Boolean = false) =
        Seen(key, "example.mail", "Mail", title, "", posted, group, summary, once = once, leftOut = leftOut)
    private fun List<Change>.ids() = map { when (it) { is Change.Posted -> "+" + it.notice.seen.key; is Change.Removed -> "-" + it.id.take(4) } }

    @Test fun bothLanguagesMakeTheSameCode() {
        val (commit, code) = File(System.getProperty("samples"), "code.txt").readLines()
        fun of(b: Int) = ByteArray(32) { b.toByte() }
        assertEquals(commit, Codes.commit(of(1), of(2), of(4)).hex())
        assertEquals(code, Codes.code(of(1), of(2), of(3), of(4)))
        assertEquals(of(171).toList(), of(171).hex().unhex()!!.toList())
        assertNull("zz".unhex())
    }

    @Test fun aGroupIsShownByItsMembers() {
        val s = Shelf()
        assertEquals(emptyList(), s.posted(one("sum", group = "g", summary = true), 0), "the summary waits for its members")
        assertEquals(listOf("+a"), s.posted(one("a", group = "g"), 10).ids())
        s.posted(one("b", group = "g"), 20)
        assertEquals(listOf("a"), assertIs<Way.Cancel>(s.dismiss(short("a"), 1)).keys)
        s.removed("a", 30)
        assertEquals(listOf("b", "sum"), assertIs<Way.Cancel>(s.dismiss(short("b"), 1)).keys, "the last takes the summary with it")
        s.removed("b", 40)
        assertEquals(Shelf.PATIENCE + 40, s.due())
        assertEquals(emptyList(), s.removed("sum", 50))
        assertNull(s.due())
    }

    @Test fun aSummaryThatStaysAloneIsShown() {
        val s = Shelf()
        s.posted(one("sum", group = "g", summary = true), 0)
        assertEquals(emptyList(), s.refresh(Shelf.PATIENCE - 1))
        assertEquals(listOf("+sum"), s.refresh(Shelf.PATIENCE).ids())
        assertNull(s.due())
        assertEquals(listOf("+sum"), Shelf().all(listOf(one("sum", group = "g", summary = true)), 0).ids(), "and at once if it was there before")
    }

    @Test fun onlyWhatIsDifferentIsSaid() {
        val s = Shelf()
        s.posted(one("a"), 0)
        assertEquals(emptyList(), s.posted(one("a", posted = 2), 1))
        assertEquals(1, s.notices().single().seen.posted, "the PC has the first version")
        s.posted(one("a", "Boats", 3, once = true), 2)
        assertEquals(1L, s.notices().single().time, "the app says that it is no news")
        s.posted(one("a", "Ships", 4), 3)
        assertEquals(4L, s.notices().single().time)
        assertEquals(Way.Newer, s.dismiss(short("a"), 3))
        assertEquals(emptyList(), s.posted(one("music", leftOut = true), 4))
        assertEquals(1, s.posted(one("a", leftOut = true), 5).size, "it goes on now, so it is not for the PC any more")
        assertEquals(Way.Missing, s.dismiss(short("a"), 4))
    }

    @Test fun whatIsSentIsShortAndSaysNothingOfTheKey() {
        val n = Notice(one("0|example.mail|1|Robin|10", "x".repeat(199) + "\uD83D\uDEA2", group = "Robin"), "id", 1).json()
        assertEquals(199, n.getString("title").length)
        assertFalse(n.toString().contains("Robin"))
    }

    @Test fun aBrowserSaysWhichSiteItIs() {
        for (t in listOf("p#https://harbour.example/#1news", "pb#https://harbour.example/#07", "n#https://harbour.example#token")) assertEquals("https://harbour.example/", site("com.android.chrome", t), t)
        for (t in listOf(null, "", "news", "p#http://harbour.example/#1", "p#https://a@b.example/#1", "p#https://harbour.example/", "x p#https://harbour.example/#1")) assertNull(site("com.android.chrome", t), t)
        assertNull(site("example.app", "p#https://harbour.example/#1"))
    }

    @Test fun aLineWithEverythingStaysShortEnough() {
        val long = "\uD83D\uDEA2".repeat(500)
        val all = (0 until 300).map { Notice(one("$it").copy(text = "x", acts = listOf(Act("a", "Reply", true)), lines = List(9) { long }), "$it", it.toLong()) }
        val json = all.json()
        assertTrue(json.toString().toByteArray().size < 900_000)
        assertEquals(5, json.getJSONObject(299).getJSONArray("lines").length(), "the newest has everything")
        assertFalse(json.getJSONObject(0).has("acts"))
        assertFalse(all.json(false).toString().contains("acts"))
    }

    @Test fun onlyNearAddressesMayCall() {
        val near = listOf("127.0.0.1", "192.168.1.5", "10.1.2.3", "172.20.0.1", "169.254.3.4", "100.100.1.2", "fd7a:115c:a1e0::1", "fe80::1", "::1")
        val far = listOf("8.8.8.8", "100.128.0.1", "100.63.0.1", "2001:db8::1", "172.32.0.1")
        near.forEach { assertTrue(Door.near(InetAddress.getByName(it)), it) }
        far.forEach { assertFalse(Door.near(InetAddress.getByName(it)), it) }
    }

    @Test fun oneDeviceAloneOnlyPushesOutItself() {
        fun leaves(vararg last: Int) = Door.leaves(last.map { InetAddress.getByName("192.0.2.$it") })
        assertEquals(1, leaves(7, 8, 8, 8))
        assertEquals(0, leaves(8, 8, 8, 7))
        assertEquals(0, leaves(5, 6, 8, 7), "the oldest if all are alike")
    }

    @Test fun theRecordStaysAndDoesNotGrowForEver() {
        val f = Files.createTempFile("mantel-phone", ".jsonl").toFile()
        val r = Record(f) { 7 }
        repeat(2 * Record.MOST + 5) { r.add("posted", 1, "awake") }
        val again = Record(f) { 7 }
        assertEquals(5, again.after(2L * Record.MOST).length())
        assertTrue(f.readLines().size in Record.MOST..Record.MOST + 6)
        assertEquals(Record.MOST, again.after(1_000_000).length(), "a PC from before the app was installed anew")
        again.add("up")
        assertEquals(2L * Record.MOST + 6, again.after(2L * Record.MOST + 5).getJSONObject(0).getLong("n"))
        f.delete()
    }
}
