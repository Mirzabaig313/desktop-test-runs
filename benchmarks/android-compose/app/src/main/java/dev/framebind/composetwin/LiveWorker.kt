package dev.framebind.composetwin

import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * The thread the Live update page posts from, as the Live Updates plugin's `plugin-bg` thread: one
 * named thread, with at most [MAX_QUEUED] jobs waiting or scheduled. The page's show, end and
 * access-check calls run here; the few the plugin makes on the main thread (see
 * [LiveUpdateController]) run there too. A job past the bound is refused and its caller says so;
 * nothing blocks.
 * A job's callers catch what they can handle; anything else (a `VirtualMachineError` among it)
 * goes to the thread's uncaught-exception handler, not into a future that nobody reads.
 */
class LiveWorker {
    private val queued = AtomicInteger()

    private val executor = ScheduledThreadPoolExecutor(1) { Thread(it, THREAD_NAME) }
        .apply { removeOnCancelPolicy = true }

    /** Any thread. Runs [job] once on the worker's thread; false when the queue is full. */
    fun execute(job: Runnable): Boolean = schedule(0, job)

    /** Any thread. Runs [job] once after [delayMs]; false when the queue is full or closed. */
    fun schedule(delayMs: Long, job: Runnable): Boolean {
        if (queued.incrementAndGet() > MAX_QUEUED) {
            queued.decrementAndGet()
            return false
        }
        try {
            executor.schedule({ run(job) }, delayMs, TimeUnit.MILLISECONDS)
        } catch (e: RejectedExecutionException) {
            queued.decrementAndGet()
            return false
        }
        return true
    }

    private fun run(job: Runnable) {
        try {
            job.run()
        } catch (e: Throwable) {
            val thread = Thread.currentThread()
            thread.uncaughtExceptionHandler?.uncaughtException(thread, e) ?: throw e
        } finally {
            queued.decrementAndGet()
        }
    }

    /** Any thread. Drops every job that has not started; later jobs are refused. */
    fun close() {
        executor.shutdownNow()
    }

    companion object {
        /** The most jobs waiting or scheduled at once; a job past it is refused. */
        const val MAX_QUEUED = 64

        const val THREAD_NAME = "live-update"
    }
}
