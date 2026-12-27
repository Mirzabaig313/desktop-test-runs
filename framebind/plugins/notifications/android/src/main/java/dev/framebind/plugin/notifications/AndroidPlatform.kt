package dev.framebind.plugin.notifications

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import dev.framebind.host.plugin.PluginHost

/** The app's page in Android's settings, behind an interface because `Intent` throws on the JVM. */
internal fun interface SettingsPage {
    /**
     * Main thread only. Starts the page.
     * @throws android.content.ActivityNotFoundException when no activity shows it.
     */
    fun open()
}

/** The main thread, behind an interface because a `Handler` throws on the JVM. */
internal fun interface MainThread {
    /** Any thread. Runs [block] once on the main thread. */
    fun post(block: Runnable)
}

/** What the plugin needs from the phone; [level] is `Build.VERSION.SDK_INT`. */
internal class NoticePlatform(
    val notices: Notices,
    val taps: PendingTap,
    val settings: SettingsPage,
    val mainThread: MainThread,
    val level: Int,
)

/** Main thread, in `onAttach`, where the activity may be read. */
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

/** Main thread. The page of the app's notifications, with its channels. */
private fun openSettings(host: PluginHost) {
    val activity = host.activity
    val intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
    // startActivity, not PluginHost.startForResult: that one answers a missing page as if the user
    // had pressed Back, which cannot be told from a page.
    activity.startActivity(intent)
}

/** The one [Notices] of the process, on the platform's services. */
internal object AndroidNotices {
    @Volatile private var made: Notices? = null

    /** Any thread. Keeps the application of [context] and not [context]. */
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
