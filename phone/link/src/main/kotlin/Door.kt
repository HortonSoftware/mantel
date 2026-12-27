package app.mantel.phone.link

import org.json.JSONException
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.Provider
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import javax.net.ssl.KeyManager
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import kotlin.concurrent.thread

/** The PC that we are paired with, by the SHA-256 of its certificate. */
data class Pin(val print: String, val name: String)

interface Pins {
    fun read(): Pin?
    fun write(pin: Pin?)
}

/** How far the pairing is. */
sealed interface Pairing {
    data object Off : Pairing
    data object Waiting : Pairing
    data class Compare(val code: String, val name: String) : Pairing
    /** Said here, not yet on the PC. */
    data class Said(val code: String) : Pairing
    data object Failed : Pairing
}

/** The six digits. The order is described in `crates/phone/src/pair.rs`. */
object Codes {
    fun commit(pc: ByteArray, phone: ByteArray, number: ByteArray) = sha256("mantel-phone commit 1".toByteArray(), pc, phone, number)
    fun code(pc: ByteArray, phone: ByteArray, ofPc: ByteArray, ofPhone: ByteArray): String {
        val h = sha256("mantel-phone code 1".toByteArray(), pc, phone, ofPc, ofPhone)
        val n = h.take(8).fold(0UL) { n, b -> (n shl 8) or b.toUByte().toULong() }
        return (n % 1_000_000UL).toString().padStart(6, '0')
    }
}

/**
 * Listens for the PC: TLS 1.3, and the certificate of the PC has to be the one from the pairing. Only while the person
 * waits for a PC anybody may knock, once, and then nothing is theirs until both have said that the code is the same.
 */
class Door(
    private val loop: Loop,
    private val pins: Pins,
    private val name: String,
    private val keys: Array<KeyManager>,
    /** Our own certificate. */
    certificate: X509Certificate,
    private val changed: () -> Unit,
    /** For the options of Android that Java does not have. */
    private val tune: (Socket) -> Unit = {},
    private val provider: Provider? = null,
) {
    private val us = sha256(certificate.encoded)
    private val busy = Semaphore(4)
    private var server: ServerSocket? = null
    @Volatile private var line: Line? = null
    @Volatile var pairing: Pairing = Pairing.Off
        private set
    private var until = 0L
    private var answer: CompletableFuture<Boolean>? = null

    val port get() = server?.localPort ?: 0
    val open get() = server?.isClosed == false

    private fun context(): SSLContext {
        val trust = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<X509Certificate>, type: String) {
                if (!welcome(sha256(chain[0].encoded).hex())) throw CertificateException("not ours")
            }
            override fun checkServerTrusted(chain: Array<X509Certificate>, type: String): Unit = throw CertificateException("we never call")
            override fun getAcceptedIssuers() = emptyArray<X509Certificate>()
        }
        val c = if (provider != null) SSLContext.getInstance("TLSv1.3", provider) else SSLContext.getInstance("TLSv1.3")
        c.init(keys, arrayOf(trust), SecureRandom())
        return c
    }
    private fun welcome(print: String) = print == pins.read()?.print || waiting()
    private fun waiting() = pairing == Pairing.Waiting && System.nanoTime() < until

    /** `at`: only for tests, which must not be heard outside of the computer. */
    fun open(port: Int, at: InetAddress? = null) {
        if (open) return
        val s = ServerSocket()
        s.reuseAddress = true
        s.bind(InetSocketAddress(at, port))
        server = s
        val context = context()
        thread(name = "door", isDaemon = true) {
            while (!s.isClosed) {
                val socket = try { s.accept() } catch (_: IOException) { if (s.isClosed) break else { Thread.sleep(1000); continue } }
                // On the network of a phone company nobody has a reason to call.
                if (!near(socket.inetAddress) || !busy.tryAcquire()) { socket.quietly(); continue }
                thread(name = "line", isDaemon = true) { greet(context, socket) }
            }
        }
    }
    fun close() {
        server?.runCatching { close() }
        server = null
        hangUp()
    }
    fun hangUp() { line?.close() }

    private fun greet(context: SSLContext, socket: Socket) {
        var known = false
        try {
            tune(socket)
            socket.tcpNoDelay = true
            socket.soTimeout = 10_000
            val s = context.socketFactory.createSocket(socket, socket.inetAddress.hostAddress, socket.port, true) as SSLSocket
            s.useClientMode = false
            s.needClientAuth = true
            s.enabledProtocols = arrayOf("TLSv1.3")
            s.startHandshake()
            // Asked again here: a session from before is not asked about, and the pairing may have ended meanwhile.
            val print = sha256(s.session.peerCertificates[0].encoded).hex()
            val l = Line(s)
            val first = l.hear() ?: return
            when (first.optString("kind")) {
                "hello" -> when {
                    print != pins.read()?.print -> l.last("refused", "unknown")
                    first.optInt("version") != VERSION -> l.last("refused", "version")
                    else -> {
                        known = true
                        busy.release()
                        s.soTimeout = 0
                        talk(l, first)
                    }
                }
                "pair" -> pair(l, print, first)
            }
        } catch (_: IOException) {
        } catch (_: JSONException) {
        } finally {
            socket.quietly()
            if (!known) busy.release()
        }
    }

    private fun talk(l: Line, hello: JSONObject) {
        // The PC has only one. If it calls again, the old one is dead, and we have not noticed.
        val before = synchronized(this) { line.also { line = l } }
        before?.close()
        l.write()
        loop.run {
            loop.hangUp = l::close
            it.open(hello, l::say)
        }
        try {
            while (true) {
                val m = l.hear() ?: break
                loop.run { if (line === l) it.hear(m) }
            }
        } finally {
            l.close()
            loop.run { if (line === l) { line = null; it.closed() } }
        }
    }

    // Pairing.

    /** The person waits for a PC. */
    fun pair() {
        synchronized(this) {
            answer = null
            until = System.nanoTime() + PATIENCE * 1_000_000_000
            pairing = Pairing.Waiting
        }
        changed()
    }
    /** The person says whether the code is the same, or does not want to any more. */
    fun say(same: Boolean) {
        synchronized(this) {
            val p = pairing
            if (!same) pairing = Pairing.Off else if (p is Pairing.Compare && p.code.isNotEmpty()) pairing = Pairing.Said(p.code) else return
            answer?.complete(same)
        }
        changed()
    }

    private fun pair(l: Line, print: String, first: JSONObject) {
        if (first.optInt("version") != VERSION) return l.last("refused", "version")
        val said = CompletableFuture<Boolean>()
        synchronized(this) {
            // One call for each time that the person asks for it.
            if (!waiting()) return l.last("refused", "closed")
            pairing = Pairing.Compare("", "")
            answer = said
        }
        var done = false
        try {
            l.timeout(10_000)
            val pc = print.unhex()!!
            val number = ByteArray(32).also { SecureRandom().nextBytes(it) }
            l.now(JSONObject().put("kind", "commit").put("name", name).put("hash", Codes.commit(pc, us, number).hex()))
            val theirs = l.hear()?.takeIf { it.optString("kind") == "nonce" }?.optString("value")?.unhex()?.takeIf { it.size == 32 } ?: return
            l.now(JSONObject().put("kind", "nonce").put("value", number.hex()))
            val who = first.optString("name").filter { !it.isISOControl() }.take(60).ifBlank { "PC" }
            synchronized(this) {
                if (answer !== said || pairing !is Pairing.Compare) return
                pairing = Pairing.Compare(Codes.code(pc, us, theirs, number), who)
            }
            changed()
            // Both ways at the same time: whoever says no first ends it for both.
            l.timeout(PATIENCE.toInt() * 1000)
            thread(name = "answer", isDaemon = true) {
                val same = runCatching { said.get(PATIENCE, TimeUnit.SECONDS) }.getOrDefault(false)
                runCatching { l.now(JSONObject().put("kind", if (same) "same" else "different")) }
                if (!same) l.close()
            }
            if (l.hear()?.optString("kind") == "same" && said.get(PATIENCE, TimeUnit.SECONDS)) {
                pins.write(Pin(print, who))
                done = true
                // Whoever was paired before is not any more.
                hangUp()
                // The PC hangs up when it has heard our word, too.
                l.hear()
            }
        } catch (_: Exception) {
            // The line broke, or nobody said anything.
        } finally {
            said.complete(false)
            // The person may be waiting for another PC already.
            val ours = synchronized(this) {
                // Off: the person did not want to, and knows.
                (answer === said).also { if (it) pairing = if (done || pairing == Pairing.Off) Pairing.Off else Pairing.Failed }
            }
            if (ours) changed()
        }
    }

    companion object {
        /** In seconds. */
        const val PATIENCE = 180L

        /** From a home network, or a private one over the internet. */
        fun near(a: InetAddress): Boolean {
            val b = a.address
            return a.isLoopbackAddress || a.isSiteLocalAddress || a.isLinkLocalAddress ||
                (b.size == 4 && b[0].toInt() == 100 && (b[1].toInt() and 0xc0) == 64) || // 100.64.0.0/10, as Tailscale has them
                (b.size == 16 && (b[0].toInt() and 0xfe) == 0xfc) // fc00::/7
        }
    }
}

private fun Socket.quietly() { runCatching { close() } }

/** One JSON object on each line. */
private class Line(private val socket: SSLSocket) {
    private val from: InputStream = BufferedInputStream(socket.inputStream)
    private val to = socket.outputStream
    private val waiting = LinkedBlockingQueue<ByteArray>(2000)
    @Volatile private var closed = false

    /** None: it has ended. */
    fun hear(): JSONObject? {
        val line = ByteArrayOutputStream()
        while (true) {
            val b = from.read()
            if (b < 0) return null
            if (b == '\n'.code) return JSONObject(line.toString("UTF-8"))
            if (line.size() >= MOST) throw IOException("too long")
            line.write(b)
        }
    }
    private fun bytes(m: JSONObject) = (m.toString() + "\n").toByteArray()

    /** Says it here and now. Only before `write`. */
    fun now(m: JSONObject) = synchronized(to) { to.write(bytes(m)); to.flush() }
    fun last(kind: String, why: String) {
        now(JSONObject().put("kind", kind).put("why", why))
        // The PC reads it and hangs up. Closing first could throw it away on the way.
        runCatching { hear() }
    }
    fun timeout(ms: Int) { socket.soTimeout = ms }

    /** From now on a thread of its own writes, so that nobody else ever waits for the network. */
    fun write() {
        thread(name = "says", isDaemon = true) {
            try {
                while (!closed) {
                    val b = waiting.take()
                    if (b.isEmpty()) break
                    to.write(b)
                    if (waiting.isEmpty()) to.flush()
                }
            } catch (_: IOException) {
                close()
            }
        }
    }
    fun say(m: JSONObject) {
        // One that takes nothing any more is gone.
        if (!waiting.offer(bytes(m))) close()
    }
    fun close() {
        if (closed) return
        closed = true
        waiting.clear()
        waiting.offer(ByteArray(0))
        // On a thread of its own: it says goodbye to the other side, and that is the network.
        thread(isDaemon = true) { runCatching { socket.close() } }
    }

    companion object { const val MOST = 64 * 1024 }
}
