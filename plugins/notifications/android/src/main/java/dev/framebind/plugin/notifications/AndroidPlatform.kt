package dev.framebind.plugin.notifications

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import dev.framebind.host.plugin.PluginHost

internal fun interface SettingsPage {
    /**
     * Main thread. @throws android.content.ActivityNotFoundException if no activity shows the page.
     */
    fun open()
}

internal fun interface MainThread {
    fun post(block: Runnable)
}

/** [level] is `Build.VERSION.SDK_INT`. */
internal class NoticePlatform(
    val notices: Notices,
    val taps: PendingTap,
    val settings: SettingsPage,
    val mainThread: MainThread,
    val level: Int,
)

/** Call on the main thread. */
internal fun androidPlatform(host: PluginHost): NoticePlatform {
    val handler = Handler(Looper.getMainLooper())
    return NoticePlatform(
        notices = AndroidNotices.of(host.activity),
        taps = PendingTap.process,
        settings = { openSettings(host) },
        mainThread = { handler.post(it) },
        level = Build.VERSION.SDK_INT,
    )
}

private fun openSettings(host: PluginHost) {
    val activity = host.activity
    val intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
    // Not `startForResult`: that reports a missing page as a Back press.
    activity.startActivity(intent)
}

/** One per process. */
internal object AndroidNotices {
    @Volatile private var made: Notices? = null

    /** Keeps the application context only. */
    fun of(context: Context): Notices = made ?: synchronized(this) {
        made ?: make(context.applicationContext).also { made = it }
    }

    private fun make(app: Context) = Notices(
        poster = AndroidPoster(app),
        alarms = AndroidAlarms(app),
        marks = ScheduleMarks {
            app.getSharedPreferences(ScheduleMarks.FILE, Context.MODE_PRIVATE)
        },
    )
}
