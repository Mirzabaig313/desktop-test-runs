package dev.framebind.plugin.securestore

import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/** A hang guard. */
const val HANG_S = 20L

/** An `Error`, so the store does not treat it as a system failure. */
internal class Killed : Error()

/** Counts the system calls; a test holds one or kills the process there. */
internal class Steps {
    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    private val names = ArrayList<String>()
    private var held = NONE
    private var killed = NONE
    private var isHolding = false
    private var hasReturned = false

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

    val isLast: Boolean get() = lock.withLock { names.size == killed }

    fun letGo() = lock.withLock {
        held = NONE
        changed.signalAll()
    }

    fun callReturned() = lock.withLock {
        hasReturned = true
        changed.signalAll()
    }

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
