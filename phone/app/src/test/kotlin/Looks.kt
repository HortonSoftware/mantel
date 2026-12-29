package app.mantel.phone

import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import app.mantel.phone.link.Pairing
import app.mantel.phone.link.Transfer
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.captureScreenRoboImage
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

/** Draws the screens into `build/shots`, to be looked at. It only fails if one of them cannot be drawn. */
@RunWith(RobolectricTestRunner::class)
class Looks {
    @get:Rule val rule = createEmptyComposeRule()

    private val folded = "w411dp-h923dp-port-420dpi"
    private val unfolded = "w851dp-h882dp-port-390dpi"

    @OptIn(ExperimentalRoborazziApi::class)
    private fun shot(name: String, m: Model, size: String = folded, dark: Boolean = true, font: Float = 1f, then: () -> Unit = {}) {
        RuntimeEnvironment.setQualifiers("${size.substringBeforeLast('-')}-${if (dark) "night" else "notnight"}-${size.substringAfterLast('-')}")
        RuntimeEnvironment.setFontScale(font)
        ActivityScenario.launch(ComponentActivity::class.java).use { s ->
            s.onActivity { it.setContent { Theme { App(m) } } }
            rule.waitForIdle()
            then()
            rule.waitForIdle()
            captureScreenRoboImage("${System.getProperty("shots")}/$name.png")
        }
    }
    private fun model(link: Link = Link("Studio PC", "Studio PC"), pc: MadeUpPc.() -> Unit = {}, files: List<Saved> = emptyList(), then: Model.() -> Unit = {}) =
        Model(MadeUpHost(MadeUpPc().apply(pc), link).also { it.files = files }).apply { front(true); then() }
    private val away = Link("Studio PC", null, addresses = listOf("192.0.2.7"))
    private val new = Link(missing = Need.entries.toList(), addresses = listOf("192.0.2.7", "198.51.100.4"))
    private val goes = listOf(
        Transfer("1", "harbour.jpg", true, 4_200_000, 2_900_000, Transfer.State.Going), Transfer("2", "boats.mp4", true, 88_000_000),
        Transfer("3", "timetable.pdf", true, 410_000),
    )

    @Test fun home() {
        shot("home-dark", model())
        shot("home-light", model(), dark = false)
        shot("home-font-1.5", model(), font = 1.5f)
        shot("home-font-2", model(), font = 2f)
        shot("home-small", model(), "w360dp-h640dp-port-320dpi")
        shot("home-landscape", model(), "w923dp-h411dp-land-420dpi")
        shot("home-busy", model(Link("Studio PC", "Studio PC", ringing = true, missing = listOf(Need.Notices)), {
            transfers = goes
            state = state!!.copy(recording = true, since = NOW - 83_000, clip = false)
        }))
        shot("home-paused", model(pc = { state = state!!.copy(recording = true, clip = false) }))
        shot("home-nothing-plays", model(pc = { playing = null; cover = null }))
        shot("home-no-cover", model(pc = { cover = null; playing = playing!!.copy(cover = false, playing = false, title = "A rather long name of a song that does not fit into one line", length = 0) }))
        shot("home-away", model(away, files = saved(6)))
        shot("home-away-light", model(away, files = saved(6)), dark = false)
        shot("home-away-empty", model(away, pc = { files = emptyList() }))
        shot("home-away-no-network", model(away.copy(addresses = emptyList()), files = saved(2)))
        shot("home-old", model(pc = { can = emptySet() }))
        shot("home-sleep", model()) { rule.onNode(hasText("Sleep")).performClick() }
    }
    @Test fun unfolded() {
        shot("unfolded-dark", model(), unfolded)
        shot("unfolded-light", model(), unfolded, false)
        shot("unfolded-nothing-plays", model(pc = { playing = null; cover = null }), unfolded)
        shot("unfolded-away", model(away, files = saved(9)), unfolded)
        shot("unfolded-settings", model { page = Page.Settings }, unfolded)
        shot("unfolded-selecting", model { gallery.choose("capture/99"); gallery.choose("capture/96") }, unfolded)
        shot("unfolded-font-1.5", model(), unfolded, font = 1.5f)
        shot("tablet", model(), "w1280dp-h800dp-land-240dpi")
    }
    @Test fun gallery() {
        shot("gallery-dark", model { page = Page.Gallery })
        shot("gallery-light", model { page = Page.Gallery }, dark = false)
        shot("gallery-selecting", model { page = Page.Gallery; listOf(99, 98, 95).forEach { gallery.choose("capture/$it") } })
        shot("gallery-delete", model { page = Page.Gallery; listOf(99, 98, 95).forEach { gallery.choose("capture/$it") } }) { rule.onNode(hasContentDescription("Delete")).performClick() }
        shot("gallery-going", model(pc = { transfers = goes.take(1).map { it.copy(toPc = false) } }) { page = Page.Gallery })
        shot("gallery-empty", model(pc = { files = emptyList() }) { page = Page.Gallery })
        shot("here", model(files = saved(9)) { page = Page.Here })
    }
    @Test fun viewer() {
        shot("viewer-picture", model { open = "capture/100" })
        shot("viewer-unfolded", model { open = "capture/98" }, unfolded)
        shot("viewer-coming", model(pc = { answers = false }) { open = "capture/98"; bring(gallery.files[2]); refresh() })
        shot("viewer-video", model { open = "capture/99" })
        shot("viewer-video-coming", model(pc = { answers = false }) { open = "capture/99"; bring(gallery.files[1]); refresh() }, dark = false)
        shot("viewer-failed", model(pc = { no = "gone" }) { open = "capture/98"; bring(gallery.files[2]) })
    }
    @Test fun setup() {
        shot("first-welcome", model(new))
        shot("first-welcome-light", model(new), dark = false)
        shot("first-step", model(new) { begun = true })
        shot("first-step-unfolded", model(new) { begun = true }, unfolded)
        shot("first-pair", model(new) { begun = true; passed = Need.entries.toSet() })
        shot("first-waiting", model(new.copy(pairing = Pairing.Waiting)))
        shot("first-code", model(new.copy(pairing = Pairing.Compare("482913", "Studio PC"))))
        shot("first-code-font-2", model(new.copy(pairing = Pairing.Compare("482913", "Studio PC"))), font = 2f)
        shot("settings", model { page = Page.Settings })
        shot("settings-light", model { page = Page.Settings }, dark = false)
        shot("settings-missing", model(away.copy(missing = listOf(Need.Background, Need.Notices))) { page = Page.Settings })
        shot("settings-font-2", model { page = Page.Settings }, font = 2f)
        shot("licences", model { page = Page.Licences })
    }
}
