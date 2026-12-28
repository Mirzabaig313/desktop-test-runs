package dev.framebind.host.plugin

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.os.Build
import android.service.notification.StatusBarNotification

/** What [NotificationRemovals] needs of a plugin's notifications. Any thread. */
interface OwnNotifications {
    /**
     * Returns a function that cancels the notification with a given id. Once it returned, Android
     * carries the cancel out after every earlier post. Make a new one for each removal.
     */
    fun canceller(): (Int) -> Unit

    /**
     * The ids that Android lists for the plugin, also from earlier runs. The list can hold one that
     * was cancelled while snoozed and lack a new one.
     */
    fun held(): Set<Int>

    /**
     * Whether Android would show one more under [id]. It silently drops a new notification when the
     * app has too many. True for an [id] that is shown already.
     */
    fun hasRoomFor(id: Int): Boolean
}

/** Android has no room for another notification of the app, so nothing was shown. */
class NoRoomException : IllegalStateException()

/**
 * A plugin's notifications in Android's `NotificationManager`, all under [tag], which keeps them
 * apart from those of the app and of other plugins. Any thread. Post through
 * [NotificationRemovals.post], which spaces the posts.
 *
 * Each removal uses a new manager. From Android 16 QPR2 a manager remembers the ids it cancelled
 * and silently drops repeated cancels past 5 a second, even when the first one failed. A new
 * manager has no such memory.
 *
 * Android 11 ignores a cancel when the phone's clock was set back after the post.
 */
class TaggedNotifications(context: Context, private val tag: String) : OwnNotifications {
    private val application: Context = context.applicationContext

    /** The application's manager, used for all posts. */
    val manager: NotificationManager = managerOf(application)

    /** Posts [notification] under [id], in place of what is there. */
    fun post(id: Int, notification: Notification) = manager.notify(tag, id, notification)

    override fun canceller(): (Int) -> Unit {
        // A new context has a manager of its own. Null is the application's attribution.
        val fresh = managerOf(application.createAttributionContext(null))
        return { id ->
            fresh.cancel(tag, id)
            // This manager has to forget the id too. Otherwise it takes the next post for an
            // update, which it silently drops past 5 a second.
            manager.cancel(tag, id)
        }
    }

    /** The plugin's notifications that Android lists. */
    fun active(): List<StatusBarNotification> =
        manager.activeNotifications.filter { it.tag == tag }

    override fun held(): Set<Int> = active().map { it.id }.toSet()

    /**
     * The list covers the whole app, as Android's limit does. It also has snoozed ones, which do
     * not count, so a post can be refused although there was room.
     */
    override fun hasRoomFor(id: Int): Boolean {
        val all = manager.activeNotifications
        return all.size < mostAt(Build.VERSION.SDK_INT) || all.any { it.tag == tag && it.id == id }
    }

    private fun managerOf(context: Context): NotificationManager =
        context.getSystemService(NotificationManager::class.java)

    companion object {
        /** The most notifications that Android 11 shows for one app. */
        const val MAX_ON_ANDROID_11 = 25

        /** The most from Android 12 on. */
        const val MAX_FROM_ANDROID_12 = 50

        internal fun mostAt(apiLevel: Int): Int =
            if (apiLevel <= Build.VERSION_CODES.R) MAX_ON_ANDROID_11 else MAX_FROM_ANDROID_12
    }
}
