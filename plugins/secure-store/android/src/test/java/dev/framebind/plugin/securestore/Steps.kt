package dev.framebind.plugin.securestore

import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/** How long a wait for another thread lasts before the test fails: a hang guard, no measure. */
const val HANG_S = 20L

/** The process died. An `Error`, so no code of the store takes it for a failure of the system. */
internal class Killed : Error()

/**
 * The calls a store makes to the system, counted from 0: a test holds one, or lets the process die
 * at one. At a kill that step is not made, and neither is any after it.
 */
internal class Steps {
    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    private val names = ArrayList<String>()
    private var held = NONE
    private var killed = NONE
    private var isHolding = false
    private var hasReturned = false

    /** The steps since the last [hold], [killAt] or [reset]. */
    val seen: List<String> get() = lock.withLock { names.toList() }

    fun reset() = begin(NONE, NONE)

    fun hold(step: Int) = begin(step, NONE)

    fun killAt(step: Int) = begin(NONE, step)

    private fun begin(hold: Int, kill: Int) = lock.withLock {
        names.clear()
        held = hold
        killed = kill
        isHolding = false
        hasReturned = false
    }

    /** One call to the system begins. */
    fun step(name: String): Unit = lock.withLock {
        val number = names.size
        names += name
        if (killed != NONE && number >= killed) throw Killed()
        if (number != held) return
        isHolding = true
        changed.signalAll()
        while (held == number) check(changed.await(3 * HANG_S, TimeUnit.SECONDS)) { "held" }
        isHolding = false
    }

    /** Whether the next step is the one the process dies at. */
    val isLast: Boolean get() = lock.withLock { names.size == killed }

    fun letGo() = lock.withLock {
        held = NONE
        changed.signalAll()
    }

    /** The call that the test watches has returned to the bridge. */
    fun callReturned() = lock.withLock {
        hasReturned = true
        changed.signalAll()
    }

    /** Waits until the step is held; false when the call returned without coming to it. */
    fun awaitHeld(): Boolean = lock.withLock {
        while (!isHolding && !hasReturned) awaitChange()
        isHolding
    }

    fun awaitReturn() = lock.withLock { while (!hasReturned) awaitChange() }

    private fun awaitChange() =
        check(changed.await(HANG_S, TimeUnit.SECONDS)) { "nothing within the hang guard" }

    private companion object {
        const val NONE = -1
    }
}
