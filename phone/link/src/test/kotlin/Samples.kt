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
}

fun seen(o: JSONObject) = Seen(
    o.getString("key"), o.getString("pkg"), o.getString("app"), o.getString("title"), o.getString("text"), o.getLong("posted"),
    o.optString("group").ifEmpty { null }, o.optBoolean("summary"), o.optBoolean("clearable", true), o.optBoolean("leftOut"),
    o.optBoolean("quiet"), o.optBoolean("once"), o.optString("trial").ifEmpty { null },
)

/** The conversations that the PC plays, too (`crates/phone/tests/samples.rs`), here from the side of the phone. */
class Samples {
    private val folder = File(System.getProperty("samples"))

    private fun play(name: String) {
        val phone = FakePhone()
        val desk = Desk(phone, Record(null) { START + phone.now })
        val said = ArrayDeque<JSONObject>()
        var open = false
        File(folder, "$name.jsonl").readLines().drop(1).map(::JSONObject).forEachIndexed { i, step ->
            val at = "$name:${i + 2}"
            step.optJSONObject("pc")?.let {
                if (it.getString("kind") == "hello") { desk.open(it, said::add); open = true } else desk.hear(it)
            }
            step.optJSONObject("pc_newer")?.let(desk::hear)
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
            if (d.has("listening")) desk.listening(d.optJSONArray("listening")?.map { seen(it as JSONObject) })
            d.optJSONObject("posted")?.let { desk.posted(seen(it)) }
            if (d.has("removed")) desk.removed(d.getString("removed"))
            if (d.has("tick")) { assertTrue(desk.due()!! <= phone.now, at); desk.tick() }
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
    @Test fun allOfThemArePlayed() =
        assertEquals(setOf("day", "away", "changed", "test", "access"), folder.list()!!.filter { it.endsWith(".jsonl") }.map { it.removeSuffix(".jsonl") }.toSet())

    companion object { const val START = 1790000000000 }
}
