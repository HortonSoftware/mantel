package app.mantel.phone

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import app.mantel.phone.link.Pairing

/** What is still missing, the pairing, and whether the PC is there. A step that is done is not shown any more. */
class Screen : Activity() {
    private val mantel get() = application as Mantel
    private lateinit var list: LinearLayout
    private var asked = 0L

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val scroll = ScrollView(this).apply { addView(list); clipToPadding = false }
        scroll.setOnApplyWindowInsetsListener { v, i ->
            val s = i.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            v.setPadding(s.left + dp(24), s.top + dp(24), s.right + dp(24), s.bottom + dp(24))
            WindowInsets.CONSUMED
        }
        setContentView(scroll)
    }
    override fun onResume() {
        super.onResume()
        mantel.screen = ::show
        mantel.settle()
        // Somebody looks, so what is said here should be true.
        mantel.loop.run { it.check() }
        show()
    }
    override fun onPause() {
        mantel.screen = null
        super.onPause()
    }

    private fun show() {
        list.removeAllViews()
        val pairing = mantel.door?.pairing ?: Pairing.Off
        val busy = pairing is Pairing.Waiting || pairing is Pairing.Compare || pairing is Pairing.Said
        window.run { if (busy) addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
        val pin = mantel.pins.read()
        val pc = mantel.loop.desk.pc
        text("Mantel", 28f)
        when (pairing) {
            Pairing.Waiting -> {
                text("Waiting for the PC")
                addresses()
                button("Cancel") { mantel.door?.say(false) }
                return
            }
            is Pairing.Compare -> {
                if (pairing.code.isEmpty()) return text("Waiting for the PC")
                text("Is this the code on ${pairing.name}?")
                code(pairing.code)
                button("Same") { mantel.door?.say(true) }
                button("Not the same") { mantel.door?.say(false) }
                return
            }
            is Pairing.Said -> {
                text("Now on the PC")
                code(pairing.code)
                button("Cancel") { mantel.door?.say(false) }
                return
            }
            Pairing.Failed -> text("Not paired. Try again.")
            Pairing.Off -> {}
        }
        text(if (pc != null) "Connected to $pc" else if (pin != null) "Not connected to ${pin.name}" else "Not paired")
        mantel.trouble?.let(::text)
        if (pin != null && pc == null) addresses()

        if (!mantel.mayListen()) button("Allow reading notifications") {
            startActivity(
                Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                    .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, ComponentName(this, Listener::class.java).flattenToString()),
            )
        }
        if (Build.VERSION.SDK_INT >= 37 && !has(Manifest.permission.ACCESS_LOCAL_NETWORK)) button("Allow the home network") { ask(Manifest.permission.ACCESS_LOCAL_NETWORK) }
        if (!mantel.unrestricted()) button("Allow working in the background") {
            // The person installs this by hand, and without it the link sleeps when the phone does.
            @SuppressLint("BatteryLife")
            val i = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", packageName, null))
            startActivity(i)
        }
        if (!has(Manifest.permission.POST_NOTIFICATIONS)) button("Allow ringing and the test") { ask(Manifest.permission.POST_NOTIFICATIONS) }

        if (mantel.loop.desk.ringing) button("Stop ringing") { mantel.loop.run { it.silence() } }
        if (pc != null) button("Copy to the PC") { startActivity(Intent(this, GiveCopied::class.java)) }

        if (pin == null) button("Pair") { mantel.pair() } else button("Forget ${pin.name}") { mantel.forget() }
    }
    private fun has(permission: String) = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
    private fun ask(permission: String) {
        asked = SystemClock.elapsedRealtime()
        requestPermissions(arrayOf(permission), 1)
    }
    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        when {
            results.firstOrNull() == PackageManager.PERMISSION_GRANTED -> if (permissions[0] == Manifest.permission.ACCESS_LOCAL_NETWORK) mantel.again()
            // Android did not even ask, because the person said no before. Then only its settings help.
            results.isNotEmpty() && SystemClock.elapsedRealtime() - asked < 400 ->
                startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
        show()
    }

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()
    private fun add(v: View) = list.addView(v, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { bottomMargin = dp(12) })
    private fun text(words: String) = text(words, 16f)
    private fun text(words: String, size: Float) = add(TextView(this).apply { text = words; textSize = size; setTextIsSelectable(false) })
    private fun code(digits: String) = add(
        TextView(this).apply {
            text = digits.chunked(3).joinToString(" ")
            textSize = 44f
            gravity = Gravity.CENTER
            setPadding(0, dp(24), 0, dp(24))
        },
    )
    private fun addresses() = text(mantel.near().joinToString("\n").ifEmpty { "Not in a home or private network" }, 22f)
    private fun button(words: String, press: () -> Unit) = add(Button(this).apply { text = words; isAllCaps = false; setOnClickListener { press() } })
}
