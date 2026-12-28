package dev.framebind.host.plugin

import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/** The most [PluginHost.schedule] blocks that one plugin has waiting. Past it `schedule` throws. */
internal const val MAX_SCHEDULED_BLOCKS = 1_024

internal const val TOO_MANY_BLOCKS = "this plugin has 1,024 scheduled blocks waiting"

/** Counts one plugin's waiting [PluginHost.schedule] blocks. Any thread. */
internal class ScheduledBlocks {
    private val count = AtomicInteger()

    /** The slots not given back yet. */
    private val live: MutableSet<Slot> = ConcurrentHashMap.newKeySet()

    /** For tests. */
    val waiting: Int get() = count.get()

    /** A slot for one block, or null when there are too many. */
    fun take(): Slot? {
        while (true) {
            val now = count.get()
            if (now >= MAX_SCHEDULED_BLOCKS) return null
            if (count.compareAndSet(now, now + 1)) return Slot().also { live += it }
        }
    }

    /**
     * Gives back the slots of the blocks that the shutdown dropped. Call it once the control
     * executor is shut down.
     */
    fun releaseAll() {
        for (slot in live) slot.release()
    }

    /** One block's place in the count. */
    inner class Slot {
        private val given = AtomicBoolean(false)

        /** Only the first call has an effect. */
        fun release() {
            if (!given.compareAndSet(false, true)) return
            live -= this
            count.decrementAndGet()
        }
    }
}

/**
 * The future that [PluginHost.schedule] returns. A cancelled block never runs, so [cancel] gives
 * its slot back.
 */
internal class SlotFuture(
    private val inner: Future<*>,
    private val slot: ScheduledBlocks.Slot,
) : Future<Any?> {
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
