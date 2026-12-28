package dev.framebind.composetwin

class ActiveLive(val id: Int, val promoted: Boolean)

interface LiveNotifications {
    fun areEnabled(): Boolean

    fun canPostPromoted(): Boolean

    fun ensureChannel()

    fun channelIsOff(): Boolean

    fun active(): List<ActiveLive>

    fun post(id: Int, plan: LivePlan)

    fun cancel(id: Int)

    fun cancelAll()
}
