package dev.framebind.plugin.notifications

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle

/**
 * What a tap on a notification starts: it notes the tap for the app, opens the app as its launcher
 * icon does, and ends. It draws nothing. An activity, since Android lets no receiver and no service
 * open one after a tap.
 *
 * It is not exported and has no intent filter, so no other app can start it. It has a task of its
 * own (an empty `taskAffinity`), so that the app's task begins with the app's own activity. A tap
 * whose numbers are out of range opens the app and tells it nothing.
 */
internal class NotificationTapActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // One that the system makes again has told its tap.
        if (savedInstanceState == null) TapIntent.read(intent)?.let(PendingTap.process::tell)
        packageManager.getLaunchIntentForPackage(packageName)?.let(::startActivity)
        finish()
    }
}

/** The intent of a tap: made with the notification, read by [NotificationTapActivity]. */
internal object TapIntent {
    private const val EXTRA_ID = "id"
    private const val EXTRA_PLACE = "place"

    /**
     * Any thread. Explicit and immutable: whoever gets the notification, such as an app with
     * notification access, can start it and change nothing in it. Each id has one of its own, and
     * the identifier gives each place one too: Android tells two intents apart by it and never by
     * the extras, so a notification on screen keeps its place when another is made for its id.
     */
    fun make(context: Context, id: Int, place: Long): PendingIntent {
        val intent = Intent(context, NotificationTapActivity::class.java)
            .setIdentifier(place.toString())
            .putExtra(EXTRA_ID, id)
            .putExtra(EXTRA_PLACE, place)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return PendingIntent.getActivity(context, id, intent, flags)
    }

    /** The two numbers of [intent] and nothing else of it, or null when they are no tap. */
    fun read(intent: Intent): Tap? =
        Tap.of(intent.getIntExtra(EXTRA_ID, -1), intent.getLongExtra(EXTRA_PLACE, -1))
}
