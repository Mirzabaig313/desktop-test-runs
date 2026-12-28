package dev.framebind.plugin.liveupdate

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.os.Build
import dev.framebind.host.plugin.NotificationParts
import dev.framebind.host.plugin.OwnNotifications
import dev.framebind.host.plugin.TaggedNotifications

/**
 * [Notifications] on the platform's classes, without AndroidX. Checked on a device only, as
 * `android.jar`'s stubs throw on the JVM; the logic is in [NotificationPlan]. Nothing here logs or
 * keeps a text.
 */
internal class AndroidNotifications(
    context: Context,
    private val tagged: TaggedNotifications = TaggedNotifications(context, TAG),
) : Notifications, OwnNotifications by tagged {
    private val manager = tagged.manager

    private val parts =
        NotificationParts(context, ICON_META_DATA, R.drawable.framebind_live_update_icon)

    override fun areEnabled(): Boolean = manager.areNotificationsEnabled()

    override fun canPostPromoted(): Boolean =
        Build.VERSION.SDK_INT >= NotificationPlan.PROMOTION_API &&
            manager.canPostPromotedNotifications()

    override fun ensureChannel(name: String?) {
        if (name == null && manager.getNotificationChannel(CHANNEL_ID) != null) return
        // A channel's settings are fixed at creation, apart from its name and a lower importance.
        // IMPORTANCE_MIN stops promotion and IMPORTANCE_HIGH pops up on every post.
        val channel = NotificationChannel(
            CHANNEL_ID, name ?: parts.appLabel(), NotificationManager.IMPORTANCE_DEFAULT,
        )
        channel.setSound(null, null)
        channel.enableVibration(false)
        channel.enableLights(false)
        channel.setShowBadge(false)
        manager.createNotificationChannel(channel)
    }

    override fun channelIsOff(): Boolean =
        manager.getNotificationChannel(CHANNEL_ID)?.importance ==
            NotificationManager.IMPORTANCE_NONE

    override fun active(): List<ActiveLive> =
        tagged.active().map { ActiveLive(it.id, isPromoted(it.notification)) }

    override fun post(id: Int, plan: NotificationPlan) = tagged.post(id, build(plan))

    private fun isPromoted(notification: Notification): Boolean =
        Build.VERSION.SDK_INT >= NotificationPlan.PROMOTION_API &&
            (notification.flags and Notification.FLAG_PROMOTED_ONGOING) != 0

    private fun build(plan: NotificationPlan): Notification {
        val builder = parts.builder(CHANNEL_ID, plan.title)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            // Keeps the text off a bridged watch.
            .setLocalOnly(true)
            .setCategory(category(plan.category))
            // A color or a colorized notification is not eligible for promotion.
            .setColorized(false)
            .setTimeoutAfter(plan.timeoutMs)
        plan.text?.let { builder.setContentText(it) }
        parts.openAppOnTap(builder)
        parts.setVisibility(builder, CHANNEL_ID, plan.visibility, plan.publicTitle)
        plan.countdownMs?.let { applyCountdown(builder, it) }
        (plan.progress as? PlanProgress.Plain)?.let {
            builder.setProgress(it.max, it.value, it.indeterminate)
        }
        if (plan.requestPromotion) PromotedNotifications.apply(builder, plan)
        return builder.build()
    }

    private fun applyCountdown(builder: Notification.Builder, countdownMs: Long) {
        builder.setWhen(System.currentTimeMillis() + countdownMs)
            .setShowWhen(true)
            .setUsesChronometer(true)
            .setChronometerCountDown(true)
    }

    private fun category(category: Category): String = when (category) {
        Category.Progress -> Notification.CATEGORY_PROGRESS
        Category.Stopwatch -> Notification.CATEGORY_STOPWATCH
    }

    internal companion object {
        const val CHANNEL_ID = LiveWire.CHANNEL

        /** Keeps the plugin's ids apart from the app's own. */
        const val TAG = LiveWire.CHANNEL

        const val ICON_META_DATA = "dev.framebind.plugin.liveupdate.icon"
    }
}
