package app.mantel.phone.link

import java.io.File
import java.net.InetAddress
import java.nio.file.Files
import java.security.KeyStore
import java.security.Provider
import java.security.cert.X509Certificate
import java.util.concurrent.ConcurrentHashMap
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
    /** What was last said about each thing, so that it is only said when it is different. */
    private val told = ConcurrentHashMap<String, String>()
    private fun tellNew(what: String, s: String?) { if (s != null && told.put(what, s) != s) say(s) }
    override fun changed() {
        tellNew("line", if (desk.pc != null) "up" else "down")
        val r = desk.remote
        tellNew("playing", r.playing?.run { "playing $playing $position $title" })
        tellNew("cover", r.cover?.let { "cover ${it.size}" })
        tellNew("volume", r.volume?.run { "volume $level $muted" })
        tellNew("pc", r.state?.run { "pc clip=$clip recording=$recording can=${can.joinToString(",")} workspaces=${workspaces.joinToString(",") { it.id }}" })
        tellNew("fresh", r.fresh.takeIf { it > 0 }?.let { "fresh $it" })
        // Not how far they are: that would be other lines each time.
        for (t in r.transfers.asReversed()) tellNew(t.id, "file ${t.state} ${t.why ?: "-"} ${t.name}")
    }
    fun say(s: String) { if (lines.lastOrNull() != s) { lines += s; tell(s) } }

    /** Where files go: a folder of its own, away with `stop`. */
    val folder: File by lazy { Files.createTempDirectory("mantel-phone-made-up").toFile() }
    @Volatile var room = true
    @Volatile var writes = true
    /** So long each piece takes, in milliseconds, to write and to read. */
    @Volatile var slow = 0L
    /** How many half files there are. */
    val half = AtomicInteger()
    private val store = object : Store {
        override fun slot(name: String, type: String, size: Long): Slot {
            if (!room) throw NoRoom()
            val part = File.createTempFile("half", ".part", folder)
            val to = part.outputStream()
            half.incrementAndGet()
            return object : Slot {
                override fun write(bytes: ByteArray, from: Int, count: Int) { Thread.sleep(slow); if (writes) to.write(bytes, from, count) else throw NoRoom() }
                override fun finish(): String {
                    to.close()
                    val file = generateSequence(1) { it + 1 }.map { File(folder, if (it == 1) name else Names.numbered(name, it)) }.first { !it.exists() }
                    Files.move(part.toPath(), file.toPath())
                    half.decrementAndGet()
                    val all = file.readBytes()
                    say("kept ${all.size} ${sha256(all).hex()} $type ${file.name}")
                    return file.path
                }
                override fun drop() { to.close(); part.delete(); half.decrementAndGet() }
            }
        }
    }
    val desk = Desk(this, Record(null, System::currentTimeMillis), store)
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
    fun stop() {
        door.close()
        loop.stop()
        folder.deleteRecursively()
    }
}

/** Bytes for a file, the same for the same size. */
fun content(size: Int) = ByteArray(size) { (it * 31 + it / 251).toByte() }
/** The same, as slowly as the phone is told to be. */
private fun MadeUpPhone.read(size: Int) = object : java.io.ByteArrayInputStream(content(size)) {
    override fun read(b: ByteArray, off: Int, len: Int): Int { Thread.sleep(slow); return super.read(b, off, len) }
}

/**
 * For the tests of the PC: it is told what to do on standard input, and says what happens. Ends with its input.
 *
 * | It is told | It says |
 * | --- | --- |
 * | `watch true false` | what is new, whenever it is: `playing true 61000 Harbour`, `cover 8123`, `volume 0.4 false`, `pc clip=true …`, `fresh 1` |
 * | `tap volume 0.4` | |
 * | `do workspace w1` | `did workspace ok`, or why not in place of `ok` |
 * | `shots 60 capture/41` | `shots true capture/40,capture/39`, first whether there are more |
 * | `delete capture/41` | `deleted capture/41 ok` |
 * | `browse true`, `thumb capture/41` | `thumb capture/41 8123`, 0 if there is none |
 * | `send 310442 harbour.jpg` | `file Waiting - harbour.jpg`, `file Going …`, `file Done …`, `file Failed full …`; its bytes are `content` |
 * | `fetch capture/41 shot.png` | the same, and for every file that comes `kept <bytes> <sha-256> <type> <name>` |
 * | `stop harbour.jpg` | |
 * | `room false` | nothing fits any more |
 * | `slow 20` | each piece of a file takes 20 ms from now on |
 * | `halves` | `halves 0`, how many files there are that are not whole |
 */
fun main() {
    val phone = MadeUpPhone(System.getenv("MANTEL_TLS")?.let { org.conscrypt.Conscrypt.newProvider() }, tell = { println(it); System.out.flush() })
    println("port ${phone.start()}")
    System.out.flush()
    val remote = phone.desk.remote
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
            "watch" -> remote.watch(w[1].toBoolean(), w[2].toBoolean())
            "tap" -> remote.press(w[1], w.getOrNull(2)?.toDouble())
            "do" -> remote.act(w[1], w.getOrNull(2)) { phone.say("did ${w[1]} ${it ?: "ok"}") }
            "shots" -> remote.shots(w.getOrNull(2), w[1].toInt()) { s, why -> phone.say("shots ${why ?: "${s!!.more} ${s.files.joinToString(",") { it.key }}"}") }
            "delete" -> remote.remove(w[1]) { phone.say("deleted ${w[1]} ${it ?: "ok"}") }
            "browse" -> remote.browse(w[1].toBoolean())
            "thumb" -> remote.thumb(w[1]) { phone.say("thumb ${w[1]} ${it?.size ?: 0}") }
            "send" -> remote.send(listOf(Gift(w[2], "image/jpeg", w[1].toLong()) { phone.read(w[1].toInt()) }))
            "fetch" -> remote.fetch(Shot(w[1], false, w[2], 0, 0, 0, -1, null)) {}
            "stop" -> remote.transfers.firstOrNull { it.name == w[1] }?.let { remote.stop(it.id) }
            "room" -> phone.room = w[1].toBoolean()
            "slow" -> phone.slow = w[1].toLong()
            "halves" -> phone.tell("halves ${phone.half.get()}")
            "remove" -> phone.loop.run { it.removed(w[1]) }
            "forget" -> phone.door.forget()
            "hangup" -> phone.door.hangUp()
            "close" -> phone.door.close()
            "open" -> phone.start(w[1].toInt())
        }
    }
    phone.stop()
}
