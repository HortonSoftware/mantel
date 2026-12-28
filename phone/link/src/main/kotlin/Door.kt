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
import java.util.concurrent.ScheduledThreadPoolExecutor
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
    /** Those that have not shown yet who they are, the oldest first. */
    private val callers = ArrayList<Socket>()
    /** For what has a time limit. */
    private val clock = ScheduledThreadPoolExecutor(1) { r -> Thread(r, "limits").apply { isDaemon = true } }.apply { removeOnCancelPolicy = true }
    private var server: ServerSocket? = null
    @Volatile private var line: Line? = null
    @Volatile var pairing: Pairing = Pairing.Off
        private set
    private var until = 0L
    private var answer: CompletableFuture<Boolean>? = null
    /** The line that `answer` is about. */
    private var asking: Line? = null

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
                if (!near(socket.inetAddress)) { socket.quietly(); continue }
                // Always room for a new one, or strangers could keep the PC out.
                synchronized(callers) {
                    callers += socket
                    if (callers.size > CALLERS) callers.removeAt(leaves(callers.map { it.inetAddress })) else null
                }?.quietly()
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
    /** The person does not want the PC any more. It is told, if it is there. */
    fun forget() {
        pins.write(null)
        loop.run {
            val l = line ?: return@run
            line = null
            it.closed()
            l.say(JSONObject().put("kind", "forget"))
            // The PC hangs up when it has read that. Doing it first could throw the word away on the way.
            clock.schedule(l::close, 5, TimeUnit.SECONDS)
        }
    }

    private fun greet(context: SSLContext, socket: Socket) {
        // For all of it until we know who it is. A limit for each read would let somebody go on for ever, byte by byte.
        val limit = clock.schedule({ socket.quietly() }, 10, TimeUnit.SECONDS)
        fun known() { synchronized(callers) { callers -= socket } }
        try {
            tune(socket)
            socket.tcpNoDelay = true
            val s = context.socketFactory.createSocket(socket, socket.inetAddress.hostAddress, socket.port, true) as SSLSocket
            s.useClientMode = false
            s.needClientAuth = true
            s.enabledProtocols = arrayOf("TLSv1.3")
            s.startHandshake()
            // Asked again here: a session from before is not asked about, and the pairing may have ended meanwhile.
            val print = sha256(s.session.peerCertificates[0].encoded).hex()
            val l = Line(s, print)
            val first = l.hear() ?: return
            when (first.optString("kind")) {
                "hello" -> when {
                    print != pins.read()?.print -> l.last("refused", "unknown")
                    first.optInt("version") != VERSION -> l.last("refused", "version")
                    else -> {
                        known()
                        limit.cancel(false)
                        talk(l, first)
                    }
                }
                // Those that wait for a yes on the six digits get none.
                "lane" -> if (print == pins.read()?.print) lane(l, socket, first) { known(); limit.cancel(false) }
                "pair" -> pair(l, print, first, ::known) { limit.cancel(false) }
            }
        } catch (_: IOException) {
        } catch (_: JSONException) {
        } finally {
            socket.quietly()
            limit.cancel(false)
            known()
        }
    }

    private fun talk(l: Line, hello: JSONObject) {
        // The PC has only one. If it calls again, the old one is dead, and we have not noticed.
        val before = synchronized(this) { line.also { line = l } }
        before?.close()
        // It is ours, so it may say more at once.
        l.most = MOST
        l.write()
        loop.run {
            // Replaced or forgotten meanwhile.
            if (line !== l || pins.read() == null) { l.close(); return@run }
            loop.hangUp = l::close
            it.open(hello) { m -> loop.stir(); l.say(m) }
        }
        try {
            while (true) {
                val m = l.hear() ?: break
                loop.stir()
                loop.run { if (line === l) it.hear(m) }
            }
        } finally {
            l.close()
            loop.run { if (line === l) { line = null; it.closed() } }
        }
    }

    /** Only next to the line of the same PC. `through`: it is one of ours, and has other limits now. */
    private fun lane(l: Line, socket: Socket, first: JSONObject, through: () -> Unit) {
        val said = CompletableFuture<Admitted>()
        val there = loop.take { d -> said.complete(if (line?.print == l.print) d.far.lane(first, l, socket) else Admitted(null)) }
        val a = if (there) said.get() else Admitted(null)
        val lane = a.lane ?: return l.last("no", a.why)
        through()
        val watch = clock.scheduleWithFixedDelay({ lane.tick(loop.stir) }, 0, 1, TimeUnit.SECONDS)
        try { lane.run() } finally {
            watch.cancel(false)
            lane.end()
        }
    }

    // Pairing.

    /** The person waits for a PC. */
    fun pair() {
        synchronized(this) {
            drop()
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
            if (!same) {
                drop()
                pairing = Pairing.Off
            } else if (p is Pairing.Compare && p.code.isNotEmpty()) {
                pairing = Pairing.Said(p.code)
                answer?.complete(true)
            } else return
        }
        changed()
    }
    /** Ends the pairing that goes on, if there is one. */
    private fun drop() {
        answer?.complete(false)
        // We have said yes already, and there is no taking it back but by hanging up.
        if (pairing is Pairing.Said) asking?.close()
    }

    /** `chosen`: the person waits for this one. `through`: it has said all that needs no person. */
    private fun pair(l: Line, print: String, first: JSONObject, chosen: () -> Unit, through: () -> Unit) {
        if (first.optInt("version") != VERSION) return l.last("refused", "version")
        val said = CompletableFuture<Boolean>()
        synchronized(this) {
            // One call for each time that the person asks for it.
            if (!waiting()) return l.last("refused", "closed")
            pairing = Pairing.Compare("", "")
            answer = said
            asking = l
        }
        chosen()
        var done = false
        try {
            val pc = print.unhex()!!
            val number = ByteArray(32).also { SecureRandom().nextBytes(it) }
            l.now(JSONObject().put("kind", "commit").put("name", name).put("hash", Codes.commit(pc, us, number).hex()))
            val theirs = l.hear()?.takeIf { it.optString("kind") == "nonce" }?.optString("value")?.unhex()?.takeIf { it.size == 32 } ?: return
            l.now(JSONObject().put("kind", "nonce").put("value", number.hex()))
            through()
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
                synchronized(this) {
                    // The person may have changed their mind since they said yes.
                    if (answer !== said || pairing !is Pairing.Said) return
                    pins.write(Pin(print, who))
                    done = true
                    pairing = Pairing.Off
                }
                changed()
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
                if (asking === l) asking = null
                // Off: the person did not want to, and knows.
                (answer === said).also { if (it) pairing = if (done || pairing == Pairing.Off) Pairing.Off else Pairing.Failed }
            }
            if (ours) changed()
        }
    }

    companion object {
        /** In bytes, for a line of the PC. */
        const val MOST = 1024 * 1024
        /** In seconds. */
        const val PATIENCE = 180L
        /** So many may be at the door at the same time. */
        const val CALLERS = 8

        /** Which of the callers has to go: the oldest from the address that has the most. So one device alone only pushes out itself. */
        fun leaves(from: List<InetAddress>): Int = from.indexOf(from.groupBy { it }.maxBy { it.value.size }.key)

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

/** One JSON object on each line, and on lanes also bytes. `print`: who is there. */
internal class Line(private val socket: SSLSocket, val print: String) {
    private val from: InputStream = BufferedInputStream(socket.inputStream)
    private val to = socket.outputStream
    private val waiting = LinkedBlockingQueue<ByteArray>(2000)
    @Volatile private var closed = false
    /** Of somebody that we do not know yet we do not listen to more. */
    @Volatile var most = 64 * 1024

    /** None: it has ended. */
    fun hear(): JSONObject? {
        val line = ByteArrayOutputStream()
        while (true) {
            val b = from.read()
            if (b < 0) return null
            if (b == '\n'.code) return JSONObject(line.toString("UTF-8"))
            if (line.size() >= most) throw IOException("too long")
            line.write(b)
        }
    }
    /** Bytes that follow a line. Less than 0: it has ended. */
    fun read(into: ByteArray, at: Int, count: Int) = from.read(into, at, count)
    fun send(b: ByteArray, count: Int) = synchronized(to) { to.write(b, 0, count); to.flush() }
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
}
