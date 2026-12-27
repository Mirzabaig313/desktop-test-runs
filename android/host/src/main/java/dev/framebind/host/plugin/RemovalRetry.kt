package dev.framebind.host.plugin

import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Runs a block once after a delay. The future's `cancel` drops it. */
fun interface RetryTimer {
    /** Any thread. */
    fun schedule(delayMs: Long, block: () -> Unit): Future<*>
}

/**
 * Makes again the removals that a plugin still owes ([isOwed]), by [settleOwed], for as long as the
 * process lives: after [FIRST_RETRY_MS], then after waits that double up to [MAX_RETRY_MS]. A new
 * debt, by which [noted] grows, starts the waits anew. It ends with no activity, so what failed as
 * one closed is made too. Android can freeze a process that has nothing on screen: the waits then
 * stand still until it runs again, and are over when it is killed.
 *
 * Set it ([follow]) when a removal begins, so one that hangs holds up no other id for longer than
 * the first wait. The wait is on [timer], one thread for every plugin that is there only while
 * something waits. Each try is a thread of its own, named [threadName], since a call to Android can
 * hang; at most [MAX_REMOVAL_THREADS] are there at once, which takes that many that hang. None is
 * there when nothing is owed. Tests replace [timer] and [startThread].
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

    /** Any thread. Sets the wait when something is owed and none is set, or drops it. */
    fun follow() {
        synchronized(lock) {
            // Looked at under the lock, so no older look drops a newer debt's wait.
            val isOwed = isOwed()
            val now = noted()
            val isNew = now != seen
            seen = now
            if (!isOwed || isNew) nextWaitMs = FIRST_RETRY_MS
            // A first wait goes on, so that many new debts in a row do not put the try off.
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

    /** The timer's thread. The next wait begins at once, for a try that hangs. */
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

    /** The thread [threadName]. What fails stays owed, and the next wait is for it. */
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
        /**
         * The first wait before a removal that is owed is made again. The Rust twin is
         * `FIRST_CLEAR_RETRY_MS` in `plugins/notifications/rust/src/limits.rs`.
         */
        const val FIRST_RETRY_MS = 1_000L

        /** The longest such wait. The Rust twin is `MAX_CLEAR_RETRY_MS`. */
        const val MAX_RETRY_MS = 60_000L

        /** The most tries of one plugin that hang at once. */
        const val MAX_REMOVAL_THREADS = 4
    }
}

/** The timer of the process: one thread, which ends [KEEP_ALIVE_MS] after the last wait. */
internal object ProcessTimer : RetryTimer {
    private const val KEEP_ALIVE_MS = 1_000L

    // With one core thread that may time out, the thread stays while a block waits
    // (PluginExecutors.newControl says why). An out-of-memory error, as when no thread can be
    // started, reaches the thread's uncaught-exception handler (ControlExecutor).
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
