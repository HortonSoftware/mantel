package app.mantel.phone

import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.service.notification.StatusBarNotification
import app.mantel.phone.link.Act
import app.mantel.phone.link.short

/** The buttons of a notification that can be pressed without the phone in the hand, and pressing them. */
object Buttons {
    class Found(val act: Act, val action: Notification.Action, val input: RemoteInput?)

    /** An answer first, then "Mark as read", then the others in the order of the app. */
    fun of(s: StatusBarNotification): List<Found> {
        val n = s.notification
        val all = n.actions.orEmpty().mapNotNull { found(s, it) }.toMutableList()
        // Some apps only give an answer to watches.
        if (all.none { it.act.text }) Notification.WearableExtender(n).actions.mapNotNull { found(s, it) }.firstOrNull { it.act.text }?.let(all::add)
        return all.distinctBy { it.act.id }.sortedBy {
            when {
                it.act.text -> 0
                it.action.semanticAction == Notification.Action.SEMANTIC_ACTION_MARK_AS_READ -> 1
                else -> 2
            }
        }.take(3)
    }

    private fun found(s: StatusBarNotification, a: Notification.Action): Found? {
        val to: PendingIntent = a.actionIntent ?: return null
        val label = a.title?.toString()?.trim()?.ifEmpty { null } ?: return null
        // What opens something on the phone, wants it unlocked, calls somebody, or is only a guess of Android.
        if (to.isActivity || a.isAuthenticationRequired || a.isContextual || a.semanticAction == Notification.Action.SEMANTIC_ACTION_CALL) return null
        val inputs = a.remoteInputs.orEmpty()
        val free = inputs.filter { it.allowFreeFormInput }
        // One that asks for something else than a text, or gives no room for it.
        if (inputs.isNotEmpty() && (free.size != 1 || to.isImmutable)) return null
        val input = free.firstOrNull()
        // The same button for somebody else is another one, also if the app uses its notification again.
        val x = s.notification.extras
        val about = s.notification.shortcutId ?: x.getCharSequence(Notification.EXTRA_CONVERSATION_TITLE) ?: x.getCharSequence(Notification.EXTRA_TITLE)
        return Found(Act(short(listOf(s.key, about, label, input?.resultKey).joinToString("\n")), label, input != null), a, input)
    }

    /** True: the app has it. It does not say what it makes of it. */
    fun press(context: Context, f: Found, text: String?): Boolean {
        val with = Intent().addFlags(Intent.FLAG_RECEIVER_FOREGROUND)
        if (f.input != null) {
            RemoteInput.addResultsToIntent(f.action.remoteInputs, with, Bundle().apply { putCharSequence(f.input.resultKey, text.orEmpty()) })
            RemoteInput.setResultsSource(with, RemoteInput.SOURCE_FREE_FORM_INPUT)
        }
        return try {
            f.action.actionIntent.send(context, 0, with)
            true
        } catch (_: PendingIntent.CanceledException) { false }
    }

    /** The last lines of a conversation, oldest first, and whether the last one is our own. */
    fun lines(n: Notification): Pair<List<String>, Boolean> {
        val x = n.extras
        val all = Notification.MessagingStyle.Message.getMessagesFromBundleArray(x.getParcelableArray(Notification.EXTRA_MESSAGES, android.os.Parcelable::class.java))
        val us = x.getParcelable(Notification.EXTRA_MESSAGING_PERSON, android.app.Person::class.java)?.key
        val title = x.getCharSequence(Notification.EXTRA_TITLE)?.toString()
        // Without a sender it is from the person whose phone this is.
        fun own(m: Notification.MessagingStyle.Message) = m.senderPerson.let { it == null || (us != null && it.key == us) }
        val lines = all.takeLast(5).mapNotNull { m ->
            val words = m.text?.toString()?.trim()?.take(1000)?.ifEmpty { null } ?: return@mapNotNull null
            val who = m.senderPerson?.name?.toString()
            if (own(m)) "You: $words" else if (who == null || who == title) words else "$who: $words"
        }
        return lines to (all.lastOrNull()?.let(::own) ?: false)
    }
}
