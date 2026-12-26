package dev.framebind.composetwin

/** A notification of the page that Android holds: its [id] and whether it is promoted. */
class ActiveLive(val id: Int, val promoted: Boolean)

/**
 * What the Live update page asks of Android's notification service, as the Live Updates plugin's
 * `Notifications` interface does: plain Kotlin, so the JVM tests record the calls and their order.
 * [LiveUpdateNotifications] is the platform's. Every call is one binder call or a few.
 */
interface LiveNotifications {
    /** Whether the app's notifications are allowed. */
    fun areEnabled(): Boolean

    /** Whether the user allows Live Updates for the app; false below API 36. */
    fun canPostPromoted(): Boolean

    /** Makes the channel when it does not exist. */
    fun ensureChannel()

    /** Whether the user turned the channel off. */
    fun channelIsOff(): Boolean

    /** The page's notifications Android holds now. */
    fun active(): List<ActiveLive>

    /** Posts the notification [id] from [plan], or replaces it. */
    fun post(id: Int, plan: LivePlan)

    /** Removes the notification [id]; nothing happens when there is none. */
    fun cancel(id: Int)

    /** Removes every notification of the page, among them any a former process left. */
    fun cancelAll()
}
