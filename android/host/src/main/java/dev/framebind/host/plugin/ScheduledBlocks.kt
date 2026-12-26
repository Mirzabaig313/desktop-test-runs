package dev.framebind.host.plugin

import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * The most [PluginHost.schedule] blocks one plugin has waiting: scheduled, and not yet started
 * or cancelled. Past it `schedule` throws `RejectedExecutionException` to the plugin, so a
 * plugin that schedules in a loop sees it at once and nothing it scheduled earlier is dropped.
 * A block leaves the count as it starts to run, when its future is cancelled, and at close.
 */
internal const val MAX_SCHEDULED_BLOCKS = 1_024

/** `RejectedExecutionException`'s message past [MAX_SCHEDULED_BLOCKS]: a fixed sentence. */
internal const val TOO_MANY_BLOCKS = "this plugin has 1,024 scheduled blocks waiting"

/**
 * One plugin's waiting [PluginHost.schedule] blocks, counted against [MAX_SCHEDULED_BLOCKS].
 * Any thread: the plugin's (take, cancel), `plugin-control` (a block starts), main (close).
 */
internal class ScheduledBlocks {
    private val count = AtomicInteger()

    /** The slots taken and not given back, so close can give back what never ran. */
    private val live: MutableSet<Slot> = ConcurrentHashMap.newKeySet()

    /** Waiting blocks now. Read by tests. */
    val waiting: Int get() = count.get()

    /** Any thread: a slot for one block, or null at [MAX_SCHEDULED_BLOCKS]. */
    fun take(): Slot? {
        while (true) {
            val now = count.get()
            if (now >= MAX_SCHEDULED_BLOCKS) return null
            if (count.compareAndSet(now, now + 1)) return Slot().also { live += it }
        }
    }

    /**
     * Main thread, at close, after the control executor is shut down (blocks not due are
     * dropped there without running): gives back every slot still taken.
     */
    fun releaseAll() {
        for (slot in live) slot.release()
    }

    /** One block's place in the count; given back once, whichever path comes first. */
    inner class Slot {
        private val given = AtomicBoolean(false)

        /** Any thread. */
        fun release() {
            if (!given.compareAndSet(false, true)) return
            live -= this
            count.decrementAndGet()
        }
    }
}

/**
 * The future [PluginHost.schedule] returns: [inner]'s, with a [cancel] that gives the block's
 * slot back. A cancelled block leaves the executor's queue without running
 * (`removeOnCancelPolicy`), so its own start never gives the slot back.
 */
internal class SlotFuture(
    private val inner: Future<*>,
    private val slot: ScheduledBlocks.Slot,
) : Future<Any?> {
    /** Any thread. */
    override fun cancel(mayInterruptIfRunning: Boolean): Boolean {
        val cancelled = inner.cancel(mayInterruptIfRunning)
        if (cancelled) slot.release()
        return cancelled
    }

    override fun isCancelled(): Boolean = inner.isCancelled
    override fun isDone(): Boolean = inner.isDone
    override fun get(): Any? = inner.get()
    override fun get(timeout: Long, unit: TimeUnit): Any? = inner.get(timeout, unit)
}
