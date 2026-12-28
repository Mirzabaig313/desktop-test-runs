package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.PluginCall
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * One call at a time works in the system, plus one `unlock`. All plugins of a process share
 * [ofProcess], since two activities share one key and folder, and an activity can end while its
 * call works.
 *
 * A call behind a wanted one waits. Behind a cancelled one it is [StoreErrorCode.BUSY] at once, so
 * a hung Keystore holds up nobody. A turn ends only when its work does. A call's own lock is never
 * held when calling in here.
 */
internal class Turns {
    private val lock = ReentrantLock()

    private val changed = lock.newCondition()
    private var work: Turn? = null
    private var unlock: Turn? = null

    /** For tests. */
    internal val waiting: Int get() = lock.withLock { lock.getWaitQueueLength(changed) }

    /** One per attached plugin, as hosts number calls independently. */
    class Side {
        internal var isClosed = false
    }

    class Turn internal constructor(internal val side: Side, internal val call: PluginCall) {
        internal var isLeft = false
    }

    /**
     * @throws StoreException [StoreErrorCode.BUSY] behind a cancelled call,
     * [StoreErrorCode.CANCELLED] once [call] is cancelled or [side] closed.
     */
    fun waitUntilFree(side: Side, call: PluginCall) = lock.withLock { awaitFree(side, call) }

    /** [endWork] must follow. */
    fun beginWork(side: Side, call: PluginCall): Turn = lock.withLock {
        awaitFree(side, call)
        Turn(side, call).also { work = it }
    }

    /**
     * Holds [lock]. A call is marked cancelled before `onCancel` takes the lock, so no cancel is
     * missed.
     */
    private fun awaitFree(side: Side, call: PluginCall) {
        while (true) {
            requireWanted(side, call)
            val running = work ?: return
            if (running.isLeft) throw StoreException(StoreErrorCode.BUSY)
            changed.awaitUninterruptibly()
        }
    }

    private fun requireWanted(side: Side, call: PluginCall) {
        if (side.isClosed || call.isCancelled) throw StoreException(StoreErrorCode.CANCELLED)
    }

    fun waitForWork(turn: Turn) = lock.withLock {
        while (work === turn && !turn.isLeft) changed.awaitUninterruptibly()
    }

    fun endWork(turn: Turn) = lock.withLock {
        if (work === turn) work = null
        changed.signalAll()
    }

    /** Null while another runs. [endUnlock] must follow. */
    fun beginUnlock(side: Side, call: PluginCall): Turn? = lock.withLock {
        requireWanted(side, call)
        if (unlock != null) return null
        Turn(side, call).also { unlock = it }
    }

    fun endUnlock(turn: Turn) = lock.withLock {
        if (unlock === turn) unlock = null
    }

    fun isWanted(turn: Turn): Boolean = lock.withLock { !turn.isLeft && !turn.call.isCancelled }

    fun cancel(side: Side, id: Long) = leave { it.side === side && it.call.id == id }

    /** No call of [side] starts, and those at work are abandoned. */
    fun close(side: Side) = lock.withLock {
        side.isClosed = true
        leave { it.side === side }
    }

    private fun leave(isMeant: (Turn) -> Boolean) = lock.withLock {
        work?.let { if (isMeant(it)) it.isLeft = true }
        unlock?.let { if (isMeant(it)) it.isLeft = true }
        changed.signalAll()
    }

    companion object {
        val ofProcess = Turns()
    }
}
