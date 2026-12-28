package dev.framebind.plugin.notifications

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle

/**
 * A tap starts this: it records the tap, opens the app as the launcher icon does and finishes. It
 * is an activity because Android lets no receiver or service open one after a tap. Not exported,
 * and in a task of its own so that the app's task starts with the app's activity.
 */
internal class NotificationTapActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // A recreated activity has already reported its tap.
        if (savedInstanceState == null) TapIntent.read(intent)?.let(PendingTap.process::tell)
        packageManager.getLaunchIntentForPackage(packageName)?.let(::startActivity)
        finish()
    }
}

internal object TapIntent {
    private const val EXTRA_ID = "id"
    private const val EXTRA_PLACE = "place"

    /**
     * Explicit and immutable, so an app with notification access can start it but change nothing.
     * The identifier includes the place, since Android ignores extras when comparing intents.
     */
    fun make(context: Context, id: Int, place: Long): PendingIntent {
        val intent = Intent(context, NotificationTapActivity::class.java)
            .setIdentifier(place.toString())
            .putExtra(EXTRA_ID, id)
            .putExtra(EXTRA_PLACE, place)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return PendingIntent.getActivity(context, id, intent, flags)
    }

    /** Reads only the two numbers. */
    fun read(intent: Intent): Tap? =
        Tap.of(intent.getIntExtra(EXTRA_ID, -1), intent.getLongExtra(EXTRA_PLACE, -1))
}
