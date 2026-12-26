package dev.framebind.composetwin

import android.annotation.TargetApi
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.os.Build
import android.content.pm.PackageManager
import android.os.Bundle
import android.service.notification.StatusBarNotification

/**
 * The Live update page's calls on `NotificationManager` and `Notification.Builder`, the platform
 * classes only (no AndroidX), built as the Live Updates plugin's Kotlin half builds its
 * notification (`AndroidNotifications` in `plugins/live-update/android`): the same channel, the
 * same builder calls, the same reads before a post, and the small icon and the launch intent
 * looked up once and kept. Every call runs on the caller's thread and is one binder call or a few.
 * Checked on a device: `android.jar`'s stubs throw on the JVM; [LiveFlow] holds the decisions the
 * unit tests cover.
 */
class LiveUpdateNotifications(private val context: Context) : LiveNotifications {
    private val manager: NotificationManager =
        context.getSystemService(NotificationManager::class.java)

    /** The icon the app names in its manifest, else the page's own: read once, then kept. */
    private val smallIcon = SmallIcon(::namedIcon, R.drawable.live_update_icon)

    /**
     * Opens the app's launch activity directly: no trampoline, and no intent to change. Looked up
     * once, then kept, as the plugin keeps it: it costs a package-manager and an activity-manager
     * binder call, and a post builds a notification each time. Null when the app has no launch
     * activity. A lookup that throws is not kept, so the next build tries again.
     */
    private val launchIntent: PendingIntent? by lazy {
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
            PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
    }

    override fun areEnabled(): Boolean = manager.areNotificationsEnabled()

    override fun canPostPromoted(): Boolean =
        Build.VERSION.SDK_INT >= LiveUpdateModel.PROMOTION_API &&
            manager.canPostPromotedNotifications()

    /**
     * Makes the channel when it does not exist: no sound, no vibration, no lights, no badge.
     * `IMPORTANCE_MIN` stops promotion and `IMPORTANCE_HIGH` pops up on every post. The channel
     * sets no lock-screen visibility of its own; each notification carries its own.
     */
    override fun ensureChannel() {
        if (manager.getNotificationChannel(CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            CHANNEL_ID, appLabel(), NotificationManager.IMPORTANCE_DEFAULT,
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

    override fun post(id: Int, plan: LivePlan) {
        manager.notify(TAG, id, build(plan))
    }

    override fun cancel(id: Int) = manager.cancel(TAG, id)

    override fun cancelAll() = ours().forEach { manager.cancel(TAG, it.id) }

    private fun ours(): List<StatusBarNotification> = manager.activeNotifications.filter {
        it.tag == TAG && it.notification.channelId == CHANNEL_ID
    }

    private fun isPromoted(notification: Notification): Boolean =
        Build.VERSION.SDK_INT >= LiveUpdateModel.PROMOTION_API &&
            (notification.flags and Notification.FLAG_PROMOTED_ONGOING) != 0

    /** The app's manifest entry for the icon, 0 when it names none: one binder call. */
    private fun namedIcon(): Int {
        val info = context.packageManager
            .getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
        return info.metaData?.getInt(ICON_META_DATA, 0) ?: 0
    }

    private fun appLabel(): String =
        context.applicationInfo.loadLabel(context.packageManager).toString()
            .ifBlank { context.packageName }

    private fun build(plan: LivePlan): Notification {
        val builder = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(smallIcon.id)
            .setContentTitle(plan.title)
            .setContentText(plan.text)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            // Keeps the notification off a bridged watch: its text leaves the app otherwise.
            .setLocalOnly(true)
            .setCategory(category(plan.category))
            // A colour or a colorized notification is the older promotion rule; the plan sets none.
            .setColorized(false)
            .setVisibility(visibility(plan.visibility))
            .setTimeoutAfter(plan.timeoutMs)
        launchIntent?.let { builder.setContentIntent(it) }
        plan.publicTitle?.let { builder.setPublicVersion(publicVersion(it)) }
        plan.countdownMs?.let { applyCountdown(builder, it) }
        (plan.bar as? PlanBar.Plain)?.let { builder.setProgress(it.max, it.value, false) }
        if (plan.requestPromotion) PromotedBuilder.apply(builder, plan)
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

    private fun category(category: LiveCategory): String = when (category) {
        LiveCategory.PROGRESS -> Notification.CATEGORY_PROGRESS
        LiveCategory.STOPWATCH -> Notification.CATEGORY_STOPWATCH
    }

    private fun visibility(visibility: LiveVisibility): Int = when (visibility) {
        LiveVisibility.SECRET -> Notification.VISIBILITY_SECRET
        LiveVisibility.PRIVATE -> Notification.VISIBILITY_PRIVATE
        LiveVisibility.PUBLIC -> Notification.VISIBILITY_PUBLIC
    }

    private companion object {
        const val CHANNEL_ID = "framebind.live_update"
        const val TAG = "framebind.live_update"

        /** The manifest `meta-data` entry that names the app's small icon, as the plugin reads. */
        const val ICON_META_DATA = "dev.framebind.plugin.liveupdate.icon"
    }
}

/**
 * The part of a notification only API 36 and later has: the progress style, the chip text and the
 * promotion request. It sits in an object of its own so that no class below API 36 loads a
 * reference to `ProgressStyle` by verifying [LiveUpdateNotifications]; [apply] is called only for
 * a plan whose `requestPromotion` the model sets from the API level.
 */
@TargetApi(Build.VERSION_CODES.BAKLAVA)
private object PromotedBuilder {
    /**
     * `Notification.EXTRA_REQUEST_PROMOTED_ONGOING` of Android 16 QPR2 (version 36.1), which the
     * API 36 stubs lack; `Notification.Builder.setRequestPromotedOngoing` writes this key and
     * nothing else.
     */
    const val EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing"

    fun apply(builder: Notification.Builder, plan: LivePlan) {
        (plan.bar as? PlanBar.Styled)?.let { builder.setStyle(progressStyle(it)) }
        plan.chipText?.let { builder.setShortCriticalText(it) }
        builder.addExtras(Bundle().apply { putBoolean(EXTRA_REQUEST_PROMOTED_ONGOING, true) })
    }

    private fun progressStyle(bar: PlanBar.Styled): Notification.ProgressStyle {
        val segments = bar.segments.map { segment ->
            val platform = Notification.ProgressStyle.Segment(segment.length)
            segment.argb?.let { platform.setColor(it) }
            platform
        }
        val points = bar.points.map { point ->
            Notification.ProgressStyle.Point(point.position).setColor(point.argb)
        }
        return Notification.ProgressStyle()
            .setStyledByProgress(true)
            .setProgress(bar.value)
            .setProgressIndeterminate(false)
            .setProgressSegments(segments)
            .setProgressPoints(points)
    }
}
