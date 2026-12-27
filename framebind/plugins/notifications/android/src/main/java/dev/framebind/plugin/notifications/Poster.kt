package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.OwnNotifications

/**
 * The calls the plugin makes on `NotificationManager`, behind an interface because `android.jar`'s
 * stubs throw on the JVM. The real one is [AndroidPoster]. Each runs on the thread that calls it.
 */
internal interface Poster : OwnNotifications {
    /** Whether the app's notifications are on; false too without the permission (API 33 on). */
    fun areEnabled(): Boolean

    /**
     * Makes the channel of [plan], or gives it its name again. A channel's importance and what the
     * user set stay as they are, but for a lower importance than before.
     */
    fun ensureChannel(plan: PostPlan)

    /** Whether the user turned the channel [channelId] off. */
    fun channelIsOff(channelId: String): Boolean

    /** Posts [plan] under the plugin's tag and [id], in the place of what is there. */
    fun post(id: Int, plan: PostPlan)
}

/** The calls the plugin makes on `AlarmManager`. The real one is [AndroidAlarms]. */
internal interface Alarms {
    /**
     * Has the system fire the alarm of [id] in [afterMs]. It carries [mark] and [message], which
     * the system keeps in its memory until then.
     */
    fun set(id: Int, mark: Long, afterMs: Long, message: ByteArray)

    /** Takes the alarm of [id] away, one of an earlier run too; nothing happens with none. */
    fun cancel(id: Int)
}
