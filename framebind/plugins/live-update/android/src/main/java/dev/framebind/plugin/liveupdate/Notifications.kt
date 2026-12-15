package dev.framebind.plugin.liveupdate

/** A notification of the plugin that Android holds: its [id] and whether it is promoted. */
internal class ActiveLive(val id: Int, val promoted: Boolean)

/**
 * The calls the plugin makes on `NotificationManager`, behind an interface because `android.jar`'s
 * stubs throw on the JVM. The real one is [AndroidNotifications]; the unit tests fake this one.
 * Every method runs on the thread that calls it: `plugin-bg` for a call's work, `main` for
 * [cancelAll] in `onAttach` and [cancel] in `onDetach`. The posted texts leave the app.
 */
internal interface Notifications {
    /** Whether the app's notifications are allowed. */
    fun areEnabled(): Boolean

    /** Whether the user allows Live Updates for the app; false below API 36. */
    fun canPostPromoted(): Boolean

    /**
     * Makes the plugin's channel when it does not exist, and gives it [name] when one is given
     * (without one, the app's label). The channel makes no sound and no vibration.
     */
    fun ensureChannel(name: String?)

    /** Whether the user turned the channel off. */
    fun channelIsOff(): Boolean

    /** The plugin's notifications Android holds now: one call. */
    fun active(): List<ActiveLive>

    /** Posts the notification [id] from [plan], or replaces it. */
    fun post(id: Int, plan: NotificationPlan)

    /** Removes the notification [id]; nothing happens when there is none. */
    fun cancel(id: Int)

    /** Removes every notification of the plugin, among them any a former process left. */
    fun cancelAll()
}

/** The page of Android's settings where the user allows Live Updates for the app. */
internal interface SettingsPage {
    /**
     * Main thread only. Starts the page.
     * @throws android.content.ActivityNotFoundException when no activity shows it.
     */
    fun open()
}

/** The main thread, behind an interface because a `Handler` throws on the JVM. */
internal interface MainThread {
    /** Any thread. Runs [block] once on the main thread. */
    fun post(block: Runnable)
}

/** What the plugin needs from the phone; [platformLevel] is `Build.VERSION.SDK_INT`. */
internal class LivePlatform(
    val notifications: Notifications,
    val settings: SettingsPage,
    val mainThread: MainThread,
    val platformLevel: Int,
)
