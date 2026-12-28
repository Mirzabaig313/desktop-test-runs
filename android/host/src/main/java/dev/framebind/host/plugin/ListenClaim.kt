package dev.framebind.host.plugin

import java.util.concurrent.Future
import java.util.concurrent.atomic.AtomicInteger

/**
 * One background plugin has at most an Unlisten and then a Listen waiting on `plugin-control`. This
 * follows from [ListenClaim] and is not checked.
 */
internal const val MAX_QUEUED_LISTEN_HOOKS = 2

/**
 * Decides whether a queued Listen runs. Either its task claims it as it starts ([start]), or the
 * pump does when the Unlisten arrives first ([skip]), and then neither hook runs.
 * `Future.cancel(false)` cannot decide this, since it also succeeds on a running task.
 *
 * This bounds the queue: an Unlisten is queued only when its Listen has started, and by then
 * everything queued before that Listen has run.
 */
internal class ListenClaim {
    private val state = AtomicInteger(QUEUED)

    /** Pump thread only. The task that [skip] makes needless. */
    var task: Future<*>? = null

    /** Called first in the Listen task. True when it may run onListen. */
    fun start(): Boolean = state.compareAndSet(QUEUED, STARTED)

    /** True when the Listen had not started and now never does. */
    fun skip(): Boolean = state.compareAndSet(QUEUED, SKIPPED)

    private companion object {
        const val QUEUED = 0
        const val STARTED = 1
        const val SKIPPED = 2
    }
}
