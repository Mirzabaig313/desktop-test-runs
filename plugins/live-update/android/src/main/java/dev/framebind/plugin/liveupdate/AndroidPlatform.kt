package dev.framebind.plugin.liveupdate

import android.annotation.TargetApi
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import dev.framebind.host.plugin.PluginHost

/**
 * The phone as the plugin uses it: the platform notifications, the settings page and the main
 * looper. Made in `onAttach`, on the main thread, where the activity may be read; only the
 * application context is kept, which any thread may use.
 */
internal fun androidPlatform(host: PluginHost): LivePlatform = LivePlatform(
    notifications = AndroidNotifications(host.activity.applicationContext),
    settings = AndroidSettingsPage(host),
    mainThread = AndroidMainThread(),
    platformLevel = Build.VERSION.SDK_INT,
)

/** [SettingsPage] on the host's activity; checked on a device. */
internal class AndroidSettingsPage(private val host: PluginHost) : SettingsPage {
    @TargetApi(Build.VERSION_CODES.BAKLAVA)
    override fun open() {
        val activity = host.activity
        val intent = Intent(Settings.ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
        // startActivity, not PluginHost.startForResult: the activity catches a missing page itself
        // there and answers as if the user had pressed Back, which cannot be told from a page.
        activity.startActivity(intent)
    }
}

/** [MainThread] on a main-looper `Handler`. */
internal class AndroidMainThread : MainThread {
    // Made at the first use: android.jar's stubs refuse a Handler on the JVM.
    private val handler by lazy { Handler(Looper.getMainLooper()) }

    override fun post(block: Runnable) {
        handler.post(block)
    }
}
