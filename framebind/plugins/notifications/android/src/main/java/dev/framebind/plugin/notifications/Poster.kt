package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.OwnNotifications

/** Behind an interface for the tests. Runs on the caller's thread. */
internal interface Poster : OwnNotifications {
    fun areEnabled(): Boolean

    /** An existing channel keeps the user's settings; its importance can only be lowered. */
    fun ensureChannel(plan: PostPlan)

    fun channelIsOff(channelId: String): Boolean

    fun post(id: Int, plan: PostPlan)
}

internal interface Alarms {
    /** The system keeps [mark] and [message] until the alarm fires. */
    fun set(id: Int, mark: Long, afterMs: Long, message: ByteArray)

    /** Also one of an earlier run. */
    fun cancel(id: Int)
}
