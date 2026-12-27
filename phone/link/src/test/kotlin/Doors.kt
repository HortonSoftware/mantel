package app.mantel.phone.link

import org.conscrypt.Conscrypt
import org.json.JSONObject
import java.io.IOException
import java.net.InetAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.security.Provider
import java.security.SecureRandom
import java.security.cert.X509Certificate
import java.util.concurrent.CountDownLatch
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLException
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The real line on 127.0.0.1, once with the TLS of Java and once with Conscrypt, which Android has. */
class Doors {
    private class Pc(port: Int, val made: Made, protocol: String = "TLSv1.3") {
        lateinit var theirs: X509Certificate
        val socket: SSLSocket
        init {
            val all = object : X509TrustManager {
                override fun checkClientTrusted(c: Array<X509Certificate>, t: String) = Unit
                override fun checkServerTrusted(c: Array<X509Certificate>, t: String) { theirs = c[0] }
                override fun getAcceptedIssuers() = emptyArray<X509Certificate>()
            }
            val c = SSLContext.getInstance("TLS").apply { init(made.keys, arrayOf(all), SecureRandom()) }
            socket = c.socketFactory.createSocket(InetAddress.getByName("127.0.0.1"), port) as SSLSocket
            socket.enabledProtocols = arrayOf(protocol)
            socket.soTimeout = 10_000
        }
        private val from by lazy { socket.inputStream.bufferedReader() }
        fun say(s: String) = socket.outputStream.run { write((s + "\n").toByteArray()); flush() }
        fun hear(): JSONObject? = from.readLine()?.let(::JSONObject)
        fun hear(kind: String): JSONObject = generateSequence { hear() }.first { it.getString("kind") == kind }
    }
    private val pc = Made()

    private fun until(what: () -> Boolean) {
        val end = System.nanoTime() + 10_000_000_000
        while (!what()) { check(System.nanoTime() < end) { "it did not happen" }; Thread.sleep(5) }
    }
    private fun each(test: (MadeUpPhone, Int) -> Unit) = listOf<Provider?>(null, Conscrypt.newProvider()).forEach {
        val phone = MadeUpPhone(it)
        try { test(phone, phone.start()) } finally { phone.stop() }
    }
    private fun print(c: X509Certificate) = sha256(c.encoded).hex()
    private val hello = """{"kind":"hello","version":1,"name":"PC","seen":0}"""

    private fun MadeUpPhone.pairing(port: Int): Pair<Pc, String> {
        door.pair()
        val p = Pc(port, pc)
        p.say("""{"kind":"pair","version":1,"name":"PC"}""")
        val commit = p.hear()!!.getString("hash")
        val mine = ByteArray(32) { 9 }
        p.say(JSONObject().put("kind", "nonce").put("value", mine.hex()).toString())
        val number = p.hear()!!.getString("value").unhex()!!
        val (us, them) = sha256(pc.certificate.encoded) to sha256(p.theirs.encoded)
        assertEquals(commit, Codes.commit(us, them, number).hex())
        return p to Codes.code(us, them, mine, number)
    }

    @Test fun pairedWhenBothSaySo() = each { phone, port ->
        val (p, code) = phone.pairing(port)
        until { (phone.door.pairing as? Pairing.Compare)?.code?.isNotEmpty() == true }
        assertEquals(code, assertIs<Pairing.Compare>(phone.door.pairing).code)
        p.say("""{"kind":"same"}""")
        Thread.sleep(50)
        assertNull(phone.pin, "only one of them has said so")
        phone.door.say(true)
        assertEquals("same", p.hear()!!.getString("kind"))
        until { phone.pin != null }
        assertEquals(Pin(print(pc.certificate), "PC"), phone.pin)
        p.socket.close()
        until { phone.door.pairing == Pairing.Off }

        val again = Pc(port, pc)
        again.say(hello)
        assertEquals("hello", again.hear()!!.getString("kind"))
        assertEquals("deep_idle", again.hear("record").getJSONArray("lines").getJSONObject(0).getString("state"))
        phone.loop.run { it.posted(Seen("k", "example.mail", "Mail", "Boat", "", 3)) }
        assertEquals("Boat", again.hear("posted").getJSONObject("notice").getString("title"))
        again.say("""{"kind":"dismiss","n":1,"id":"${short("k")}","stamp":3}""")
        assertEquals("done", again.hear("dismissed").getString("how"))
        // The same PC calls again: the old line is dead.
        val third = Pc(port, pc)
        third.say(hello)
        third.hear("all")
        assertNull(generateSequence { runCatching { again.hear() }.getOrNull() }.lastOrNull()?.takeIf { it.getString("kind") == "posted" })
        assertEquals("up", phone.lines.last())
        third.socket.close()
    }

    @Test fun notPairedWhenOneSaysNo() = each { phone, port ->
        val (p, _) = phone.pairing(port)
        until { (phone.door.pairing as? Pairing.Compare)?.code?.isNotEmpty() == true }
        phone.door.say(false)
        assertEquals("different", p.hear()!!.getString("kind"))
        until { "pairing off" in phone.lines }
        val (q, _) = phone.pairing(port)
        until { (phone.door.pairing as? Pairing.Compare)?.code?.isNotEmpty() == true }
        q.say("""{"kind":"different"}""")
        until { phone.door.pairing == Pairing.Failed }
        assertNull(phone.pin)
        // And only one try each time that the person asks for it.
        assertFalse(runCatching { val r = Pc(port, pc); r.say("""{"kind":"pair","version":1,"name":"PC"}"""); r.hear()!!.getString("kind") }.getOrNull() == "commit")
    }

    @Test fun cancelledAfterSameIsNotPaired() = each { phone, port ->
        // Cancel, and Pair again in its place.
        for (instead in listOf({ phone.door.say(false) }, { phone.door.pair() })) {
            val (p, _) = phone.pairing(port)
            until { (phone.door.pairing as? Pairing.Compare)?.code?.isNotEmpty() == true }
            phone.door.say(true)
            assertEquals("same", p.hear()!!.getString("kind"))
            instead()
            val now = phone.door.pairing
            runCatching { p.say("""{"kind":"same"}""") }
            assertNull(runCatching { p.hear() }.getOrNull(), "the line ends")
            Thread.sleep(100)
            assertNull(phone.pin)
            assertEquals(now, phone.door.pairing)
        }
    }

    @Test fun strangersDoNotKeepThePcOut() = each { phone, port ->
        phone.pin = Pin(print(pc.certificate), "PC")
        val start = System.nanoTime()
        // Each begins a TLS record and then says one byte now and then.
        val strangers = List(12) { Socket(InetAddress.getByName("127.0.0.1"), port).apply { soTimeout = 1; getOutputStream().write(byteArrayOf(22, 3, 1, 2, 0, 1)) } }
        Thread.sleep(200)
        val p = Pc(port, pc)
        p.say(hello)
        assertEquals("hello", p.hear()!!.getString("kind"))
        // Slow ones are not waited for, however often they say something.
        fun gone(s: Socket) = try { s.getOutputStream().write(0); s.getInputStream().read() < 0 } catch (_: SocketTimeoutException) { false } catch (_: IOException) { true }
        val left = strangers.toMutableList()
        while (left.isNotEmpty()) {
            check(System.nanoTime() - start < 15_000_000_000) { "${left.size} are still there" }
            left.removeAll(::gone)
            Thread.sleep(500)
        }
        p.say("""{"kind":"ping","n":1}""")
        assertEquals("pong", p.hear("pong").getString("kind"), "the PC stays")
        p.socket.close()
    }

    @Test fun awakeOnlyForWhatIsSaidOrHeard() = each { phone, port ->
        fun post(key: String, title: String, leftOut: Boolean) = phone.loop.run { it.posted(Seen(key, "example.mail", "Mail", title, "", 1, leftOut = leftOut)) }
        fun settled() = CountDownLatch(1).let { l -> phone.loop.run { l.countDown() }; l.await(); phone.stirred.get() }
        repeat(10) { post("speed", "$it", true) }
        post("a", "Boat", false)
        assertEquals(0, settled(), "nobody is there")
        phone.pin = Pin(print(pc.certificate), "PC")
        val p = Pc(port, pc)
        p.say(hello)
        p.hear("all")
        val before = settled()
        assertTrue(before > 0)
        repeat(10) { post("speed", "$it", true) }
        assertEquals(before, settled(), "left out")
        post("a", "Boats", false)
        assertEquals("Boats", p.hear("posted").getJSONObject("notice").getString("title"))
        assertEquals(before + 1, settled())
        p.say("""{"kind":"got","n":1}""")
        until { phone.stirred.get() == before + 2 }
        p.socket.close()
    }

    @Test fun forgottenHereIsSaidThere() = each { phone, port ->
        phone.pin = Pin(print(pc.certificate), "PC")
        val p = Pc(port, pc)
        p.say(hello)
        p.hear("all")
        phone.door.forget()
        assertNull(phone.pin)
        assertEquals("forget", p.hear()!!.getString("kind"))
        until { phone.desk.pc == null }
        // What comes after is not for a PC that is not ours any more, also while the line is still open.
        phone.loop.run { it.posted(Seen("k", "example.mail", "Mail", "Boat", "", 3)) }
        assertNull(p.hear(), "and the phone hangs up if the PC does not")
        p.socket.close()
    }

    @Test fun nobodyElseGetsIn() = each { phone, port ->
        phone.pin = Pin("00".repeat(32), "Other PC")
        for (first in listOf(hello, """{"kind":"pair","version":1,"name":"PC"}""")) {
            val heard = runCatching { val p = Pc(port, pc); p.say(first); p.hear() }
            assertTrue(heard.isFailure || heard.getOrNull() == null, "$heard")
        }
        // While somebody pairs a stranger comes as far as TLS, and no further.
        phone.door.pair()
        val p = Pc(port, pc)
        p.say(hello)
        assertEquals("unknown", p.hear()!!.getString("why"))
        phone.pin = Pin(print(pc.certificate), "PC")
        assertFailsWithTls { val old = Pc(port, pc, "TLSv1.2"); old.say(hello); old.hear() }
        assertFalse("up" in phone.lines)
    }
    private fun assertFailsWithTls(f: () -> Unit) = assertTrue(runCatching(f).exceptionOrNull() is SSLException)
}
