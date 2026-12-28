package dev.framebind.composetwin

import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class LiveWorker {
    private val queued = AtomicInteger()

    private val executor = ScheduledThreadPoolExecutor(1) { Thread(it, THREAD_NAME) }
        .apply { removeOnCancelPolicy = true }

    fun execute(job: Runnable): Boolean = schedule(0, job)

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

    fun close() {
        executor.shutdownNow()
    }

    companion object {
        const val MAX_QUEUED = 64

        const val THREAD_NAME = "live-update"
    }
}
