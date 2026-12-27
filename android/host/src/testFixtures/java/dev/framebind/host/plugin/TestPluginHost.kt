package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import java.util.concurrent.BlockingQueue
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutionException
import java.util.concurrent.Future
import java.util.concurrent.FutureTask
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Tests only (`:host`'s test fixtures; never in the app): a [PluginHost] for a JVM unit test.
 * Give it to [Plugin.onAttach]; it records what the plugin asks of the host for the test to read
 * and answer. Thread-safe. [emit] zero-fills the plugin's array, as the bridge does.
 *
 * Unlike the bridge, every [emit] is recorded: the bridge drops one while Rust is not listening
 * (before [Plugin.onListen], after [Plugin.onUnlisten]) or over [Plugin.maxMessage]. Each
 * [EmittedEvent] says whether Rust was listening when it was emitted, as set by [listen] and
 * [unlisten]. The callbacks of [requestPermission], [requestPermissionState] and
 * [startForResult] run on the test's thread, not the main thread. [permissionState] answers
 * what [setPermissionState] scripted, and each [requestPermissionState] waits for the test's
 * answer: the bridge's declared check and `BLOCKED` rule are not played. There is no detach:
 * after the test calls [Plugin.onDetach], [schedule] still records blocks and [runScheduled]
 * runs them, where the bridge drops them.
 * [scheduleLimit] is how many blocks may wait at once before [schedule] throws, as the bridge's
 * limit (1,024 by default).
 */
class TestPluginHost(
    private val scheduleLimit: Int = 1_024,
) : PluginHost {
    /** Every [emit], in order, each with a copy of its payload. */
    val events: BlockingQueue<EmittedEvent> = LinkedBlockingQueue()

    /** Every [requestPermission], in order, for the test to [PermissionRequest.answer]. */
    val permissionRequests: BlockingQueue<PermissionRequest> = LinkedBlockingQueue()

    /** Every [startForResult], in order, for the test to [ActivityResultRequest.answer]. */
    val activityResultRequests: BlockingQueue<ActivityResultRequest> = LinkedBlockingQueue()

    /** Every [requestPermissionState], in order, for the test to answer. */
    val permissionStateRequests: BlockingQueue<PermissionStateRequest> = LinkedBlockingQueue()

    /** What [permissionState] answers, as [setPermissionState] scripts it. */
    private val permissionStates = ConcurrentHashMap<String, Int>()

    /** Blocks given to [schedule] that have not run yet, in the order they were scheduled. */
    private val scheduled = ArrayList<ScheduledBlock>()

    /** Whether Rust is listening: set by [listen], cleared by [unlisten]; false at first. */
    @Volatile var isListening = false
        private set

    /**
     * What the bridge does when Rust gets its first event listener: marks the channel listening,
     * then runs [plugin]'s [Plugin.onListen] on this thread.
     */
    fun listen(plugin: Plugin) {
        isListening = true
        plugin.onListen()
    }

    /**
     * What the bridge does when Rust's last listener leaves: marks the channel not listening,
     * then runs [plugin]'s [Plugin.onUnlisten] on this thread.
     */
    fun unlisten(plugin: Plugin) {
        isListening = false
        plugin.onUnlisten()
    }

    /**
     * Rust's last listener left, and the plugin has not been told yet: an [emit] is dropped, as on
     * the bridge. Call [unlisten] after it for the plugin's own hook.
     */
    fun leave() {
        isListening = false
    }

    /** There is no activity in a JVM test: always throws [UnsupportedOperationException]. */
    override val activity: Activity
        get() = throw UnsupportedOperationException("TestPluginHost has no activity")

    /**
     * Records [event] with a copy of [payload] and whether Rust was listening, which it
     * returns, as the bridge does; then zero-fills [payload].
     */
    override fun emit(event: Int, payload: ByteArray): Boolean {
        try {
            val taken = isListening
            events += EmittedEvent(event, payload.copyOf(), taken)
            return taken
        } finally {
            payload.fill(0)
        }
    }

    /** Records the request; [result] runs when the test answers it. */
    override fun requestPermission(permission: String, result: (granted: Boolean) -> Unit) {
        permissionRequests += PermissionRequest(permission, result)
    }

    /**
     * What [permissionState] answers for [permission] from now on: [PermissionState.GRANTED],
     * [PermissionState.DENIED] or [PermissionState.NOT_DECLARED]. Any other code throws
     * [IllegalArgumentException], [PermissionState.BLOCKED] among them, which the bridge's check
     * never answers.
     */
    fun setPermissionState(permission: String, state: Int) {
        require(state in CHECK_STATES) { "a check answers GRANTED, DENIED or NOT_DECLARED" }
        permissionStates[permission] = state
    }

    /** The state [setPermissionState] gave [permission]; [PermissionState.DENIED] when none. */
    override fun permissionState(permission: String): Int =
        permissionStates[permission] ?: PermissionState.DENIED

    /**
     * Records the request; [result] runs when the test answers it. The bridge's own answers
     * (`NOT_DECLARED` and `GRANTED` without asking, its `BLOCKED` rule, `DENIED` with every
     * request code pending) are not played here: the test answers each request with the state
     * the plugin should see.
     */
    override fun requestPermissionState(permission: String, result: (state: Int) -> Unit) {
        permissionStateRequests += PermissionStateRequest(permission, result)
    }

    /** Records the request; [result] runs when the test answers it. */
    override fun startForResult(intent: Intent, result: (resultCode: Int, data: Intent?) -> Unit) {
        activityResultRequests += ActivityResultRequest(intent, result)
    }

    /**
     * Records [block] with [delayMs]; it runs only when the test calls [runScheduled], never on
     * a clock. `cancel(false)` on the returned future drops it, as on the bridge. With
     * [scheduleLimit] blocks waiting (not run, not cancelled), throws
     * `java.util.concurrent.RejectedExecutionException` and records nothing, as the bridge does
     * past its `MAX_SCHEDULED_BLOCKS` (1,024, the default here).
     */
    override fun schedule(delayMs: Long, block: () -> Unit): Future<*> {
        val task = FutureTask<Unit> { block() }
        synchronized(scheduled) {
            if (waiting().size >= scheduleLimit) {
                throw RejectedExecutionException("$scheduleLimit scheduled blocks waiting")
            }
            scheduled += ScheduledBlock(delayMs.coerceAtLeast(0), task)
        }
        return task
    }

    /**
     * The delays of the scheduled blocks not run and not cancelled, shortest first (a negative
     * delay counts as 0, as on the bridge).
     */
    val scheduledDelays: List<Long>
        get() = synchronized(scheduled) { waiting().map { it.delayMs } }

    /**
     * Runs on this thread every block scheduled so far that is not cancelled, shortest delay
     * first (in scheduling order for equal delays), as if all their delays had passed; returns
     * how many ran. A block cancelled by an earlier one in the same call is skipped, as on the
     * bridge. A block scheduled by one of them waits for the next call. A block that throws is
     * ignored, as on the bridge, except a [VirtualMachineError], which is rethrown. There is no
     * partial advance of time: a test checks the order of deadlines, not the time between them.
     */
    fun runScheduled(): Int {
        val due = synchronized(scheduled) { waiting().also { scheduled.clear() } }
        var ran = 0
        for (block in due) {
            if (block.task.isCancelled) continue
            runIgnoringThrows(block.task)
            ran++
        }
        return ran
    }

    private fun waiting() = scheduled.filter { !it.task.isCancelled }.sortedBy { it.delayMs }

    private fun runIgnoringThrows(task: FutureTask<Unit>) {
        task.run()
        try {
            task.get()
        } catch (e: ExecutionException) {
            val cause = e.cause
            if (cause is VirtualMachineError) throw cause
        }
    }

    private class ScheduledBlock(val delayMs: Long, val task: FutureTask<Unit>)

    private companion object {
        /** The states a check may answer: never [PermissionState.BLOCKED]. */
        val CHECK_STATES =
            setOf(PermissionState.GRANTED, PermissionState.DENIED, PermissionState.NOT_DECLARED)
    }
}

/**
 * Tests only: one [PluginHost.emit] that [TestPluginHost] recorded. [payload] is a copy taken
 * before the plugin's array was zero-filled. [whileListening] is whether Rust was
 * listening at that moment ([TestPluginHost.listen]): on a device an event emitted while it is
 * false is dropped, and Rust never sees it. `toString` shows the length, not the bytes.
 */
class EmittedEvent(val event: Int, val payload: ByteArray, val whileListening: Boolean) {
    /** The event, the listening state and the length only. */
    override fun toString() =
        "EmittedEvent(event=$event, whileListening=$whileListening, len=${payload.size})"
}

/** Tests only: one [PluginHost.requestPermission] that [TestPluginHost] recorded. */
class PermissionRequest(val permission: String, private val result: (granted: Boolean) -> Unit) {
    private val answered = AtomicBoolean(false)

    /** Runs the plugin's callback with [granted] on this thread; only the first answer counts. */
    fun answer(granted: Boolean) {
        if (answered.compareAndSet(false, true)) result(granted)
    }
}

/** Tests only: one [PluginHost.requestPermissionState] that [TestPluginHost] recorded. */
class PermissionStateRequest(val permission: String, private val result: (state: Int) -> Unit) {
    private val answered = AtomicBoolean(false)

    /**
     * Runs the plugin's callback with [state], a [PermissionState] code, on this thread; only
     * the first answer counts. A code that names no state throws [IllegalArgumentException].
     */
    fun answer(state: Int) {
        require(state in ALL_STATES) { "not a PermissionState code" }
        if (answered.compareAndSet(false, true)) result(state)
    }

    private companion object {
        val ALL_STATES = setOf(
            PermissionState.GRANTED,
            PermissionState.DENIED,
            PermissionState.BLOCKED,
            PermissionState.NOT_DECLARED,
        )
    }
}

/** Tests only: one [PluginHost.startForResult] that [TestPluginHost] recorded. */
class ActivityResultRequest(
    val intent: Intent,
    private val result: (resultCode: Int, data: Intent?) -> Unit,
) {
    private val answered = AtomicBoolean(false)

    /** Runs the plugin's callback on this thread; only the first answer counts. */
    fun answer(resultCode: Int, data: Intent?) {
        if (answered.compareAndSet(false, true)) result(resultCode, data)
    }
}
