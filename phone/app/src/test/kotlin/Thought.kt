package app.mantel.phone

import android.content.Intent
import android.net.Uri
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import app.mantel.phone.link.DO
import app.mantel.phone.link.Pc
import app.mantel.phone.link.Playing
import app.mantel.phone.link.Shot
import app.mantel.phone.link.Transfer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import java.time.ZoneOffset

/** Everything that can be known without a screen. */
@RunWith(RobolectricTestRunner::class)
class Thought {
    private fun song(playing: Boolean, id: String = "a") = Playing(id, "Harbour", "The Gulls", "Player", playing, 61_000, 183_000, 1000, true, true, true, false)
    private fun shot(n: Int) = Shot("capture/$n", false, "shot", n * 1000L, 10, 10, 10, null)

    @Test fun times_are_twelve_hour_and_days_have_names() {
        val now = 1_790_000_000_000 // Monday, September 21, 2026, 2:13 PM
        assertEquals("2:13 PM", clock(now, ZoneOffset.UTC))
        assertEquals("Today", day(now - 14 * 3_600_000L, now, ZoneOffset.UTC))
        assertEquals("Yesterday", day(now - 15 * 3_600_000L, now, ZoneOffset.UTC))
        assertEquals("Friday, September 18", day(now - 3 * 86_400_000L, now, ZoneOffset.UTC))
        assertEquals("September 21, 2025", day(now - 365 * 86_400_000L, now, ZoneOffset.UTC))
        assertEquals("1:01", span(61_000))
        assertEquals("1:00:05", span(3_605_000))
        assertEquals("1 minute 1 second", spoken(61_000))
    }
    @Test fun a_song_goes_on_by_itself_and_never_beyond_its_end() {
        assertEquals(66_000, song(true).now(6000))
        assertEquals(61_000, song(false).now(6000))
        assertEquals(183_000, song(true).now(9_000_000))
    }
    @Test fun new_pictures_come_in_front_and_deleted_ones_go() {
        val old = (10 downTo 1).map(::shot)
        val (all, end) = merge(old, listOf(11, 10, 8).map(::shot), true)
        assertEquals(listOf(11, 10, 8, 7, 6, 5, 4, 3, 2, 1), all.map { it.time.toInt() / 1000 })
        assertNull("how much there is behind them is as before", end)
        assertEquals(listOf(30, 29) to true, merge(old, listOf(30, 29).map(::shot), true).let { (a, e) -> a.map { it.time.toInt() / 1000 } to e })
        assertEquals(1 to false, merge(old, listOf(shot(10)), false).let { (a, e) -> a.size to e })
    }
    @Test fun what_plays_is_shown_until_ten_minutes_after_the_pause() {
        val s = Shown()
        assertFalse("nobody has heard it play", s.see(song(false), 0))
        assertTrue(s.see(song(true), 1000))
        assertTrue(s.see(song(false), 2000))
        assertEquals(Shown.PAUSE - 1000, s.due(3000))
        assertTrue(s.see(song(false), 2000 + Shown.PAUSE - 1))
        assertFalse(s.see(song(false), 2000 + Shown.PAUSE))
        assertFalse(s.see(null, 0))
    }
    @Test fun swiped_away_it_stays_away_until_there_is_something_new() {
        val s = Shown()
        s.see(song(true), 0)
        s.swipe()
        assertFalse(s.see(song(true), 1))
        assertFalse(s.see(song(false), 2))
        assertTrue(s.see(song(true), 3))
        s.swipe()
        assertTrue(s.see(song(true, "b"), 4))
    }
    @Test fun a_button_says_why_it_cannot() {
        val pc = Pc(true, false, 0, emptyList(), setOf("clip", "lock"))
        assertEquals("PC is away", cannot("clip", false, setOf(DO), pc))
        assertEquals("Update the PC", cannot("clip", true, emptySet(), null))
        assertEquals("Nothing to save", cannot("clip", true, setOf(DO), pc.copy(clip = false)))
        assertEquals("Switched off", cannot("sleep", true, setOf(DO), pc))
        assertNull(cannot("lock", true, setOf(DO), pc))
        assertNull("not known yet, so it may be tried", cannot("lock", true, setOf(DO), null))
    }
    @Test fun files_that_go_together_are_one_notice() {
        fun t(id: String, state: Transfer.State, done: Long = 0, why: String? = null, toPc: Boolean = true) = Transfer(id, "$id.jpg", toPc, 100, done, state, why)
        val b = Batch(true)
        assertNull(b.see(emptyList()))
        assertNull(b.see(listOf(t("x", Transfer.State.Going, toPc = false))))
        // The newest is the first of the list.
        val s = b.see(listOf(t("b", Transfer.State.Waiting), t("a", Transfer.State.Going, 50)))!!
        assertEquals("Sending 1 of 2" to "a.jpg", words(s))
        assertEquals(.25f, s.part!!, .001f)
        assertEquals("Sending 2 of 2" to "b.jpg", words(b.see(listOf(t("b", Transfer.State.Going), t("a", Transfer.State.Done, 100)))!!))
        val end = listOf(t("b", Transfer.State.Done, 100), t("a", Transfer.State.Done, 100))
        assertEquals("2 files sent" to null, words(b.see(end)!!))
        assertNull("said once", b.see(end))
        assertEquals("Not sent" to "There is no room left", words(b.see(listOf(t("c", Transfer.State.Failed, why = "full")) + end)!!))
        val stopped = Batch(true).see(listOf(t("d", Transfer.State.Failed, why = "stopped")))!!
        assertTrue(stopped.over && stopped.failed.isEmpty() && stopped.done.isEmpty())
    }
    @Test fun files_that_come_one_after_the_other_are_one_notice() {
        fun t(id: Int, state: Transfer.State = Transfer.State.Done) = Transfer("$id", "$id.jpg", false, 100, 100, state)
        val b = Batch(false, Notes.TOGETHER)
        val first = b.see(listOf(t(1)), 1000)!!
        assertNull("said once", b.see(listOf(t(1)), 1100))
        assertFalse(b.see(listOf(t(2, Transfer.State.Going), t(1)), 3000)!!.over)
        val second = b.see(listOf(t(2), t(1)), 60_000)!!
        assertEquals("the same notice, with both", first.number to listOf("1", "2"), second.number to second.done.map { it.id })
        val third = b.see(listOf(t(3), t(2), t(1)), 60_000 + Notes.TOGETHER)!!
        assertEquals(first.number to 3, third.number to third.done.size)
        // Much later it is another one, and what was in the one before does not come back.
        val next = b.see(listOf(t(4), t(3), t(2), t(1)), 200_000)!!
        assertEquals(first.number + 1 to listOf("4"), next.number to next.done.map { it.id })
        assertNull(b.see(listOf(t(4), t(3), t(2), t(1)), 300_000))
    }
    /** Only the last ones that have ended are listed, and a long row has more. */
    @Test fun a_long_row_of_files_is_counted_to_its_end() {
        val b = Batch(true)
        val all = (1..120).map { Transfer("$it", "$it.jpg", true, 100) }
        var s: Batch.State? = null
        for (n in 0..120) {
            val ended = all.take(n).map { it.copy(state = Transfer.State.Done, done = 100) }
            s = b.see((ended.takeLast(50) + all.drop(n).mapIndexed { i, t -> if (i == 0) t.copy(state = Transfer.State.Going) else t }).asReversed())
            if (n == 80) assertEquals("Sending 81 of 120" to "81.jpg", words(s!!))
        }
        assertEquals("120 files sent" to null, words(s!!))
        // Not finished and not listed: it does not go on.
        assertNull(Batch(true).run { see(listOf(all[0])); see(emptyList()) })
    }
    @Test fun a_small_step_in_the_song_goes_on_from_there() {
        val p = song(true).from(62_000, 5000)
        assertEquals(62_000 to 64_500, p.now(5000).toInt() to p.now(7500).toInt())
        assertEquals(62_000, song(false).from(62_000, 5000).now(9000))
    }
    @Test fun the_volume_keys_stay_with_a_phone_that_has_something_to_turn() {
        assertTrue(turns(false, android.media.AudioManager.MODE_NORMAL, false))
        assertFalse("its own music", turns(true, android.media.AudioManager.MODE_NORMAL, false))
        for (mode in listOf(android.media.AudioManager.MODE_RINGTONE, android.media.AudioManager.MODE_IN_CALL, android.media.AudioManager.MODE_IN_COMMUNICATION)) assertFalse(turns(false, mode, false))
        assertFalse("the PC is looking for it", turns(false, android.media.AudioManager.MODE_NORMAL, true))
    }
    @Test fun wide_pictures_stay_sharp() {
        assertEquals(listOf(1, 1, 1, 2, 2), listOf(shrink(5120, 1440), shrink(3840, 2160), shrink(7680, 2160), shrink(7680, 4320), shrink(10_000, 500)))
    }
    @Test fun an_enlarged_picture_never_leaves_its_edge_inside() {
        val box = Size(400f, 800f)
        val fits = Zoom.fits(box, 1600, 800)
        assertEquals(Size(400f, 200f), fits)
        val z = Zoom()
        z.change(2f, Offset.Zero, Offset(5000f, 5000f), box, fits)
        // Twice as wide as the screen, and still not as high.
        assertEquals(Offset(200f, 0f), z.at)
        z.change(100f, Offset.Zero, Offset.Zero, box, fits)
        assertEquals(Zoom.MOST, z.scale, 0f)
        z.change(.001f, Offset(9f, 9f), Offset.Zero, box, fits)
        assertEquals(1f to Offset.Zero, z.scale to z.at)
        // The phone is turned while it is enlarged: at its edge there, and not beyond it here.
        z.change(4f, Offset.Zero, Offset(5000f, 5000f), box, fits)
        assertEquals(Offset(600f, 0f), z.at)
        val turned = Size(800f, 400f)
        z.into(turned, Zoom.fits(turned, 1600, 800))
        assertEquals(4f to Offset(600f, 0f), z.scale to z.at)
        z.change(1f, Offset.Zero, Offset(5000f, 5000f), turned, Zoom.fits(turned, 1600, 800))
        assertEquals("all of it can be reached there", Offset(1200f, 600f), z.at)
        z.into(box, fits)
        assertEquals(Offset(600f, 0f), z.at)
    }
    @Test fun only_files_of_other_apps_are_taken_from_the_share_menu() {
        fun give(vararg u: String) = Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(u.map(Uri::parse)))
        val got = Give.streams(give("content://pictures/1", "file:///data/data/app.mantel.phone/shared_prefs/pairing.xml", "content://app.mantel.phone.looks/looks/a", "content://0@app.mantel.phone.looks/looks/a", "content://pictures/1"), "app.mantel.phone")
        assertEquals(listOf("content://pictures/1"), got.map { it.toString() })
        assertEquals(1, Give.streams(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, Uri.parse("content://pictures/1")), "app.mantel.phone").size)
        assertTrue(Give.streams(Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, "a text"), "app.mantel.phone").isEmpty())
    }
    @Test fun a_shared_file_is_opened_while_we_may() {
        val from = RuntimeEnvironment.getApplication().contentResolver
        val uri = Uri.parse("content://pictures/harbour.jpg")
        shadowOf(from).registerInputStream(uri, "abc".byteInputStream())
        val g = Give.gift(from, uri, "image/jpeg")
        assertNotNull(g)
        assertEquals("harbour.jpg image/jpeg abc", "${g!!.name} ${g.type} ${g.open().readBytes().decodeToString()}")
    }
    @Test fun what_is_only_looked_at_stays_out_of_the_pictures() {
        val slot = Keep(RuntimeEnvironment.getApplication()).looks.slot("a/b.png", "image/png", 3)
        slot.write("abc".toByteArray(), 0, 3)
        val where = slot.finish()
        assertTrue(local(where) && where.endsWith("a_b.png"))
        assertEquals("abc", java.io.File(Uri.parse(where).path!!).readText())
    }
    @Test fun what_was_looked_at_goes_after_a_day_or_with_the_pairing() {
        val keep = Keep(RuntimeEnvironment.getApplication())
        fun look(name: String, bytes: Int, age: Long): java.io.File {
            val slot = keep.looks.slot(name, "image/png", bytes.toLong())
            slot.write(ByteArray(bytes), 0, bytes)
            return java.io.File(Uri.parse(slot.finish()).path!!).also { it.parentFile!!.setLastModified(System.currentTimeMillis() - age) }
        }
        val old = look("old.png", 1, 90_000_000)
        val held = look("held.png", 100, 90_000_000)
        keep.held = setOf(Uri.fromFile(held).toString())
        val small = look("small.png", 100, 20_000)
        assertFalse("the next one that comes takes it away", old.exists())
        val large = look("large.png", 100, 10_000)
        keep.clear(150)
        assertEquals("the one that is looked at stays, and the newest", listOf(true, false, true), listOf(held, small, large).map { it.exists() })
        keep.empty()
        assertFalse(held.exists() || large.exists())
    }
    /** An app that hands over its files slowly, such as one that fetches them from a cloud. */
    @org.robolectric.annotation.Config(application = Mantel::class)
    @Test fun stopping_reaches_files_that_are_still_being_opened() {
        val end = android.os.CancellationSignal()
        val from = RuntimeEnvironment.getApplication().contentResolver
        val uri = Uri.parse("content://pictures/harbour.jpg")
        shadowOf(from).registerInputStream(uri, "abc".byteInputStream())
        end.cancel()
        assertNull(Give.gift(from, uri, "image/jpeg", end))
        val app = RuntimeEnvironment.getApplication() as Mantel
        val other = android.os.CancellationSignal()
        app.notes.started("1 file", other)
        app.notes.stop()
        assertTrue(other.isCanceled)
        assertFalse("nothing is sent any more", app.notes.opened(other))
        assertEquals(0, shadowOf(app.notifications).size())
    }
    @Test fun a_file_on_its_way_is_known_by_its_picture() {
        val (h, m) = model { answers = false }
        val s = m.gallery.files[2]
        m.bring(s)
        // Another one, as large, that comes by itself.
        h.remote.transfers = listOf(Transfer("u", "other.png", false, s.bytes, s.bytes, Transfer.State.Going)) + h.remote.transfers
        m.refresh()
        val c = m.coming(s) as Full.Coming
        assertEquals("t", c.id)
        assertEquals(.4f, c.part!!, .01f)
    }
    @Test fun what_is_given_up_leaves_nothing() {
        val slot = Keep(RuntimeEnvironment.getApplication()).looks.slot("a.png", "image/png", 3)
        slot.write("ab".toByteArray(), 0, 2)
        slot.drop()
        assertEquals(0, java.io.File(RuntimeEnvironment.getApplication().cacheDir, Keep.LOOKS).walk().count { it.isFile })
    }
    @Test fun the_notice_only_offers_what_the_pc_can() {
        val p = Playback.state(song(true).copy(next = false, seek = false))
        assertEquals(0, p.actions and (android.media.session.PlaybackState.ACTION_SKIP_TO_NEXT or android.media.session.PlaybackState.ACTION_SEEK_TO))
        assertTrue(p.actions and android.media.session.PlaybackState.ACTION_SKIP_TO_PREVIOUS != 0L)
        assertEquals(61_000, p.position)
    }

    @Test fun what_we_show_ourselves_does_not_go_to_the_pc() {
        val l = org.robolectric.Robolectric.buildService(Listener::class.java).get()
        fun from(pkg: String): Boolean {
            val n = android.app.Notification.Builder(l, "playing").setContentTitle("Harbour").setSmallIcon(R.drawable.sign).build()
            @Suppress("DEPRECATION")
            return l.seen(android.service.notification.StatusBarNotification(pkg, pkg, 1, "playing", 10_123, 0, 0, n, android.os.Process.myUserHandle(), 0), null)!!.leftOut
        }
        assertTrue(from(l.packageName))
        assertFalse(from("made.up.messages"))
    }

    // The model, with a PC that is made up.

    private fun model(pc: MadeUpPc.() -> Unit = {}) = MadeUpHost(MadeUpPc().apply(pc)).let { it to Model(it) }

    @Test fun saving_brings_each_file_once_and_says_how_it_went() {
        val (h, m) = model()
        m.save(m.gallery.files.take(2))
        assertEquals(2, h.heard.count { it == "look false" })
        assertEquals("2 saved", m.words?.second)
        // One that was looked at is here already.
        m.bring(m.gallery.files[3])
        val before = h.heard.count { it.startsWith("fetch") }
        m.save(listOf(m.gallery.files[3]))
        assertEquals(before, h.heard.count { it.startsWith("fetch") })
        assertTrue("keep file:/capture/97" in h.heard)
        h.remote.no = "full"
        m.save(listOf(m.gallery.files[0]))
        assertEquals("There is no room left", m.words?.second)
    }
    @Test fun sharing_waits_for_all_and_shares_what_came() {
        val (h, m) = model()
        m.share(m.gallery.files.take(2))
        assertTrue("share file:/capture/100, file:/capture/99" in h.heard)
        h.remote.no = "gone"
        m.share(listOf(m.gallery.files[4]))
        assertEquals(1, h.heard.count { it.startsWith("share") })
        assertEquals("It is not there any more", m.words?.second)
    }
    @Test fun what_android_has_cleared_away_is_fetched_again() {
        val (h, m) = model()
        val s = m.gallery.files.first()
        val fetched = { h.heard.count { it == "fetch ${s.key}" } }
        m.open = s.key
        m.bring(s)
        assertEquals("nobody takes it away while it is looked at", setOf("file:/capture/100"), h.held)
        m.bring(s)
        assertEquals(1, fetched())
        h.gone += "file:/capture/100"
        assertNull(m.ready(s))
        m.share(listOf(s))
        assertEquals(2, fetched())
        m.save(listOf(s))
        assertTrue("look false" in h.heard)
        m.front(true)
        assertNull("not shown as if it were here", m.full[s.key])
    }
    @Test fun what_is_ready_while_nobody_looks_is_shared_later() {
        val (h, m) = model()
        m.front(false)
        m.share(m.gallery.files.take(1))
        assertEquals(0, h.heard.count { it.startsWith("share") })
        m.front(true)
        m.front(true)
        assertEquals(1, h.heard.count { it.startsWith("share") })
    }
    @Test fun older_pictures_come_after_one_page_has_failed() {
        val pc = MadeUpPc().apply { files = List(150) { shot(150 - it) } }
        val m = Model(MadeUpHost(pc))
        assertEquals(60, m.gallery.files.size)
        pc.why = "failed"
        m.gallery.older()
        m.gallery.older()
        assertEquals("not again and again", 2, pc.heard.count { it.startsWith("shots") })
        pc.why = null
        m.gallery.older()
        assertEquals(60, m.gallery.files.size)
        m.gallery.older(true)
        assertEquals(120, m.gallery.files.size)
    }
    @Test fun a_file_that_comes_after_many_others_is_noticed() {
        val (h, m) = model()
        fun t(id: Int) = Transfer("$id", "$id.jpg", false, 1, 1, Transfer.State.Done)
        h.remote.transfers = (400 downTo 1).map(::t)
        m.refresh()
        h.files = saved(3)
        h.remote.transfers = (401 downTo 2).map(::t)
        m.refresh()
        assertEquals(3, m.saved.size)
    }
    /** Unfolded there are always pictures, and on the small screen they are a page. */
    @Test fun folding_keeps_what_the_person_was_doing() {
        val (_, m) = model()
        m.narrow()
        assertEquals("nothing was going on", Page.Home, m.page)
        m.gallery.choose("capture/99")
        m.asks = Asks.Delete
        m.narrow()
        assertEquals(Page.Gallery to Asks.Delete, m.page to m.asks)
        val (h, other) = model()
        other.gallery.choose("capture/99")
        other.asks = Asks.Sleep
        other.narrow()
        assertEquals("the question is on this page", Page.Home, other.page)
        h.link = h.link.copy(pc = null)
        other.refresh()
        assertNull("it is away, so there is nothing to ask", other.asks)
    }
    @Test fun in_the_end_the_volume_is_what_the_pc_says() {
        val (h, m) = model { volume = volume!!.copy(muted = true) }
        assertTrue(m.key(false))
        assertEquals("quieter than nothing is nothing", 0, h.heard.count { it.startsWith("press") })
        m.key(true)
        assertFalse(m.volume!!.muted)
        // It has its own idea of it, and says so while the finger still counts. After that nothing else comes.
        h.remote.volume = h.remote.volume!!.copy(level = .5f, muted = false)
        h.pass(300)
        m.key(true)
        m.refresh()
        assertEquals(.7f, m.volume!!.level, .001f)
        h.pass(599)
        assertEquals(.7f, m.volume!!.level, .001f)
        h.pass(10)
        assertEquals(.5f, m.volume!!.level, .001f)
    }
    @Test fun a_deleted_picture_goes_and_one_that_stays_is_said() {
        val (h, m) = model()
        m.gallery.choose("capture/100")
        m.remove(m.gallery.picked)
        assertEquals("capture/99", m.gallery.files.first().key)
        assertTrue(m.gallery.chosen.isEmpty())
        m.open = "capture/99"
        m.remove(m.gallery.files.take(1))
        assertEquals("the next one is looked at", "capture/98", m.open)
        h.remote.no = "busy"
        m.remove(m.gallery.files.take(1))
        assertEquals("capture/98", m.gallery.files.first().key)
        assertEquals("The PC is busy, try again", m.words?.second)
    }
    @Test fun the_volume_keys_only_turn_a_pc_that_is_there() {
        val (h, m) = model()
        assertTrue(m.key(true))
        assertEquals(.66f, m.volume!!.level, .001f)
        h.link = h.link.copy(keys = false)
        m.refresh()
        assertFalse(m.key(true))
        h.link = h.link.copy(keys = true, pc = null)
        m.refresh()
        assertFalse(m.key(true))
        assertTrue("what was loaded stays to be looked at", m.gallery.files.isNotEmpty())
        h.link = Link()
        m.refresh()
        assertTrue("but not after the pairing has ended", m.gallery.files.isEmpty())
    }
}
