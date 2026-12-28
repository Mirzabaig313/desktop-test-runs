package dev.framebind.plugin.notifications

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import dev.framebind.host.plugin.NotificationParts
import dev.framebind.host.plugin.OwnNotifications
import dev.framebind.host.plugin.TaggedNotifications

/**
 * [Poster] on the platform's classes, without AndroidX. Checked on a device; the logic is in
 * [PostPlan]. Nothing here logs or keeps a text.
 */
internal class AndroidPoster(
    private val context: Context,
    private val notifications: TaggedNotifications = TaggedNotifications(context, TAG),
) : Poster, OwnNotifications by notifications {
    private val manager = notifications.manager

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
        /** Keeps the plugin's ids apart from the app's own. */
        const val TAG = NoticeWire.CHANNEL

        const val ICON_META_DATA = "dev.framebind.plugin.notifications.icon"
    }
}
