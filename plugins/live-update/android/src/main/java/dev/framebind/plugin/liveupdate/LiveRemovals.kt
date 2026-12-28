package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.NotificationRemovals
import dev.framebind.host.plugin.RemovalRetry

/**
 * Takes the plugin's notifications off the screen and retries, also without an activity. One per
 * process, since the notifications outlive an activity and the next one numbers from the start
 * again. It records which plugin posted each id last, so an ending activity leaves a newer one's
 * alone.
 */
internal class LiveRemovals(
    private val removals: NotificationRemovals,
    private val notifications: Notifications,
    retry: (NotificationRemovals) -> RemovalRetry = { owed ->
        RemovalRetry(RETRY_THREAD, owed::isOwed, owed::noted, { owed.settle(owed.owed()) })
    },
) {
    private val retry = retry(removals)

    /** The newest [MAX_OWNERS] ids; an id not listed belongs to anyone. Guarded by [ownersLock]. */
    private val owners = object : LinkedHashMap<Int, Any>() {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Int, Any>?) =
            size > MAX_OWNERS
    }
    private val ownersLock = Any()

    fun owes(id: Int): Boolean = removals.owes(id)

    /** On screen now is what a former process or an ended activity left. */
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
     * Runs [show] for [owner] when the app's [dev.framebind.host.plugin.PostGate] allows: now, or
     * up to 1.5 s later on the gate's thread. [show] gets the wait in ms and returns whether it
     * posted. It is skipped if the id was ended meanwhile or [isOver]. [ended] is then called once,
     * with what [show] threw.
     */
    fun post(
        id: Int,
        owner: Any,
        isOver: () -> Boolean,
        show: (waitedMs: Long) -> Boolean,
        ended: (RuntimeException?) -> Unit,
    ) {
        // Set now, not at the post, so an older activity's detach leaves it alone.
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

    private fun takeAwayIfOwed(id: Int, isOver: () -> Boolean) {
        try {
            if (removals.owes(id) && isOver()) removals.settle(listOf(id))
        } catch (e: RuntimeException) {
            return
        } finally {
            retry.follow()
        }
    }

    private fun oweOf(ids: List<Int>, owner: Any) {
        synchronized(ownersLock) {
            removals.owe(ids.filter { owners[it] == null || owners[it] === owner })
        }
    }

    /**
     * Removes those of [ids] that are [owner]'s. The retry is scheduled first, in case the first
     * try hangs. Throws the first failure.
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

    /** Cancels without waiting; the retry handles what fails. */
    fun removeAtDetach(ids: List<Int>, owner: Any) {
        try {
            oweOf(ids, owner)
            removals.cancelOwed()
        } finally {
            retry.follow()
        }
    }

    companion object {
        const val RETRY_THREAD = "framebind-live-removal"

        /** More than two activities have in play. */
        const val MAX_OWNERS = 16
    }
}
