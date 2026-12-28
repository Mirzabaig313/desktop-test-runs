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
 * For tests: a [PluginHost] that records what a plugin asks for. Give it to [Plugin.onAttach].
 * Thread-safe.
 *
 * It differs from the bridge in these points:
 * - [emit] records every event, also one that the bridge would drop. [EmittedEvent.whileListening]
 *   tells them apart.
 * - The callbacks run on the test's thread, when the test answers.
 * - [permissionState] answers what [setPermissionState] set, and the test decides the answer to
 *   [requestPermissionState].
 * - Nothing is detached. After [Plugin.onDetach] the blocks of [schedule] still run in
 *   [runScheduled].
 *
 * [scheduleLimit] is how many blocks can wait before [schedule] throws.
 */
class TestPluginHost(
    private val scheduleLimit: Int = 1_024,
) : PluginHost {
    /** Every [emit], in order. */
    val events: BlockingQueue<EmittedEvent> = LinkedBlockingQueue()

    /** Every [requestPermission], in order. */
    val permissionRequests: BlockingQueue<PermissionRequest> = LinkedBlockingQueue()

    /** Every [startForResult], in order. */
    val activityResultRequests: BlockingQueue<ActivityResultRequest> = LinkedBlockingQueue()

    /** Every [requestPermissionState], in order. */
    val permissionStateRequests: BlockingQueue<PermissionStateRequest> = LinkedBlockingQueue()

    private val permissionStates = ConcurrentHashMap<String, Int>()

    /** Blocks that have not run, in the order they were scheduled. */
    private val scheduled = ArrayList<ScheduledBlock>()

    /** Whether Rust listens, as [listen], [unlisten] and [leave] set it. False at first. */
    @Volatile var isListening = false
        private set

    /** Rust gets its first listener: runs [Plugin.onListen] on this thread. */
    fun listen(plugin: Plugin) {
        isListening = true
        plugin.onListen()
    }

    /** Rust's last listener leaves: runs [Plugin.onUnlisten] on this thread. */
    fun unlisten(plugin: Plugin) {
        isListening = false
        plugin.onUnlisten()
    }

    /** Rust's last listener left, and the plugin does not know yet. Call [unlisten] after it. */
    fun leave() {
        isListening = false
    }

    /** Always throws [UnsupportedOperationException], since a JVM test has no activity. */
    override val activity: Activity
        get() = throw UnsupportedOperationException("TestPluginHost has no activity")

    /**
     * Records the event with a copy of [payload], overwrites [payload] with zeros as the bridge
     * does, and returns [isListening].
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

    /** Records the request. [result] runs when the test answers it. */
    override fun requestPermission(permission: String, result: (granted: Boolean) -> Unit) {
        permissionRequests += PermissionRequest(permission, result)
    }

    /**
     * Sets what [permissionState] answers for [permission]: [PermissionState.GRANTED],
     * [PermissionState.DENIED] or [PermissionState.NOT_DECLARED]. Throws [IllegalArgumentException]
     * for anything else, which the bridge never answers there.
     */
    fun setPermissionState(permission: String, state: Int) {
        require(state in CHECK_STATES) { "a check answers GRANTED, DENIED or NOT_DECLARED" }
        permissionStates[permission] = state
    }

    /** [PermissionState.DENIED] unless [setPermissionState] set another. */
    override fun permissionState(permission: String): Int =
        permissionStates[permission] ?: PermissionState.DENIED

    /**
     * Records the request. [result] runs when the test answers it, also in cases where the bridge
     * would answer by itself.
     */
    override fun requestPermissionState(permission: String, result: (state: Int) -> Unit) {
        permissionStateRequests += PermissionStateRequest(permission, result)
    }

    /** Records the request. [result] runs when the test answers it. */
    override fun startForResult(intent: Intent, result: (resultCode: Int, data: Intent?) -> Unit) {
        activityResultRequests += ActivityResultRequest(intent, result)
    }

    /**
     * Records [block], which runs in [runScheduled] only. `cancel(false)` on the future drops it.
     * Throws `java.util.concurrent.RejectedExecutionException` when [scheduleLimit] blocks wait.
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

    /** The delays of the blocks that wait, shortest first. A negative delay counts as 0. */
    val scheduledDelays: List<Long>
        get() = synchronized(scheduled) { waiting().map { it.delayMs } }

    /**
     * Runs every block that waits, shortest delay first, and returns how many ran. A block that one
     * of them schedules waits for the next call. What a block throws is ignored, except a
     * [VirtualMachineError].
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
        val CHECK_STATES =
            setOf(PermissionState.GRANTED, PermissionState.DENIED, PermissionState.NOT_DECLARED)
    }
}

/**
 * An event that [TestPluginHost] recorded. [payload] is a copy. When [whileListening] is false, the
 * bridge would have dropped the event.
 */
class EmittedEvent(val event: Int, val payload: ByteArray, val whileListening: Boolean) {
    /** Never prints the bytes. */
    override fun toString() =
        "EmittedEvent(event=$event, whileListening=$whileListening, len=${payload.size})"
}

/** A [PluginHost.requestPermission] that [TestPluginHost] recorded. */
class PermissionRequest(val permission: String, private val result: (granted: Boolean) -> Unit) {
    private val answered = AtomicBoolean(false)

    /** Runs the plugin's callback on this thread. Only the first answer counts. */
    fun answer(granted: Boolean) {
        if (answered.compareAndSet(false, true)) result(granted)
    }
}

/** A [PluginHost.requestPermissionState] that [TestPluginHost] recorded. */
class PermissionStateRequest(val permission: String, private val result: (state: Int) -> Unit) {
    private val answered = AtomicBoolean(false)

    /**
     * Runs the plugin's callback with a [PermissionState] on this thread. Only the first answer
     * counts. Throws [IllegalArgumentException] for any other number.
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

/** A [PluginHost.startForResult] that [TestPluginHost] recorded. */
class ActivityResultRequest(
    val intent: Intent,
    private val result: (resultCode: Int, data: Intent?) -> Unit,
) {
    private val answered = AtomicBoolean(false)

    /** Runs the plugin's callback on this thread. Only the first answer counts. */
    fun answer(resultCode: Int, data: Intent?) {
        if (answered.compareAndSet(false, true)) result(resultCode, data)
    }
}
