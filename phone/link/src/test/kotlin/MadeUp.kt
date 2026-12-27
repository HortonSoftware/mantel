package app.mantel.phone.link

import java.io.File
import java.net.InetAddress
import java.nio.file.Files
import java.security.KeyStore
import java.security.Provider
import java.security.cert.X509Certificate
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import javax.net.ssl.KeyManager
import javax.net.ssl.KeyManagerFactory

/** A key and a certificate like those that the Android Keystore makes: P-256, signed by itself, good for signatures only. */
class Made {
    val keys: Array<KeyManager>
    val certificate: X509Certificate
    val key: java.security.PrivateKey
    init {
        val dir = Files.createTempDirectory("mantel-phone-key").toFile()
        val file = File(dir, "made-up.p12")
        val tool = File(System.getProperty("java.home"), "bin/keytool").path
        val done = ProcessBuilder(
            tool, "-genkeypair", "-alias", "a", "-keyalg", "EC", "-groupname", "secp256r1", "-dname", "CN=Mantel", "-validity", "9000",
            "-ext", "KU:critical=digitalSignature", "-storetype", "PKCS12", "-storepass", "made-up", "-keystore", file.path,
        ).inheritIO().start().waitFor()
        check(done == 0)
        val store = KeyStore.getInstance("PKCS12").apply { file.inputStream().use { load(it, "made-up".toCharArray()) } }
        dir.deleteRecursively()
        certificate = store.getCertificate("a") as X509Certificate
        key = store.getKey("a", "made-up".toCharArray()) as java.security.PrivateKey
        keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(store, "made-up".toCharArray()) }.keyManagers
    }
}

/** A whole phone but for Android, on 127.0.0.1. Cancelling one takes it away, as Android would. */
class MadeUpPhone(provider: Provider? = null, made: Made = Made(), val tell: (String) -> Unit = {}) : Phone {
    @Volatile var pin: Pin? = null
    @Volatile var deaf = false
    /** How often the phone was kept awake. */
    val stirred = AtomicInteger()
    val lines = CopyOnWriteArrayList<String>()
    override val name = "Made-up phone"
    override fun addresses() = listOf("127.0.0.1:${door.port}")
    override fun unrestricted() = true
    override fun state() = "deep_idle"
    override fun run() = System.nanoTime() / 1_000_000
    override fun cancel(keys: List<String>) = keys.forEach { k -> say("cancel $k"); if (!deaf) loop.run { it.removed(k) } }
    override fun trial(): Boolean {
        for ((i, t) in listOf("here", "there").withIndex()) loop.run { it.posted(Seen("trial$i", "app.mantel.phone", "Mantel", "Test", "", 5, quiet = true, trial = t)) }
        return true
    }
    override fun endTrial() = listOf("trial0", "trial1").forEach { k -> loop.run { it.removed(k) } }
    override val life = "life${System.nanoTime()}"
    /** As if the network died right after the app got it. */
    @Volatile var breaks = false
    override fun press(key: String, act: String, text: String?): String {
        say("press $key ${text ?: act}")
        if (breaks) door.close()
        return "done"
    }
    override fun ring(on: Boolean): Boolean { say("ring $on"); return true }
    override fun copy(text: String, secret: Boolean): Boolean { say("copy ${text.length} ${text.take(40)}"); return true }
    override fun given(how: String) { say("given $how") }
    override fun forgotten() { pin = null; loop.hangUp(); say("forgotten") }
    override fun changed() = say(if (desk.pc != null) "up" else "down")
    private fun say(s: String) { if (lines.lastOrNull() != s) { lines += s; tell(s) } }

    val desk = Desk(this, Record(null, System::currentTimeMillis))
    val loop = Loop(desk, ::run) { stirred.incrementAndGet() }
    val door: Door = Door(loop, object : Pins {
        override fun read() = pin
        override fun write(pin: Pin?) { this@MadeUpPhone.pin = pin }
    }, name, made.keys, made.certificate, { said() }, provider = provider)

    private fun said() = say(when (val p = door.pairing) {
        Pairing.Off -> "pairing off"
        Pairing.Waiting -> "waiting"
        is Pairing.Compare -> "code ${p.code}"
        is Pairing.Said -> "said"
        Pairing.Failed -> "failed"
    })
    fun start(port: Int = 0): Int {
        door.open(port, InetAddress.getByName("127.0.0.1"))
        // Android says once what is there. A door that is opened again changes nothing about that.
        if (port == 0) loop.run { it.listening(emptyList()) }
        return door.port
    }
    fun stop() { door.close(); loop.stop() }
}

/** For the tests of the PC: it is told what to do on standard input, and says what happens. Ends with its input. */
fun main() {
    val phone = MadeUpPhone(System.getenv("MANTEL_TLS")?.let { org.conscrypt.Conscrypt.newProvider() }, tell = { println(it); System.out.flush() })
    println("port ${phone.start()}")
    System.out.flush()
    for (l in generateSequence(::readlnOrNull)) {
        val w = l.split(" ", limit = 3)
        when (w[0]) {
            "pair" -> phone.door.pair()
            "same" -> phone.door.say(true)
            "different" -> phone.door.say(false)
            "post" -> phone.loop.run { it.posted(Seen(w[1], "example.mail", "Mail", w[2], "", System.currentTimeMillis())) }
            "chat" -> phone.loop.run {
                it.posted(Seen(w[1], "example.chat", "Chat", "Robin", w[2], System.currentTimeMillis(), acts = listOf(Act("to-robin", "Reply", true), Act("read", "Mark as read")), lines = listOf("Tea?", w[2])))
            }
            "breaks" -> phone.breaks = true
            "silence" -> phone.loop.run { it.silence() }
            "give" -> phone.loop.run { it.give(w[1], false) }
            "remove" -> phone.loop.run { it.removed(w[1]) }
            "forget" -> phone.door.forget()
            "hangup" -> phone.door.hangUp()
            "close" -> phone.door.close()
            "open" -> phone.start(w[1].toInt())
        }
    }
    phone.stop()
}
