package dev.framebind.plugin.liveupdate

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.service.notification.StatusBarNotification

/**
 * [Notifications] on the platform's `NotificationManager` and `Notification.Builder`. No AndroidX
 * and no `compileSdk` above 36: the promotion request is an extras key, which the 36.1 builder
 * method writes too ([PromotedNotifications]). It is checked on a device, since `android.jar`'s
 * stubs throw on the JVM; [NotificationPlan] holds the logic the unit tests cover. Every call runs
 * on the caller's thread and is one binder call or a few; the class doc of [Notifications] names
 * the threads; the two exceptions are the small icon ([SmallIcon]) and the launch intent, each
 * looked up once and kept. Nothing here logs or keeps a text.
 */
internal class AndroidNotifications(private val context: Context) : Notifications {
    private val manager: NotificationManager =
        context.getSystemService(NotificationManager::class.java)

    /** The icon the app names in its manifest, else the plugin's own: read once, then kept. */
    private val smallIcon = SmallIcon(::namedIcon, R.drawable.framebind_live_update_icon)

    /**
     * Opens the app's launch activity directly: no trampoline, and no intent to change. Looked up
     * once, then kept: it costs a package-manager and an activity-manager binder call, and a show
     * builds a notification each time. Null when the app has no launch activity. A lookup that
     * throws is not kept, so the next build tries again.
     */
    private val launchIntent: PendingIntent? by lazy {
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
            PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
    }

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
            CHANNEL_ID, name ?: appLabel(), NotificationManager.IMPORTANCE_DEFAULT,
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
        ours().map { ActiveLive(it.id, isPromoted(it.notification)) }

    override fun post(id: Int, plan: NotificationPlan) {
        manager.notify(TAG, id, build(plan))
    }

    override fun cancel(id: Int) = manager.cancel(TAG, id)

    override fun cancelAll() = ours().forEach { manager.cancel(TAG, it.id) }

    private fun ours(): List<StatusBarNotification> = manager.activeNotifications.filter {
        it.tag == TAG && it.notification.channelId == CHANNEL_ID
    }

    private fun isPromoted(notification: Notification): Boolean =
        Build.VERSION.SDK_INT >= NotificationPlan.PROMOTION_API &&
            (notification.flags and Notification.FLAG_PROMOTED_ONGOING) != 0

    private fun appLabel(): String =
        context.applicationInfo.loadLabel(context.packageManager).toString()
            .ifBlank { context.packageName }

    private fun build(plan: NotificationPlan): Notification {
        val builder = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(smallIcon.id)
            .setContentTitle(plan.title)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            // Keeps the notification off a bridged watch: its text leaves the app otherwise.
            .setLocalOnly(true)
            .setCategory(category(plan.category))
            // A colour or a colorized notification is the older promotion rule; the plan sets none.
            .setColorized(false)
            .setVisibility(visibility(plan.visibility))
            .setTimeoutAfter(plan.timeoutMs)
        plan.text?.let { builder.setContentText(it) }
        launchIntent?.let { builder.setContentIntent(it) }
        plan.publicTitle?.let { builder.setPublicVersion(publicVersion(it)) }
        plan.countdownMs?.let { applyCountdown(builder, it) }
        (plan.progress as? PlanProgress.Plain)?.let {
            builder.setProgress(it.max, it.value, it.indeterminate)
        }
        if (plan.requestPromotion) PromotedNotifications.apply(builder, plan)
        return builder.build()
    }

    /** The public version of a notification: the icon and a fixed title, nothing else. */
    private fun publicVersion(title: String): Notification =
        Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(smallIcon.id)
            .setContentTitle(title)
            .build()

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

    private fun visibility(visibility: Visibility): Int = when (visibility) {
        Visibility.Secret -> Notification.VISIBILITY_SECRET
        Visibility.Private -> Notification.VISIBILITY_PRIVATE
        Visibility.Public -> Notification.VISIBILITY_PUBLIC
    }

    /** The app's manifest entry for the icon, 0 when it names none: one binder call. */
    private fun namedIcon(): Int {
        val info = context.packageManager
            .getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
        return info.metaData?.getInt(ICON_META_DATA, 0) ?: 0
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
