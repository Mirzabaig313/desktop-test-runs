package dev.framebind.host.plugin

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.pm.PackageManager

/** What the lock screen shows of a notification, as `Notification.VISIBILITY_*`. */
enum class Visibility { Secret, Private, Public }

/**
 * The parts that a plugin's notifications share: the app's icon, the intent that opens the app, its
 * label and what the lock screen shows. [iconMetaData] is the `meta-data` entry in the manifest
 * where an app names its icon, and [fallbackIcon] the plugin's own. Any thread.
 */
class NotificationParts(
    private val context: Context,
    private val iconMetaData: String,
    fallbackIcon: Int,
) {
    private val smallIcon = SmallIcon(::namedIcon, fallbackIcon)

    /**
     * Opens the app's launch activity. Null when there is none. Kept, since the lookup takes two
     * binder calls.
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

    /** A builder on [channelId] with the icon and [title]. */
    fun builder(channelId: String, title: String): Notification.Builder =
        Notification.Builder(context, channelId)
            .setSmallIcon(smallIcon.id)
            .setContentTitle(title)

    /** A tap opens the app. Without a launch activity it does nothing. */
    fun openAppOnTap(builder: Notification.Builder) {
        launchIntent?.let { builder.setContentIntent(it) }
    }

    /**
     * Sets what the lock screen shows. With [publicTitle], a public version on [channelId] shows
     * that title and the icon and nothing else.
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

    /** 0 when the manifest names none. */
    private fun namedIcon(): Int {
        val info = context.packageManager
            .getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)
        return info.metaData?.getInt(iconMetaData, 0) ?: 0
    }
}
