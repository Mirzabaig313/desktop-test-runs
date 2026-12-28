package dev.framebind.plugin.liveupdate

import android.annotation.TargetApi
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import dev.framebind.host.plugin.NotificationRemovals
import dev.framebind.host.plugin.PluginHost

/** Call on the main thread. Only the application context is kept. */
internal fun androidPlatform(host: PluginHost): LivePlatform = LivePlatform(
    notifications = AndroidLive.notifications(host.activity),
    removals = AndroidLive.removals(host.activity),
    settings = AndroidSettingsPage(host),
    mainThread = AndroidMainThread(),
    platformLevel = Build.VERSION.SDK_INT,
)

/** One per process, made at the first attach. */
private object AndroidLive {
    private var made: AndroidNotifications? = null
    private var removals: LiveRemovals? = null

    fun notifications(context: Context): AndroidNotifications =
        made ?: AndroidNotifications(context.applicationContext).also { made = it }

    fun removals(context: Context): LiveRemovals = removals ?: notifications(context).let {
        LiveRemovals(NotificationRemovals(it), it)
    }.also { removals = it }
}

internal class AndroidSettingsPage(private val host: PluginHost) : SettingsPage {
    @TargetApi(Build.VERSION_CODES.BAKLAVA)
    override fun open() {
        val activity = host.activity
        val intent = Intent(Settings.ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
        // Not `startForResult`: that reports a missing page as a Back press.
        activity.startActivity(intent)
    }
}

internal class AndroidMainThread : MainThread {
    // Lazy: android.jar's stubs refuse a `Handler` on the JVM.
    private val handler by lazy { Handler(Looper.getMainLooper()) }

    override fun post(block: Runnable) {
        handler.post(block)
    }
}
