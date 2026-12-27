package dev.framebind.plugin.notifications

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import dev.framebind.host.plugin.NotificationParts
import dev.framebind.host.plugin.OwnNotifications
import dev.framebind.host.plugin.TaggedNotifications

/**
 * [Poster] on the platform's `NotificationManager` and `Notification.Builder`, with no AndroidX.
 * [PostPlan] holds what the unit tests cover; the tests read this source, and it is checked on a
 * device. Nothing here logs or keeps a text. [context] is the application's.
 */
internal class AndroidPoster(
    private val context: Context,
    private val notifications: TaggedNotifications = TaggedNotifications(context, TAG),
) : Poster, OwnNotifications by notifications {
    private val manager = notifications.manager

    /** The icon and the lock screen's part, as every plugin builds them. */
    private val parts =
        NotificationParts(context, ICON_META_DATA, R.drawable.framebind_notifications_icon)

    override fun areEnabled(): Boolean = manager.areNotificationsEnabled()

    override fun ensureChannel(plan: PostPlan) {
        val channel = NotificationChannel(
            plan.channelId, plan.channelName ?: parts.appLabel(), importance(plan.importance),
        )
        channel.enableLights(false)
        channel.setShowBadge(false)
        manager.createNotificationChannel(channel)
    }

    override fun channelIsOff(channelId: String): Boolean =
        manager.getNotificationChannel(channelId)?.importance ==
            NotificationManager.IMPORTANCE_NONE

    override fun post(id: Int, plan: PostPlan) = notifications.post(id, build(id, plan))

    private fun build(id: Int, plan: PostPlan): Notification {
        val builder = parts.builder(plan.channelId, plan.title)
            // Keeps the notification off a bridged watch.
            .setLocalOnly(true)
            .setAutoCancel(true)
            .setContentIntent(TapIntent.make(context, id, plan.place))
        plan.text?.let { builder.setContentText(it) }
        parts.setVisibility(builder, plan.channelId, plan.visibility, plan.publicTitle)
        return builder.build()
    }

    private fun importance(importance: Importance): Int = when (importance) {
        Importance.Silent -> NotificationManager.IMPORTANCE_LOW
        Importance.Normal -> NotificationManager.IMPORTANCE_DEFAULT
        Importance.Urgent -> NotificationManager.IMPORTANCE_HIGH
    }

    internal companion object {
        /** The tag of every notification of the plugin, so its ids never meet the app's own. */
        const val TAG = NoticeWire.CHANNEL

        /** The manifest `meta-data` entry that names the app's small icon (a drawable). */
        const val ICON_META_DATA = "dev.framebind.plugin.notifications.icon"
    }
}
