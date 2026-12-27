package dev.framebind.host.plugin

import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * The ids whose removal is owed. A debt is there before the removal is tried, and goes only once
 * it was made. Each has a number of its own, so that an older removal does not
 * pay a newer debt. Ids only. Any thread; no call to Android runs under the lock.
 */
class RemovalDebts {
    private val lock = Any()
    private val debts = LinkedHashMap<Int, Long>()
    private var last = 0L

    /** Whatever [ids] have now has to go. */
    fun owe(ids: List<Int>) {
        synchronized(lock) { for (id in ids) debts[id] = ++last }
    }

    /** The number of the debt of [id], or null. */
    fun of(id: Int): Long? = synchronized(lock) { debts[id] }

    /** The removal for [debt] was made. A newer debt of [id] stays. */
    fun pay(id: Int, debt: Long?) {
        synchronized(lock) { if (debt != null && debts[id] == debt) debts.remove(id) }
    }

    /** The ids that owe a removal. */
    fun ids(): List<Int> = synchronized(lock) { debts.keys.toList() }

    /** How many debts were ever noted. */
    fun noted(): Long = synchronized(lock) { last }

    /** Whether any does. */
    fun isOwed(): Boolean = synchronized(lock) { debts.isNotEmpty() }
}

/**
 * Whose turn it is on an id: the one thread that posts or removes under it. No lock: whoever finds
 * an id taken goes on without it, or waits a bounded time.
 */
internal class Turns {
    private val lock = ReentrantLock()
    private val given = lock.newCondition()
    private val taken = HashSet<Int>()

    /** Takes the turn of [id], after at most [waitMs]. True must be paired with [give]. */
    fun take(id: Int, waitMs: Long = 0): Boolean = lock.withLock {
        await(listOf(id), waitMs)
        taken.add(id)
    }

    fun give(id: Int) = lock.withLock {
        taken.remove(id)
        given.signalAll()
    }

    /** Waits until no turn of [ids] is taken, at most [waitMs]. */
    fun await(ids: List<Int>, waitMs: Long) = lock.withLock {
        var left = TimeUnit.MILLISECONDS.toNanos(waitMs)
        while (left > 0 && ids.any { it in taken }) left = given.awaitNanos(left)
    }
}

/** Lets every step run, and keeps the first failure for the end. One thread. */
class FirstFailure {
    private var first: RuntimeException? = null

    /** Runs [step]; what it throws is kept when it is the first. */
    fun during(step: () -> Unit) {
        try {
            step()
        } catch (e: RuntimeException) {
            if (first == null) first = e
        }
    }

    /** Throws the first failure, if there was one. */
    fun rethrow() {
        first?.let { throw it }
    }
}
