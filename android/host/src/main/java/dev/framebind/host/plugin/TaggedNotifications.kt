package dev.framebind.host.plugin

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.os.Build
import android.service.notification.StatusBarNotification

/** What [NotificationRemovals] needs of a plugin's own notifications. Any thread. */
interface OwnNotifications {
    /**
     * What one removal cancels with: it takes the id of a notification and has the system take
     * that one away. Once it returned, the system has the order and carries it out behind every
     * post made before it. Made for one removal and not kept ([TaggedNotifications] says why).
     */
    fun canceller(): (Int) -> Unit

    /**
     * The ids of the plugin's notifications that the system lists, of earlier runs too. It can
     * list one that was cancelled while the user had it snoozed, and not yet list a new one, so it
     * proves no removal.
     */
    fun held(): Set<Int>

    /**
     * Whether Android would show one more under [id]: it drops a new notification without a word
     * when the app has as many as it may ([TaggedNotifications.MAX_ON_ANDROID_11]). True for an
     * [id] that is there. A plugin answers a post without room as failed ([NoRoomException]).
     */
    fun hasRoomFor(id: Int): Boolean
}

/** Android has no room for one more notification of the app. Nothing is shown. */
class NoRoomException : IllegalStateException()

/**
 * A plugin's notifications on the platform's `NotificationManager`, each under [tag] and an id, so
 * that they never meet the app's own or another plugin's.
 *
 * **Every post goes through one manager,** the application's, whatever [context] is. **Every
 * removal has a manager of its own.** From Android 16 QPR2 a manager remembers which ids it
 * cancelled, and drops a cancel of such an id without a word once more than 5 of them come in a
 * second. It notes the id before it asks the service, so a cancel that threw or hangs counts as
 * made (`NotificationManager.java`, `discardCancel`). That memory is a field of the manager, and
 * each `Context` has a manager of its own (`SystemServiceRegistry.java`, `CachedServiceFetcher`).
 * So a cancel through a new context's manager always reaches the service.
 *
 * A limit: on Android 11 the service ignores a cancel when the phone's clock was set back after the
 * post.
 *
 * It spaces nothing: a plugin posts through [NotificationRemovals.post].
 *
 * Any thread; each call is one binder call. Nothing here logs or keeps a notification.
 */
class TaggedNotifications(context: Context, private val tag: String) : OwnNotifications {
    private val application: Context = context.applicationContext

    /** The application's manager, for the posts and what is not about one notification. */
    val manager: NotificationManager = managerOf(application)

    /** Posts [notification] under [id], in the place of what is there. */
    fun post(id: Int, notification: Notification) = manager.notify(tag, id, notification)

    override fun canceller(): (Int) -> Unit {
        // A new context, which nothing keeps: null is the application's own attribution.
        val fresh = managerOf(application.createAttributionContext(null))
        return { id ->
            fresh.cancel(tag, id)
            // For its memory only: it takes the next post of the id for a new one, and not for an
            // update, which it drops without a word past 5 a second.
            manager.cancel(tag, id)
        }
    }

    /** The plugin's notifications that the system lists. */
    fun active(): List<StatusBarNotification> =
        manager.activeNotifications.filter { it.tag == tag }

    override fun held(): Set<Int> = active().map { it.id }.toSet()

    /**
     * The list has everything that Android counts: the app's own, other plugins', and the summary
     * that Android adds to a group. It has the snoozed ones too, which Android does not count, so
     * with some of those a post is refused that had room. It lacks a post that the service is still
     * at work on.
     */
    override fun hasRoomFor(id: Int): Boolean {
        val all = manager.activeNotifications
        return all.size < mostAt(Build.VERSION.SDK_INT) || all.any { it.tag == tag && it.id == id }
    }

    private fun managerOf(context: Context): NotificationManager =
        context.getSystemService(NotificationManager::class.java)

    companion object {
        /**
         * The most notifications of one app that Android 11 shows
         * (`NotificationManagerService.MAX_PACKAGE_NOTIFICATIONS`).
         */
        const val MAX_ON_ANDROID_11 = 25

        /** The same from Android 12 on. */
        const val MAX_FROM_ANDROID_12 = 50

        internal fun mostAt(apiLevel: Int): Int =
            if (apiLevel <= Build.VERSION_CODES.R) MAX_ON_ANDROID_11 else MAX_FROM_ANDROID_12
    }
}
