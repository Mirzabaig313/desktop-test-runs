package dev.framebind.host.plugin

import java.util.Collections
import java.util.IdentityHashMap
import java.util.concurrent.BlockingQueue
import java.util.concurrent.Executor
import java.util.concurrent.ExecutionException
import java.util.concurrent.ExecutorService
import java.util.concurrent.Future
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.ThreadFactory
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

/** How long an idle pool or control thread lives. */
internal const val IDLE_THREAD_KEEP_ALIVE_MS = 30_000L

/**
 * The most calls of one plugin that wait for its threads, or for the main thread. A further one is
 * answered "busy". Equal to `MAX_QUEUED` in Rust's `plugin_native`, so a burst that Rust accepted
 * fits.
 */
internal const val MAX_QUEUED_CALLS = 1_024

/**
 * The most payload bytes that one plugin's waiting calls hold. A call of any size is let in while
 * none are held, and an empty payload always is. A call that does not fit is answered "busy". Equal
 * to `MAX_QUEUED_BYTES` in Rust's `plugin_native`.
 */
internal const val MAX_QUEUED_BYTES = 16L shl 20

/** The payload bytes that wait in one plugin's queue. */
internal class QueuedBytes {
    private val held = AtomicLong()

    /** For tests. */
    val current: Long get() = held.get()

    /** Counts [size] and returns true, or counts nothing when it does not fit. */
    fun tryAdmit(size: Int): Boolean {
        // Only MAX_QUEUED_CALLS limits empty payloads.
        if (size == 0) return true
        while (true) {
            val now = held.get()
            if (now != 0L && now + size > MAX_QUEUED_BYTES) return false
            if (held.compareAndSet(now, now + size)) return true
        }
    }

    fun release(size: Int) {
        held.addAndGet(-size.toLong())
    }
}

/**
 * The calls that a main-thread plugin has waiting for the main thread. A background plugin's pool
 * counts its own.
 */
internal class QueuedCalls {
    private val held = AtomicInteger()

    fun tryAdmit(): Boolean {
        while (true) {
            val now = held.get()
            if (now >= MAX_QUEUED_CALLS) return false
            if (held.compareAndSet(now, now + 1)) return true
        }
    }

    fun release() {
        held.decrementAndGet()
    }
}

/**
 * A call on its way to its plugin's thread, where [body] runs. It counts towards [budget] and
 * [count] until it starts or is refused.
 */
internal class CallTask(
    val call: PluginCall,
    private val budget: QueuedBytes?,
    private val count: QueuedCalls?,
    private val body: () -> Unit,
) : Runnable {
    /** The call is counted and the count not given back. */
    private val holding = AtomicBoolean(false)

    /** Set as [run] begins. What the hand-off throws after that is no refusal. */
    @Volatile var started = false
        private set

    /** False when the call does not fit, and then nothing is counted. */
    fun admit(): Boolean {
        if (count != null && !count.tryAdmit()) return false
        if (budget != null && !budget.tryAdmit(call.payload.size)) {
            count?.release()
            return false
        }
        holding.set(true)
        return true
    }

    /** Any thread. Only the first call has an effect. */
    fun releaseAdmission() {
        if (!holding.compareAndSet(true, false)) return
        budget?.release(call.payload.size)
        count?.release()
    }

    override fun run() {
        started = true
        releaseAdmission()
        body()
    }
}

/**
 * The threads that a [PluginBridge] runs its plugins on. A plugin with [Plugin.runsOnMain] uses the
 * main executor. Every other one gets a pool of its own, so a plugin that blocks holds back no
 * other. All are made at the start.
 *
 * The [control] thread runs the hooks of background plugins and all [PluginHost.schedule] blocks. A
 * hook therefore reaches a plugin whose pool is blocked. Its queue has no limit and refuses no
 * hook, since a lost cancel or listen would leave the plugin out of step with Rust. It is still
 * bounded: [MAX_SCHEDULED_BLOCKS] blocks and [MAX_QUEUED_LISTEN_HOOKS] listen hooks for each
 * plugin, and one cancel for each call that Rust has pending.
 *
 * [backgroundFor] and [controlKeepAliveMs] are for tests.
 */
internal class PluginExecutors(
    plugins: List<Plugin>,
    /** Each plugin's [Plugin.concurrency], in the order of [plugins]. */
    concurrencies: List<Int>,
    private val main: Executor,
    backgroundFor: ((Plugin) -> ExecutorService)?,
    controlKeepAliveMs: Long = IDLE_THREAD_KEEP_ALIVE_MS,
) {
    /** Null without plugins. */
    val control: ScheduledThreadPoolExecutor? =
        if (plugins.isEmpty()) null else newControl(controlKeepAliveMs)

    /** Keyed by identity, as the maps below. */
    private val pools = IdentityHashMap<Plugin, ExecutorService>()

    private val budgets = IdentityHashMap<Plugin, QueuedBytes>()

    /** Main-thread plugins only. */
    private val counts = IdentityHashMap<Plugin, QueuedCalls>()

    /** Each executor once, since a test may share one between plugins. */
    private val distinct: Set<ExecutorService>

    init {
        for ((plugin, concurrency) in plugins.zip(concurrencies)) {
            budgets[plugin] = QueuedBytes()
            if (plugin.runsOnMain) {
                counts[plugin] = QueuedCalls()
                continue
            }
            pools[plugin] = backgroundFor?.invoke(plugin) ?: newPool(concurrency)
        }
        distinct = Collections.newSetFromMap(IdentityHashMap<ExecutorService, Boolean>()).apply {
            addAll(pools.values)
            control?.let { add(it) }
        }
    }

    /** Where [plugin]'s calls run. */
    fun forCalls(plugin: Plugin): Executor = pools[plugin] ?: main

    fun budgetFor(plugin: Plugin): QueuedBytes? = budgets[plugin]

    /** Null for a background plugin. */
    fun countFor(plugin: Plugin): QueuedCalls? = counts[plugin]

    /** Whether [plugin]'s calls run on its own pool, as [Plugin.runsOnMain] said at the start. */
    fun isBackground(plugin: Plugin): Boolean = pools.containsKey(plugin)

    /** For tests. */
    fun queuedBytes(plugin: Plugin): Long = budgets[plugin]?.current ?: 0L

    /** Where [plugin]'s cancel, listen and unlisten run. */
    fun forHooks(plugin: Plugin): Executor =
        if (isBackground(plugin)) checkNotNull(control) else main

    /**
     * Queues [task] on `plugin-control`. `cancel(false)` on the future removes it from the queue.
     * Throws `RejectedExecutionException` after [shutdownAll].
     */
    fun submitHook(task: Runnable): Future<*> = checkNotNull(control).submit(task)

    /**
     * Runs [task] on `plugin-control` after [delayMs]. Throws `RejectedExecutionException` after
     * [shutdownAll].
     */
    fun schedule(delayMs: Long, task: Runnable): ScheduledFuture<*> =
        checkNotNull(control).schedule(task, delayMs.coerceAtLeast(0), TimeUnit.MILLISECONDS)

    /** Queued work still runs, but a scheduled block that is not due is dropped. */
    fun shutdownAll() {
        for (executor in distinct) executor.shutdown()
    }

    /**
     * Waits until every executor has ended. False when [deadlineNanos] passes first, or when
     * interrupted.
     */
    fun awaitAll(deadlineNanos: Long, nanoTime: () -> Long): Boolean {
        for (executor in distinct) {
            val left = (deadlineNanos - nanoTime()).coerceAtLeast(0)
            try {
                if (!executor.awaitTermination(left, TimeUnit.NANOSECONDS)) return false
            } catch (e: InterruptedException) {
                Thread.currentThread().interrupt()
                return false
            }
        }
        return true
    }

    /** For tests. */
    fun allTerminated(): Boolean = distinct.all { it.isTerminated }

    /** For tests. 0 for an executor that is not a pool. */
    fun largestPoolSize(plugin: Plugin): Int =
        (pools[plugin] as? ThreadPoolExecutor)?.largestPoolSize ?: 0

    internal companion object {
        /**
         * A pool of [concurrency] threads, made as calls arrive. When its queue is full it throws
         * `RejectedExecutionException`.
         *
         * The core size equals the maximum. A smaller core would grow only on a full queue, and
         * then run a newer call before the queued ones. Idle threads end after [keepAliveMs], but
         * not the thread of a pool of one: if it ended just as calls arrive, a later call could
         * start before an earlier one.
         */
        fun newPool(
            concurrency: Int,
            keepAliveMs: Long = IDLE_THREAD_KEEP_ALIVE_MS,
            queue: BlockingQueue<Runnable> = LinkedBlockingQueue(MAX_QUEUED_CALLS),
        ): ThreadPoolExecutor =
            ThreadPoolExecutor(
                concurrency, concurrency, keepAliveMs, TimeUnit.MILLISECONDS, queue,
                { r -> Thread(r, "plugin-bg").apply { isDaemon = true } },
                ThreadPoolExecutor.AbortPolicy(),
            ).apply { allowCoreThreadTimeOut(concurrency > 1) }

        /**
         * The control executor: one thread, which ends when idle.
         *
         * The JDK warns that a scheduled executor whose core threads time out may have no thread
         * when a task falls due. With one core thread that does not happen, since the last worker
         * stays while the queue holds a task, delayed ones included.
         */
        fun newControl(keepAliveMs: Long): ScheduledThreadPoolExecutor =
            ControlExecutor { r -> Thread(r, "plugin-control").apply { isDaemon = true } }.apply {
                executeExistingDelayedTasksAfterShutdownPolicy = false
                removeOnCancelPolicy = true
                setKeepAliveTime(keepAliveMs, TimeUnit.MILLISECONDS)
                allowCoreThreadTimeOut(true)
            }
    }
}

/**
 * Lets a `VirtualMachineError` through. A `ScheduledThreadPoolExecutor` keeps what a task throws in
 * its future, which nobody reads here. Rethrown, it reaches the thread's uncaught-exception
 * handler, and a new thread takes over the queue.
 */
internal class ControlExecutor(
    threadFactory: ThreadFactory,
) : ScheduledThreadPoolExecutor(1, threadFactory) {
    override fun afterExecute(r: Runnable, t: Throwable?) {
        super.afterExecute(r, t)
        // The throw below brings runWorker here again, with it as t.
        if (t != null || r !is Future<*> || !r.isDone || r.isCancelled) return
        val cause = try {
            r.get()
            null
        } catch (e: ExecutionException) {
            e.cause
        }
        if (cause is VirtualMachineError) throw cause
    }
}
