package dev.framebind.host.plugin

import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * The ids whose removal is owed. Each debt has its own number, so that an older removal does not
 * pay a newer one. Any thread.
 */
class RemovalDebts {
    private val lock = Any()
    private val debts = LinkedHashMap<Int, Long>()
    private var last = 0L

    fun owe(ids: List<Int>) {
        synchronized(lock) { for (id in ids) debts[id] = ++last }
    }

    /** The number of the debt of [id], or null. */
    fun of(id: Int): Long? = synchronized(lock) { debts[id] }

    /** The removal for [debt] was made. A newer debt of [id] stays. */
    fun pay(id: Int, debt: Long?) {
        synchronized(lock) { if (debt != null && debts[id] == debt) debts.remove(id) }
    }

    fun ids(): List<Int> = synchronized(lock) { debts.keys.toList() }

    /** How many debts were ever noted. */
    fun noted(): Long = synchronized(lock) { last }

    fun isOwed(): Boolean = synchronized(lock) { debts.isNotEmpty() }
}

/** Which ids a thread works on. No lock is held for the time of that work. */
internal class Turns {
    private val lock = ReentrantLock()
    private val given = lock.newCondition()
    private val taken = HashSet<Int>()

    /** Takes [id], after at most [waitMs]. Pair a true with [give]. */
    fun take(id: Int, waitMs: Long = 0): Boolean = lock.withLock {
        await(listOf(id), waitMs)
        taken.add(id)
    }

    fun give(id: Int) = lock.withLock {
        taken.remove(id)
        given.signalAll()
    }

    /** Waits until none of [ids] is taken, at most [waitMs]. */
    fun await(ids: List<Int>, waitMs: Long) = lock.withLock {
        var left = TimeUnit.MILLISECONDS.toNanos(waitMs)
        while (left > 0 && ids.any { it in taken }) left = given.awaitNanos(left)
    }
}

/** Runs every step and keeps the first failure for the end. One thread. */
class FirstFailure {
    private var first: RuntimeException? = null

    fun during(step: () -> Unit) {
        try {
            step()
        } catch (e: RuntimeException) {
            if (first == null) first = e
        }
    }

    /** Throws the first failure, if any. */
    fun rethrow() {
        first?.let { throw it }
    }
}
