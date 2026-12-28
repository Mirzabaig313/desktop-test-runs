package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.OwnNotifications

internal class ActiveLive(val id: Int, val promoted: Boolean)

/** Behind an interface for the tests. Every method runs on the caller's thread. */
internal interface Notifications : OwnNotifications {
    fun areEnabled(): Boolean

    fun canPostPromoted(): Boolean

    /**
     * Creates the channel if missing, silent and without vibration. A null [name] is the app's
     * label.
     */
    fun ensureChannel(name: String?)

    fun channelIsOff(): Boolean

    fun active(): List<ActiveLive>

    fun post(id: Int, plan: NotificationPlan)
}

internal interface SettingsPage {
    /**
     * Main thread. @throws android.content.ActivityNotFoundException if no activity shows the page.
     */
    fun open()
}

internal interface MainThread {
    fun post(block: Runnable)
}

/** [platformLevel] is `Build.VERSION.SDK_INT`. */
internal class LivePlatform(
    val notifications: Notifications,
    val removals: LiveRemovals,
    val settings: SettingsPage,
    val mainThread: MainThread,
    val platformLevel: Int,
)
