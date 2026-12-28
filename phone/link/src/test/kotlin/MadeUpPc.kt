package app.mantel.phone.link

import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.net.InetAddress
import java.security.SecureRandom
import java.security.cert.X509Certificate
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager

/** One connection of a made-up PC. */
class MadeUpPc(port: Int, val made: Made, protocol: String = "TLSv1.3") : AutoCloseable {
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
    private val from by lazy { BufferedInputStream(socket.inputStream) }
    fun say(s: String) = send((s + "\n").toByteArray())
    fun hear(): JSONObject? {
        val line = ByteArrayOutputStream()
        while (true) {
            val b = from.read()
            if (b < 0) return null
            if (b == '\n'.code) return JSONObject(line.toString("UTF-8"))
            line.write(b)
        }
    }
    fun hear(kind: String): JSONObject = generateSequence { hear() }.first { it.getString("kind") == kind }

    // What lanes have besides.

    fun send(b: ByteArray) = socket.outputStream.run { write(b); flush() }
    fun take(count: Int): ByteArray = from.readNBytes(count).also { check(it.size == count) { "cut off" } }
    fun piece(b: ByteArray) = send(number(b.size) + b)
    /** The end of a file and its sum. */
    fun sum(all: ByteArray) = send(number(0) + sha256(all))
    /** Everything that the phone sends, checked. None: it has given up. */
    fun file(): ByteArray? {
        val all = ByteArrayOutputStream()
        while (true) {
            val n = take(4).fold(0) { n, x -> (n shl 8) or (x.toInt() and 0xff) }
            if (n == -1) return null
            if (n == 0) break
            check(n in 1..262_144)
            all.write(take(n))
        }
        check(take(32).contentEquals(sha256(all.toByteArray()))) { "wrong sum" }
        return all.toByteArray()
    }
    override fun close() = socket.close()

    companion object {
        fun number(n: Int) = ByteArray(4) { (n ushr (24 - 8 * it)).toByte() }
    }
}
