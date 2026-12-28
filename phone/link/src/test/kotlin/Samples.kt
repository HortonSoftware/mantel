package app.mantel.phone.link

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** A phone without Android. */
class FakePhone : Phone {
    var now = 0L
    var state = "awake"
    val cancelled = ArrayList<String>()
    var trials = 0
    var ended = 0
    var may = true
    override val name = "Made-up phone"
    override fun addresses() = listOf("192.0.2.7:28417", "100.64.0.7:28417")
    override fun unrestricted() = true
    override fun state() = state
    override fun cancel(keys: List<String>) { cancelled += keys }
    override fun trial(): Boolean { trials++; return may }
    override fun endTrial() { ended++ }
    override fun run() = now
    override fun changed() {}
    override fun forgotten() {}
    override var life = "one"
    /** Every press that reached Android, and what it says to them. */
    val pressed = ArrayList<String>()
    var says = "done"
    override fun press(key: String, act: String, text: String?): String { pressed += "$key: ${text ?: act}"; return says }
    val rang = ArrayList<Boolean>()
    override fun ring(on: Boolean): Boolean { rang += on; return may }
    val copied = ArrayList<String>()
    override fun copy(text: String, secret: Boolean): Boolean { copied += text; return true }
    val given = ArrayList<String>()
    override fun given(how: String) { given += how }
}
/** Files go over lanes, and the samples have none. */
private val nowhere = object : Store {
    override fun slot(name: String, type: String, size: Long): Slot = error("no lane")
}

fun seen(o: JSONObject) = Seen(
    o.getString("key"), o.getString("pkg"), o.getString("app"), o.getString("title"), o.getString("text"), o.getLong("posted"),
    o.optString("group").ifEmpty { null }, o.optBoolean("summary"), o.optBoolean("clearable", true), o.optBoolean("leftOut"),
    o.optBoolean("quiet"), o.optBoolean("once"), o.optString("trial").ifEmpty { null },
    o.optJSONArray("acts")?.map { a -> (a as JSONObject).let { Act(it.getString("id"), it.getString("label"), it.optBoolean("text")) } }.orEmpty(),
    o.optJSONArray("lines")?.map { it as String }.orEmpty(),
    o.optString("site").ifEmpty { null }, o.optBoolean("stays"),
)

/** The conversations that the PC plays, too (`crates/phone/tests/samples.rs`), here from the side of the phone. */
class Samples {
    private val folder = File(System.getProperty("samples"))

    private fun play(name: String) {
        val phone = FakePhone()
        val record = Record(null) { START + phone.now }
        val ids = ArrayDeque<String>()
        var more = 0
        fun desk() = Desk(phone, record, nowhere).also { it.far.id = { ids.removeFirstOrNull() ?: "f${more++}" } }
        var desk = desk()
        val said = ArrayDeque<JSONObject>()
        var open = false
        File(folder, "$name.jsonl").readLines().drop(1).map(::JSONObject).forEachIndexed { i, step ->
            val at = "$name:${i + 2}"
            step.optJSONObject("pc")?.let {
                if (it.getString("kind") == "hello") { desk.open(it, said::add); open = true } else desk.hear(it)
            }
            step.optJSONObject("pc_newer")?.let { desk.hear(it) }
            step.optJSONObject("phone")?.let {
                val got = said.removeFirstOrNull()
                assertTrue(it.similar(got), "$at\nwanted $it\n   got $got")
            }
            // What was on its way is lost.
            if (step.has("cut")) { desk.closed(); open = false; said.clear() }
            val d = step.optJSONObject("do") ?: return@forEachIndexed
            d.optLong("wait").let { phone.now += it }
            if (step.getString("on") == "pc") return@forEachIndexed
            if (d.has("state")) phone.state = d.getString("state")
            // The app has started anew.
            if (d.has("life")) { phone.life = d.getString("life"); desk = desk() }
            if (d.has("listening")) desk.listening(d.optJSONArray("listening")?.map { seen(it as JSONObject) })
            d.optJSONObject("posted")?.let { desk.posted(seen(it)) }
            if (d.has("removed")) desk.removed(d.getString("removed"))
            if (d.has("tick")) { assertTrue(desk.due()!! <= phone.now, at); desk.tick() }
            if (d.has("says")) phone.says = d.getString("says")
            if (d.has("may")) phone.may = d.getBoolean("may")
            if (d.has("silence")) desk.silence()
            d.optJSONObject("give")?.let { desk.give(it.getString("text"), it.optBoolean("secret")) }
            val r = desk.remote
            d.optJSONObject("watch")?.let { r.watch(it.getBoolean("media"), it.getBoolean("pc")) }
            d.optJSONObject("press")?.let { r.press(it.getString("what"), if (it.has("value")) it.getDouble("value") else null) }
            d.optJSONObject("act")?.let { r.act(it.getString("what"), it.optString("id").ifEmpty { null }) {} }
            d.optJSONObject("shots")?.let { r.shots(it.optString("before").ifEmpty { null }, it.getInt("limit")) { _, _ -> } }
            if (d.has("browse")) r.browse(d.getBoolean("browse"))
            if (d.has("remove")) r.remove(d.getString("remove")) {}
            if (d.has("fetch")) r.fetch(Shot(d.getString("fetch"), false, "shot", 0, 0, 0, 5, null)) {}
            d.optJSONArray("send")?.let { all ->
                r.send(all.map { g ->
                    g as JSONObject
                    ids += g.getString("id")
                    Gift(g.getString("name"), g.getString("type"), g.optLong("size", -1)) { ByteArray(0).inputStream() }
                })
            }
            if (d.has("stop")) r.stop(r.transfers.first { it.name == d.getString("stop") }.id)
            // How the files stand that are named, or why they did not go.
            d.optJSONObject("files")?.let { want ->
                val got = r.transfers.associate { (it.key ?: it.name) to (it.why ?: it.state.name.lowercase()) }
                for (k in want.keySet()) assertEquals(want.getString(k), got[k], "$at $k")
            }
            fun same(what: String, got: MutableList<out Any>) = d.optJSONArray(what)?.let {
                assertTrue(it.similar(JSONArray(got)), "$at: $got")
                got.clear()
            }
            same("pressed", phone.pressed); same("rang", phone.rang); same("copied", phone.copied); same("given", phone.given)
            if (d.has("trial_ended")) assertTrue(phone.ended >= 2, at)
            d.optJSONArray("cancelled")?.let {
                assertTrue(it.similar(JSONArray(phone.cancelled)), "$at: ${phone.cancelled}")
                phone.cancelled.clear()
            }
        }
        assertEquals(0, said.size, "$name: said and not expected: $said")
        assertTrue(open)
    }

    @Test fun day() = play("day")
    @Test fun away() = play("away")
    @Test fun changed() = play("changed")
    @Test fun test() = play("test")
    @Test fun access() = play("access")
    @Test fun reply() = play("reply")
    @Test fun broken() = play("broken")
    @Test fun ring() = play("ring")
    @Test fun clip() = play("clip")
    @Test fun place() = play("place")
    @Test fun oldPc() = play("old-pc")
    @Test fun media() = play("media")
    @Test fun remote() = play("remote")
    @Test fun shots() = play("shots")
    @Test fun files() = play("files")
    /** `old-phone` is what the first app says. Only the PC plays it. */
    @Test fun allOfThemArePlayed() =
        assertEquals(
            setOf("day", "away", "changed", "test", "access", "reply", "broken", "ring", "clip", "place", "media", "remote", "shots", "files", "old-pc", "old-phone"),
            folder.list()!!.filter { it.endsWith(".jsonl") }.map { it.removeSuffix(".jsonl") }.toSet(),
        )

    companion object { const val START = 1790000000000 }
}
