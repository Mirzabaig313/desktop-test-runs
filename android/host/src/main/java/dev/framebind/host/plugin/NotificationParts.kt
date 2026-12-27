package dev.framebind.host.plugin

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.pm.PackageManager

/**
 * What the lock screen shows of a notification: `VISIBILITY_SECRET`, `VISIBILITY_PRIVATE`,
 * `VISIBILITY_PUBLIC`.
 */
enum class Visibility { Secret, Private, Public }

/**
 * What every notification of a plugin is built from, on the platform's `Notification.Builder`: the
 * app's small icon, the intent that opens the app, the app's label, and the lock screen's part with
 * its public version. [iconMetaData] is the manifest `meta-data` entry in which an app names its
 * icon (a drawable) for this plugin, and [fallbackIcon] the plugin's own icon.
 *
 * Any thread. The icon and the launch intent cost binder calls: each is looked up once, on first
 * use, and kept. Nothing here logs or keeps a text. `android.jar`'s stubs throw on the JVM, so its
 * tests read this source, and it is checked on a device.
 */
class NotificationParts(
    private val context: Context,
    private val iconMetaData: String,
    fallbackIcon: Int,
) {
    /** The icon the app names in its manifest, else the plugin's own: read once, then kept. */
    private val smallIcon = SmallIcon(::namedIcon, fallbackIcon)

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

    /** The app's label, or its package name when the label is blank. */
    fun appLabel(): String =
        context.applicationInfo.loadLabel(context.packageManager).toString()
            .ifBlank { context.packageName }

    /** A builder on the channel [channelId] with the small icon and [title]. */
    fun builder(channelId: String, title: String): Notification.Builder =
        Notification.Builder(context, channelId)
            .setSmallIcon(smallIcon.id)
            .setContentTitle(title)

    /** A tap opens the app; without a launch activity a tap does nothing. */
    fun openAppOnTap(builder: Notification.Builder) {
        launchIntent?.let { builder.setContentIntent(it) }
    }

    /**
     * Sets what the lock screen shows of the notification: [visibility], and with [publicTitle] a
     * public version on [channelId] that holds that title and the icon alone.
     */
    fun setVisibility(
        builder: Notification.Builder,
        channelId: String,
        visibility: Visibility,
        publicTitle: String?,
    ) {
        builder.setVisibility(visibility(visibility))
        publicTitle?.let { builder.setPublicVersion(publicVersion(channelId, it)) }
    }

    /** The public version of a notification: the icon and a fixed title, nothing else. */
    private fun publicVersion(channelId: String, title: String): Notification =
        Notification.Builder(context, channelId)
            .setSmallIcon(smallIcon.id)
            .setContentTitle(title)
            .build()

    private fun visibility(visibility: Visibility): Int = when (visibility) {
        Visibility.Secret -> Notification.VISIBILITY_SECRET
        Visibility.Private -> Notification.VISIBILITY_PRIVATE
        Visibility.Public -> Notification.VISIBILITY_PUBLIC
    }

    /** The app's manifest entry for the icon, 0 when it names none: one binder call. */
    private fun namedIcon(): Int {
        val info = context.packageManager
            .getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
        return info.metaData?.getInt(iconMetaData, 0) ?: 0
    }
}
