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
 * [Notifications] on the platform's `NotificationManager` and `Notification.Builder`. No AndroidX
 * and no `compileSdk` above 36: the promotion request is an extras key, which the 36.1 builder
 * method writes too ([PromotedNotifications]). It is checked on a device, since `android.jar`'s
 * stubs throw on the JVM; [NotificationPlan] holds the logic the unit tests cover. Every call runs
 * on the caller's thread and is one binder call or a few; the class doc of [Notifications] names
 * the threads; the two exceptions are the small icon and the launch intent, each looked up once
 * and kept by [NotificationParts]. Nothing here logs or keeps a text.
 */
internal class AndroidNotifications(
    context: Context,
    private val tagged: TaggedNotifications = TaggedNotifications(context, TAG),
) : Notifications, OwnNotifications by tagged {
    private val manager = tagged.manager

    /** The icon, the launch intent and the lock screen's part, as every plugin builds them. */
    private val parts =
        NotificationParts(context, ICON_META_DATA, R.drawable.framebind_live_update_icon)

    override fun areEnabled(): Boolean = manager.areNotificationsEnabled()

    override fun canPostPromoted(): Boolean =
        Build.VERSION.SDK_INT >= NotificationPlan.PROMOTION_API &&
            manager.canPostPromotedNotifications()

    override fun ensureChannel(name: String?) {
        if (name == null && manager.getNotificationChannel(CHANNEL_ID) != null) return
        // Android takes a channel's settings once, at creation, and afterwards only a new name
        // (and a lower importance), so a rename is the channel made again with the name.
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
            // Keeps the notification off a bridged watch: its text leaves the app otherwise.
            .setLocalOnly(true)
            .setCategory(category(plan.category))
            // A colour or a colorized notification is the older promotion rule; the plan sets none.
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

    /** A system-drawn chronometer that counts down, in the card and in the chip. */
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
        /** The channel id; the Rust crate's `CHANNEL` name is the same string. */
        const val CHANNEL_ID = LiveWire.CHANNEL

        /** The tag of every notification of the plugin, so its ids never meet the app's own. */
        const val TAG = LiveWire.CHANNEL

        /** The manifest `meta-data` entry that names the app's small icon (a drawable). */
        const val ICON_META_DATA = "dev.framebind.plugin.liveupdate.icon"
    }
}
