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

/** How long an idle pool or control thread lives before it ends; the next task makes a new one. */
internal const val IDLE_THREAD_KEEP_ALIVE_MS = 30_000L

/**
 * The most calls one plugin holds waiting: for a background plugin, in its pool's queue,
 * besides the [Plugin.concurrency] calls it runs; for a main-thread plugin, posted to the main
 * thread and not started. One number for every plugin. A call past it is refused (see
 * [newPool]'s handler, and [QueuedCalls]) and [PluginBridge] answers it `REPLY_BUSY`, its
 * payload wiped when sensitive, as Rust's own queue answers a call past its bound.
 *
 * Its Rust twin is `MAX_QUEUED` in `framebind-host/src/plugin_native/mod.rs` (1,024 messages
 * waiting for the pump), so a burst Rust accepted fits in one plugin's queue; `JniTwinsTest`
 * and Rust's `the_plugin_queue_bounds_equal_their_kotlin_twins` check the two are equal.
 * Rust's queue bound does not bound this queue: the pump takes Rust's messages as fast as
 * it can hand them on. Rust bounds the calls outstanding once taken apart, by
 * `MAX_PENDING_CALLS` (4,096 per bridge, in `framebind-core`). The bytes these calls hold are
 * bounded by [MAX_QUEUED_BYTES].
 */
internal const val MAX_QUEUED_CALLS = 1_024

/**
 * The most payload bytes one plugin's waiting calls hold, beside [MAX_QUEUED_CALLS]: 16 MiB. A
 * call is admitted while no payload bytes are queued, whatever its size (so a lone call up to
 * [Plugin.maxMessage] always gets in), or when its payload fits what is left. A call that does
 * not fit is refused as a call past [MAX_QUEUED_CALLS] is: answered `REPLY_BUSY`, its payload
 * wiped when sensitive. A zero-length payload counts 0 bytes and is admitted even while the
 * budget is spent; such calls are bounded by the count alone. The bytes are counted from
 * admission until the call's task starts on the plugin's thread (the main thread for a
 * main-thread plugin; a cancelled queued call stays counted until then, since its task still
 * holds the array), or until it is refused. One budget per plugin; there is no budget across
 * plugins. Without it, 1,024 calls at the 1 MiB default `maxMessage` hold 1 GiB on the Java
 * heap.
 *
 * Its Rust twin, with the same admission rule, is `MAX_QUEUED_BYTES` in
 * `framebind-host/src/plugin_native/mod.rs`; `JniTwinsTest` and Rust's
 * `the_plugin_queue_bounds_equal_their_kotlin_twins` check the two are equal.
 */
internal const val MAX_QUEUED_BYTES = 16L shl 20

/**
 * The payload bytes waiting in one plugin's queue ([MAX_QUEUED_BYTES]). The pump thread admits;
 * the plugin's threads and the pump release.
 */
internal class QueuedBytes {
    private val held = AtomicLong()

    /** Bytes counted now. Read by tests. */
    val current: Long get() = held.get()

    /** Pump thread: counts [size] and returns true when the call fits, else counts nothing. */
    fun tryAdmit(size: Int): Boolean {
        // Holds no bytes: only MAX_QUEUED_CALLS bounds it, even while the budget is spent.
        if (size == 0) return true
        while (true) {
            val now = held.get()
            if (now != 0L && now + size > MAX_QUEUED_BYTES) return false
            if (held.compareAndSet(now, now + size)) return true
        }
    }

    /** Any thread: [size] bytes admitted earlier leave the queue. */
    fun release(size: Int) {
        held.addAndGet(-size.toLong())
    }
}

/**
 * The calls a main-thread plugin has posted to the main thread and not started
 * ([MAX_QUEUED_CALLS]); a background plugin's pool queue counts its own. The pump thread
 * admits; the main thread and the pump release.
 */
internal class QueuedCalls {
    private val held = AtomicInteger()

    /** Pump thread: counts one call and returns true while under the bound, else counts none. */
    fun tryAdmit(): Boolean {
        while (true) {
            val now = held.get()
            if (now >= MAX_QUEUED_CALLS) return false
            if (held.compareAndSet(now, now + 1)) return true
        }
    }

    /** Any thread: one call admitted earlier leaves the queue. */
    fun release() {
        held.decrementAndGet()
    }
}

/**
 * One call handed to a plugin's executor, which runs [body]. It holds the call's admission to
 * [budget] and, for a main-thread plugin, to [count] (null for a background plugin, whose pool
 * queue counts), and gives both back once: when it starts, or when the call is refused. Tests
 * read [call].
 */
internal class CallTask(
    val call: PluginCall,
    private val budget: QueuedBytes?,
    private val count: QueuedCalls?,
    private val body: () -> Unit,
) : Runnable {
    /** True from a true [admit] until [releaseAdmission] gave the admission back. */
    private val holding = AtomicBoolean(false)

    /** Set as [run] begins: a hand-off that throws after it is not a refusal. */
    @Volatile var started = false
        private set

    /**
     * Pump thread, before the hand-off: false when the call does not fit [count] or [budget];
     * then it holds neither.
     */
    fun admit(): Boolean {
        if (count != null && !count.tryAdmit()) return false
        if (budget != null && !budget.tryAdmit(call.payload.size)) {
            count?.release()
            return false
        }
        holding.set(true)
        return true
    }

    /** Any thread: gives the admission back, once whichever path calls it first. */
    fun releaseAdmission() {
        if (!holding.compareAndSet(true, false)) return
        budget?.release(call.payload.size)
        count?.release()
    }

    /** The plugin's thread. The call leaves the queue as the task leaves it. */
    override fun run() {
        started = true
        releaseAdmission()
        body()
    }
}

/**
 * The executors a [PluginBridge] hands its plugins' hooks to: the main executor for a plugin
 * with [Plugin.runsOnMain], and for every other plugin a pool of its own, so one plugin's
 * blocked [Plugin.onCall] never holds back another plugin.
 *
 * Each pool keeps at most [Plugin.concurrency] threads and makes them only as calls arrive (a
 * plugin never called costs no thread). A pool of more than one thread ends them after
 * [IDLE_THREAD_KEEP_ALIVE_MS] idle; a pool of one keeps its thread, parked, until shutdown, which
 * keeps its calls in arrival order (see [newPool]). Calls past
 * the limit wait in arrival order in the pool's queue, up to [MAX_QUEUED_CALLS] calls and
 * [MAX_QUEUED_BYTES] of payload; a call past either is refused, and [PluginBridge] answers it
 * `REPLY_BUSY`. A main-thread plugin's calls posted to the main thread and not started have the
 * same two bounds ([countFor], [budgetFor]). Every executor is made here, at start; none is made
 * later.
 *
 * Besides the pools, one [control] executor, made whenever there is a plugin: a single daemon
 * thread, `plugin-control`, that runs every background plugin's hooks ([Plugin.onCancel],
 * [Plugin.onListen], [Plugin.onUnlisten]) and every plugin's [PluginHost.schedule] blocks, so a
 * hook reaches a plugin whose [Plugin.onCall] blocks its pool. It queues every task (a
 * `ScheduledThreadPoolExecutor` never hands a task straight to a new thread), so hooks run in
 * arrival order, and blocks by their due time.
 *
 * The control queue takes no capacity (a `ScheduledThreadPoolExecutor` has none) and refuses
 * no hook while it is open: a dropped cancel leaves its call running, a dropped listen or
 * unlisten leaves the plugin out of step with Rust. What it holds, by source:
 * - Scheduled blocks: at most [MAX_SCHEDULED_BLOCKS] waiting per plugin; past that
 *   [PluginHost.schedule] throws to the plugin ([ScheduledBlocks]).
 * - Cancels: at most one per call Rust sent. Rust sends a `Cancel` only for a call it still
 *   holds as pending, and removes the call as it does (`cancel_ui` in
 *   `framebind-core/src/plugin/bridge/mod.rs`; the timeout and token paths in `bridge/blocking.rs`).
 *   Rust holds at most `MAX_PENDING_CALLS` (4,096) pending calls per bridge, so at most that
 *   many cancels wait. A cancel for a call Kotlin has answered already still runs
 *   [Plugin.onCancel].
 * - Listens and unlistens: at most [MAX_QUEUED_LISTEN_HOOKS] (2) per background plugin. A
 *   Listen still queued, not started, when its Unlisten arrives is dropped with it
 *   ([ListenClaim]); no other pair is merged, so an Unlisten then a Listen both run.
 * The queue grows only while a hook or block runs long.
 *
 * [backgroundFor] is a test seam: when given, it supplies each background plugin's executor in
 * place of a pool (it may return one executor for several plugins). [controlKeepAliveMs] is one
 * too: how long the idle control thread lives.
 */
internal class PluginExecutors(
    plugins: List<Plugin>,
    /** Each plugin's [Plugin.concurrency], in [plugins]' order, as start-up read and checked it. */
    concurrencies: List<Int>,
    private val main: Executor,
    backgroundFor: ((Plugin) -> ExecutorService)?,
    controlKeepAliveMs: Long = IDLE_THREAD_KEEP_ALIVE_MS,
) {
    /**
     * Background plugins' hooks and every plugin's scheduled blocks; null only when there is no
     * plugin. Read by tests.
     */
    val control: ScheduledThreadPoolExecutor? =
        if (plugins.isEmpty()) null else newControl(controlKeepAliveMs)

    /** Background plugins' executors, by plugin identity. */
    private val pools = IdentityHashMap<Plugin, ExecutorService>()

    /** Every plugin's queued payload bytes, by plugin identity: one budget per plugin. */
    private val budgets = IdentityHashMap<Plugin, QueuedBytes>()

    /** Main-thread plugins' posted calls not started, by plugin identity. */
    private val counts = IdentityHashMap<Plugin, QueuedCalls>()

    /** Every executor in [pools] once, even when the seam shares one between plugins. */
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

    /**
     * Main thread, at start: where [plugin]'s calls run: the main executor, or the plugin's own
     * pool.
     */
    fun forCalls(plugin: Plugin): Executor = pools[plugin] ?: main

    /** Main thread, at start: [plugin]'s byte budget ([MAX_QUEUED_BYTES]). */
    fun budgetFor(plugin: Plugin): QueuedBytes? = budgets[plugin]

    /**
     * Main thread, at start: the count of [plugin]'s posted calls ([MAX_QUEUED_CALLS]) for a
     * main-thread plugin; null for a background plugin, whose pool queue counts its calls.
     */
    fun countFor(plugin: Plugin): QueuedCalls? = counts[plugin]

    /**
     * Main thread, at start: whether [plugin]'s calls run on its own pool, as [Plugin.runsOnMain]
     * read once at construction said.
     */
    fun isBackground(plugin: Plugin): Boolean = pools.containsKey(plugin)

    /** Tests only: the payload bytes queued for [plugin] now. */
    fun queuedBytes(plugin: Plugin): Long = budgets[plugin]?.current ?: 0L

    /**
     * Main thread, at start: where [plugin]'s cancel, listen and unlisten run: the main executor
     * for a main-thread plugin, [control] otherwise. Keyed on [pools], so [Plugin.runsOnMain] is
     * read once, here at construction, for calls and hooks alike.
     */
    fun forHooks(plugin: Plugin): Executor =
        if (isBackground(plugin)) checkNotNull(control) else main

    /**
     * Pump thread: queues [task] on `plugin-control` and returns its future, whose
     * `cancel(false)` takes it out of the queue (`removeOnCancelPolicy`). Throws
     * `RejectedExecutionException` once [shutdownAll] has run.
     */
    fun submitHook(task: Runnable): Future<*> = checkNotNull(control).submit(task)

    /**
     * Any thread: runs [task] once on `plugin-control` after [delayMs] (a negative delay as 0).
     * Throws `RejectedExecutionException` once [shutdownAll] has run.
     */
    fun schedule(delayMs: Long, task: Runnable): ScheduledFuture<*> =
        checkNotNull(control).schedule(task, delayMs.coerceAtLeast(0), TimeUnit.MILLISECONDS)

    /**
     * Starts an orderly shutdown of every executor: queued work still runs, nothing new is taken,
     * and a scheduled block not yet due is dropped (its future cancelled).
     */
    fun shutdownAll() {
        for (executor in distinct) executor.shutdown()
    }

    /**
     * Waits until every executor has terminated or [deadlineNanos] (on the [nanoTime] clock)
     * has passed. True when all have terminated; false on the deadline, and when the wait is
     * interrupted (the interrupt flag is set again and the wait stops at once).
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

    /** Tests only: every executor has terminated. */
    fun allTerminated(): Boolean = distinct.all { it.isTerminated }

    /**
     * Tests only: the most threads [plugin]'s pool has had at once; 0 for an executor that is
     * not a pool.
     */
    fun largestPoolSize(plugin: Plugin): Int =
        (pools[plugin] as? ThreadPoolExecutor)?.largestPoolSize ?: 0

    internal companion object {
        /**
         * Main thread, at start. [concurrency] core threads equal to the maximum, so up to
         * [concurrency] calls run at once (a pool whose core is smaller than its maximum grows
         * past the core only when its queue is full, and would then run a newer call ahead of
         * the queued ones). Threads are made as calls arrive.
         *
         * With [concurrency] above 1, idle threads end after [keepAliveMs], so an idle pool holds
         * no thread. With 1, the thread never times out: a lone thread retiring just as calls
         * arrive lets a later call start on a new thread ahead of an earlier one already queued,
         * and arrival order is promised only at 1. [queue] and [keepAliveMs] are test seams.
         *
         * The queue holds at most [MAX_QUEUED_CALLS]. With all [concurrency] threads busy and
         * the queue full, `execute` throws `RejectedExecutionException` on the caller's thread
         * (the pump) through `AbortPolicy`, named here so the bound holds whatever the default
         * is: the task is never queued, so the calls already queued keep their order. The
         * maximum equals the core size, so a full queue never makes an extra thread either.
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
         * The control executor: one daemon thread, made at its first task. A block cancelled
         * through its future leaves the queue, and shutdown drops blocks not yet due.
         *
         * Its thread ends after [keepAliveMs] idle, so an idle bridge holds no control thread.
         * The JDK warns that a `ScheduledThreadPoolExecutor` whose core threads time out may be
         * left with no thread when a delayed task falls due. That does not happen with one core
         * thread: `ThreadPoolExecutor.getTask` lets the last worker time out only while the
         * queue is empty, and the queue holds delayed tasks too, so the thread stays while a
         * block waits; a worker that leaves as a task is queued starts a replacement
         * (`processWorkerExit`), and one queued after it left starts a thread itself
         * (`ensurePrestart`). `aBlockScheduledPastTheKeepAliveStillRuns` pins it.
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
 * The control executor's class: a `ScheduledThreadPoolExecutor` that lets a
 * `VirtualMachineError` go on. Every task it runs is a `ScheduledFutureTask`, which stores any
 * throwable in its future, and nobody reads those futures; so a hook's or block's out-of-memory
 * or stack-overflow error would vanish. [afterExecute] takes it out of the finished future and
 * rethrows it: the worker then ends, the error reaches the thread's uncaught-exception handler
 * (as it does on a plugin's pool), and the executor starts a new worker for the queue, delayed
 * blocks included (`ThreadPoolExecutor.runWorker`, `processWorkerExit`). Any other throwable
 * stays in its future, ignored, as a hook's throw is.
 */
internal class ControlExecutor(
    threadFactory: ThreadFactory,
) : ScheduledThreadPoolExecutor(1, threadFactory) {
    /** `plugin-control`, after each task. */
    override fun afterExecute(r: Runnable, t: Throwable?) {
        super.afterExecute(r, t)
        // A throw here reaches runWorker's catch, which calls this again with it as t.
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
