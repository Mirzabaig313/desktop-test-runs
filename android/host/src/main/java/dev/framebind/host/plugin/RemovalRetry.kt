package dev.framebind.host.plugin

import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

fun interface RetryTimer {
    /** Runs [block] once after [delayMs]. `cancel` on the future drops it. Any thread. */
    fun schedule(delayMs: Long, block: () -> Unit): Future<*>
}

/**
 * Repeats the removals that a plugin still owes, for as long as the process lives: after
 * [FIRST_RETRY_MS], then with waits that double up to [MAX_RETRY_MS]. A new debt starts the waits
 * again. While Android has the process frozen nothing happens.
 *
 * Call [follow] when a removal begins, so that one that hangs does not hold up the others. Each try
 * gets its own thread named [threadName], since a call to Android can hang, and at most
 * [MAX_REMOVAL_THREADS] exist at once. [noted] counts the debts ever made. [timer] and
 * [startThread] are for tests.
 */
class RemovalRetry(
    private val threadName: String,
    private val isOwed: () -> Boolean,
    private val noted: () -> Long,
    private val settleOwed: () -> Unit,
    private val timer: RetryTimer = ProcessTimer,
    private val startThread: (() -> Unit) -> Unit = { work ->
        thread(isDaemon = true, name = threadName, block = work)
    },
) {
    private val lock = Any()
    private var waiting: Future<*>? = null
    private var nextWaitMs = FIRST_RETRY_MS
    private var waitingMs = 0L
    private var seen = 0L
    private var running = 0

    /**
     * Any thread. Starts a wait when something is owed and none runs, or drops it when nothing is.
     */
    fun follow() {
        synchronized(lock) {
            // Read under the lock, so that an older answer does not drop the wait of a newer debt.
            val isOwed = isOwed()
            val now = noted()
            val isNew = now != seen
            seen = now
            if (!isOwed || isNew) nextWaitMs = FIRST_RETRY_MS
            // A first wait goes on, or many new debts in a row would put the try off again and
            // again.
            if (!isOwed || (isNew && waitingMs > FIRST_RETRY_MS)) {
                waiting?.cancel(false)
                waiting = null
            }
            if (isOwed && waiting == null) {
                waiting = timer.schedule(nextWaitMs, ::due)
                waitingMs = nextWaitMs
                nextWaitMs = minOf(nextWaitMs * 2, MAX_RETRY_MS)
            }
        }
    }

    /** The next wait begins at once, in case this try hangs. */
    private fun due() {
        val mayStart = synchronized(lock) {
            waiting = null
            val isFree = running < MAX_REMOVAL_THREADS
            if (isFree) running++
            isFree
        }
        try {
            if (mayStart) startCounted()
        } finally {
            follow()
        }
    }

    private fun startCounted() {
        var hasStarted = false
        try {
            startThread(::retry)
            hasStarted = true
        } finally {
            if (!hasStarted) ended()
        }
    }

    /** What fails stays owed for the next wait. */
    private fun retry() {
        try {
            settleOwed()
        } catch (e: RuntimeException) {
            return
        } finally {
            ended()
            follow()
        }
    }

    private fun ended() = synchronized(lock) { running-- }

    companion object {
        /** Equal to `FIRST_CLEAR_RETRY_MS` in the notifications plugin's Rust half. */
        const val FIRST_RETRY_MS = 1_000L

        /** Equal to `MAX_CLEAR_RETRY_MS` in the notifications plugin's Rust half. */
        const val MAX_RETRY_MS = 60_000L

        /** The most tries of one plugin that run at once. */
        const val MAX_REMOVAL_THREADS = 4
    }
}

/** One thread for all plugins, which ends [KEEP_ALIVE_MS] after the last wait. */
internal object ProcessTimer : RetryTimer {
    private const val KEEP_ALIVE_MS = 1_000L

    // The thread stays while a block waits, as PluginExecutors.newControl explains.
    private val executor = ControlExecutor { work ->
        Thread(work, "framebind-removal-timer").apply { isDaemon = true }
    }.apply {
        removeOnCancelPolicy = true
        setKeepAliveTime(KEEP_ALIVE_MS, TimeUnit.MILLISECONDS)
        allowCoreThreadTimeOut(true)
    }

    override fun schedule(delayMs: Long, block: () -> Unit): Future<*> =
        executor.schedule(block, delayMs, TimeUnit.MILLISECONDS)
}
