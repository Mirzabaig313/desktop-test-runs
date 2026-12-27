package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.PluginCall
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Whose turn it is: one call works in the system at a time, and one `unlock` beside it. Rust twin
 * `platform::turns`.
 *
 * An app can have two activities in one process, each with a plugin of its own over the one key
 * and folder, and an activity can end while its call still works. So all plugins of a process
 * share [ofProcess], and each attached one is a [Side].
 *
 * **What waits and what is busy.** A call behind one that somebody waits for waits its turn. A
 * call behind one that nobody waits for any more is [StoreErrorCode.BUSY] at once: a Keystore that
 * hangs holds back nobody, and nothing else runs beside it. A turn ends only when its work did,
 * never with the cancel.
 *
 * The lock is held only to read or change the state. Under it a call is asked whether it was
 * cancelled; [PluginCall]'s own lock is never held around a call into here.
 */
internal class Turns {
    private val lock = ReentrantLock()

    /** Told when a turn ended or was left. */
    private val changed = lock.newCondition()
    private var work: Turn? = null
    private var unlock: Turn? = null

    /** Tests only: how many threads wait here, for a turn or for the end of a work. */
    internal val waiting: Int get() = lock.withLock { lock.getWaitQueueLength(changed) }

    /** One attached plugin: call ids are its host's own, so two sides can have the same. */
    class Side {
        internal var isClosed = false
    }

    /** One call at work. */
    class Turn internal constructor(internal val side: Side, internal val call: PluginCall) {
        /** Nobody waits for it any more. */
        internal var isLeft = false
    }

    /**
     * Waits while a call that somebody waits for is at work.
     *
     * @throws StoreException [StoreErrorCode.BUSY] behind one that nobody waits for, and
     * [StoreErrorCode.CANCELLED] once [call] is cancelled or [side] closed.
     */
    fun waitUntilFree(side: Side, call: PluginCall) = lock.withLock { awaitFree(side, call) }

    /** Takes the turn for [call], as [waitUntilFree]. From here on [endWork] has to come. */
    fun beginWork(side: Side, call: PluginCall): Turn = lock.withLock {
        awaitFree(side, call)
        Turn(side, call).also { work = it }
    }

    /**
     * Holding [lock]. The host marks a call cancelled before it runs `onCancel`, which takes the
     * lock: so a cancel is seen here, or wakes the wait, or finds the turn taken.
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

    /** Waits until the work of [turn] ended or was left. */
    fun waitForWork(turn: Turn) = lock.withLock {
        while (work === turn && !turn.isLeft) changed.awaitUninterruptibly()
    }

    /** The work of [turn] ended. */
    fun endWork(turn: Turn) = lock.withLock {
        if (work === turn) work = null
        changed.signalAll()
    }

    /** The turn of the `unlock` for [call], or null while another runs. [endUnlock] comes after. */
    fun beginUnlock(side: Side, call: PluginCall): Turn? = lock.withLock {
        requireWanted(side, call)
        if (unlock != null) return null
        Turn(side, call).also { unlock = it }
    }

    /** The `unlock` of [turn] ended. */
    fun endUnlock(turn: Turn) = lock.withLock {
        if (unlock === turn) unlock = null
    }

    /** Whether somebody still waits for [turn]. */
    fun isWanted(turn: Turn): Boolean = lock.withLock { !turn.isLeft && !turn.call.isCancelled }

    /** The call [id] of [side] was cancelled. */
    fun cancel(side: Side, id: Long) = leave { it.side === side && it.call.id == id }

    /** [side] ended: no call of it begins, and nobody waits for one at work. */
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
        /** The one that every plugin of the process takes its turns at. */
        val ofProcess = Turns()
    }
}
