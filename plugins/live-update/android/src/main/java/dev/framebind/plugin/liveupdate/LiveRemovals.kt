package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.NotificationRemovals
import dev.framebind.host.plugin.RemovalRetry

/**
 * What of the plugin's live updates has to leave the screen: `:host`'s [NotificationRemovals] over
 * them, and the retry that goes on without an activity. One for the process
 * ([androidPlatform] makes it), since the notifications are the process's and a later activity
 * numbers its live updates from the start again. So it also knows which activity's plugin posted
 * each id last, its owner: an activity that ends after a newer one began leaves the newer one's
 * alone. Ids only, never a text.
 */
internal class LiveRemovals(
    private val removals: NotificationRemovals,
    private val notifications: Notifications,
    retry: (NotificationRemovals) -> RemovalRetry = { owed ->
        RemovalRetry(RETRY_THREAD, owed::isOwed, owed::noted, { owed.settle(owed.owed()) })
    },
) {
    private val retry = retry(removals)

    /**
     * Who posted each id last, for the newest [MAX_OWNERS] ids; one that is not here is anybody's.
     * Guarded by [ownersLock], with the debt that depends on it.
     */
    private val owners = object : LinkedHashMap<Int, Any>() {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Int, Any>?) =
            size > MAX_OWNERS
    }
    private val ownersLock = Any()

    /** Any thread. Whether the removal of [id] is not made. */
    fun owes(id: Int): Boolean = removals.owes(id)

    /**
     * Main thread, at an attach. Whatever is on screen is of a former process or an ended
     * activity, and goes. What Android refuses now, the retry makes again.
     */
    fun removeLeftovers() {
        try {
            removals.owe(notifications.held().toList())
            removals.cancelOwed()
        } catch (e: RuntimeException) {
            return
        } finally {
            retry.follow()
        }
    }

    /**
     * `plugin-bg`. Has [show] run for [owner] once the app's gate lets a post through
     * ([dev.framebind.host.plugin.PostGate]): in this call, or up to 1.5 s later on the gate's
     * thread. [show] is given how long it waited in ms; it posts in the place of what [id] has and
     * returns true, or posts nothing. It does not run when an end of the id came meanwhile or
     * [isOver] says that the activity ended, and a post during which it ended goes again; what a
     * newer activity shows under the id is left alone. [ended] is called once after it, with what
     * [show] threw.
     */
    fun post(
        id: Int,
        owner: Any,
        isOver: () -> Boolean,
        show: (waitedMs: Long) -> Boolean,
        ended: (RuntimeException?) -> Unit,
    ) {
        // Now, and not with the post: a detach of an older activity leaves what waits alone.
        synchronized(ownersLock) {
            if (!isOver()) {
                owners.remove(id)
                owners[id] = owner
            }
        }
        removals.post(id, isOver, post = show) { failure ->
            try {
                takeAwayIfOwed(id, isOver)
            } finally {
                ended(failure)
            }
        }
    }

    /** After a post. What fails stays owed, and the retry makes it. */
    private fun takeAwayIfOwed(id: Int, isOver: () -> Boolean) {
        try {
            if (removals.owes(id) && isOver()) removals.settle(listOf(id))
        } catch (e: RuntimeException) {
            return
        } finally {
            retry.follow()
        }
    }

    /** Notes that those of [ids] have to go which nobody but [owner] posted last. */
    private fun oweOf(ids: List<Int>, owner: Any) {
        synchronized(ownersLock) {
            removals.owe(ids.filter { owners[it] == null || owners[it] === owner })
        }
    }

    /**
     * `plugin-bg`. Takes those of [ids] off the screen that are [owner]'s. The first failure is
     * thrown at the end; what failed stays owed. The retry is set before the first try, for one
     * that hangs.
     */
    fun remove(ids: List<Int>, owner: Any) {
        try {
            oweOf(ids, owner)
            retry.follow()
            removals.settle(ids)
        } finally {
            retry.follow()
        }
    }

    /**
     * Main thread, at a detach. Has Android cancel those of [ids] that are [owner]'s and whatever
     * is owed, and waits for nothing. The retry makes what failed, without the activity.
     */
    fun removeAtDetach(ids: List<Int>, owner: Any) {
        try {
            oweOf(ids, owner)
            removals.cancelOwed()
        } finally {
            retry.follow()
        }
    }

    companion object {
        /** The name of the thread that makes one try at what is owed. */
        const val RETRY_THREAD = "framebind-live-removal"

        /** The most ids whose owner is kept: more than two activities have in play. */
        const val MAX_OWNERS = 16
    }
}
