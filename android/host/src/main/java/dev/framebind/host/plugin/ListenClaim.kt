package dev.framebind.host.plugin

import java.util.concurrent.Future
import java.util.concurrent.atomic.AtomicInteger

/**
 * The most listen and unlisten tasks of one background plugin waiting on `plugin-control` at
 * once: 2, at most one Unlisten followed by at most one Listen. A bound by construction on the
 * Kotlin side alone, not a count that is checked; see [ListenClaim].
 */
internal const val MAX_QUEUED_LISTEN_HOOKS = 2

/**
 * One queued Listen task's claim. Exactly one side wins it, once: the task, as it starts
 * ([start]), or the pump, when the Unlisten for the same plugin arrives first ([skip]); the
 * pump then cancels the task and queues no Unlisten, so the plugin sees neither hook.
 * `Future.cancel(false)` alone cannot decide this, since it also succeeds on a running task.
 *
 * Why the queue holds at most [MAX_QUEUED_LISTEN_HOOKS] of a plugin's listen and unlisten
 * tasks. The pump passes them on strictly alternating, a Listen first: it drops a Listen after
 * a Listen and an Unlisten with no Listen before it (`PluginBridge.handleListen`), whatever
 * the sender did. Rust alternates them per channel anyway: `bridge/mod.rs` sends a Listen when a
 * channel's first listener arrives, and from `set_native` for a channel that already had
 * listeners, which is that channel's first Listen to the new native side; it sends an Unlisten
 * when the last listener leaves, and none after `close`. Each plugin has one channel. So every
 * Unlisten passed on has the Listen just before it: it is queued only when that Listen has
 * started, and `plugin-control` runs tasks in arrival order, so every task queued before that
 * Listen has already run and the queue then holds at most that Unlisten. The next Listen adds
 * one task; its Unlisten either removes it (skip) or finds it started, which again means
 * everything before it ran. So at most one Unlisten followed by at most one Listen wait.
 */
internal class ListenClaim {
    private val state = AtomicInteger(QUEUED)

    /** Pump thread only: the Listen task, for [skip]'s winner to take out of the queue. */
    var task: Future<*>? = null

    /** `plugin-control`, first in the Listen task: true when the task may run onListen. */
    fun start(): Boolean = state.compareAndSet(QUEUED, STARTED)

    /** Pump thread, on the Unlisten: true when the Listen had not started and now never does. */
    fun skip(): Boolean = state.compareAndSet(QUEUED, SKIPPED)

    private companion object {
        const val QUEUED = 0
        const val STARTED = 1
        const val SKIPPED = 2
    }
}
