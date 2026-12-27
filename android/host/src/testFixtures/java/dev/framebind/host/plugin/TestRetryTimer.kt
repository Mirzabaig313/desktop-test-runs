package dev.framebind.host.plugin

import java.util.concurrent.Future
import java.util.concurrent.FutureTask

/**
 * Tests only (`:host`'s test fixtures; never in the app): a [RetryTimer] whose time is the test's.
 * A block runs only in [runDue], on the calling thread. Thread-safe.
 */
class TestRetryTimer : RetryTimer {
    private class Wait(val delayMs: Long, val task: FutureTask<Unit>)

    private val waits = ArrayList<Wait>()

    /** The delays of the blocks that wait, in the order they were set. */
    val delays: List<Long>
        get() = synchronized(waits) { waiting().map { it.delayMs } }

    override fun schedule(delayMs: Long, block: () -> Unit): Future<*> {
        val task = FutureTask<Unit> { block() }
        synchronized(waits) { waits += Wait(delayMs, task) }
        return task
    }

    /** Runs every block that waits now; one that such a block sets waits for the next call. */
    fun runDue() {
        val due = synchronized(waits) { waiting().also { waits.clear() } }
        for (wait in due) {
            wait.task.run()
            wait.task.get()
        }
    }

    private fun waiting() = waits.filter { !it.task.isCancelled }
}
