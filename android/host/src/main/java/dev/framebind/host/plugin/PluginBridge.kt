package dev.framebind.host.plugin

import android.app.Activity
import android.content.Intent
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.Future
import java.util.concurrent.FutureTask
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.random.Random

/**
 * The Kotlin half of the plugin channel. The Rust half is `framebind_core::plugin::PluginBridge`.
 * One pump thread takes Rust's messages and hands each to its plugin.
 *
 * - Replies and events pass a gate that [shutdown] closes. The handle is released only once the
 *   pump has ended and nothing is inside the gate.
 * - Each message, and each reply or event that Rust wants delivered, posts one delivery to the main
 *   thread.
 * - What a plugin throws never takes the app down, except a `VirtualMachineError`.
 * - Arrays with sensitive bytes are overwritten with zeros once handed on. Nothing is logged.
 * - A call is refused before it reaches the plugin when its sensitive flag differs from
 *   [Plugin.sensitive], when it is over [Plugin.maxMessage], or when the plugin's queue is full.
 */
internal class PluginBridge private constructor(
    private val plugins: List<Plugin>,
    private val native: RustPluginQueue,
    private val main: Executor,
    internal val executors: PluginExecutors,
    private val platform: PluginPlatform,
    /** Shared by every wait in [shutdown]. */
    private val joinTimeoutMs: Long,
    random: Random,
    private val nanoTime: () -> Long,
    /** For tests: runs in [shutdown] right after the gate is shut. */
    private val afterGateShut: (() -> Unit)?,
    refusals: RefusalRecord,
) {
    private val permissions = PermissionRules(platform, refusals)

    private inner class Entry(val plugin: Plugin) : PluginHost {
        val executor: Executor = executors.forCalls(plugin)

        /** Where this plugin's cancel, listen and unlisten run. */
        val hooks: Executor = executors.forHooks(plugin)

        /** Both are read only once. */
        val maxMessage = plugin.maxMessage
        val sensitive = plugin.sensitive

        val background = executors.isBackground(plugin)

        val budget: QueuedBytes? = executors.budgetFor(plugin)

        /** Null for a background plugin. */
        val count: QueuedCalls? = executors.countFor(plugin)

        val blocks = ScheduledBlocks()

        /** Between onListen and onUnlisten. */
        @Volatile var listening = false

        /** Pump thread only. */
        var queuedListen: ListenClaim? = null

        /** Pump thread only: the last hook passed on was a Listen. */
        var listenSent = false

        /**
         * The calls handed to [executor] that have not started, in order. Whoever removes one runs
         * it: the plugin's thread its onCall, or [shutdown] its onUnrun.
         */
        val waiting = ConcurrentLinkedQueue<PluginCall>()

        val sink = ReplySink { id, status, code, message, payload ->
            pending.remove(id)
            if (status == REPLY_OK && payload != null && payload.size > maxMessage) {
                // Wiped before the refusal leaves, so nobody who sees the refusal can still find
                // the bytes.
                if (sensitive) payload.fill(0)
                send(id, REPLY_TOO_LARGE, 0, null, null)
            } else {
                send(id, status, code, message, payload)
            }
        }

        override val activity: Activity get() = platform.activity

        override fun emit(event: Int, payload: ByteArray): Boolean {
            try {
                if (!listening || payload.size > maxMessage || !enter()) return false
                val wanted = try {
                    native.event(plugin.channel, event, payload)
                } finally {
                    exit()
                }
                if (wanted) postDeliver()
                return wanted
            } finally {
                // Rust has its copy, or the event was dropped. Not only for a sensitive plugin: a
                // Rust half that only listens never tells when its own flag differs.
                payload.fill(0)
            }
        }

        override fun requestPermission(permission: String, result: (granted: Boolean) -> Unit) {
            main.execute {
                if (shut.get()) return@execute
                val code = allocateCode()
                if (code == null) {
                    // Every code is pending.
                    quietly { result(false) }
                    return@execute
                }
                permissionResults[code] = result
                platform.requestPermission(permission, code)
            }
        }

        override fun permissionState(permission: String): Int = permissions.check(permission)

        override fun requestPermissionState(permission: String, result: (state: Int) -> Unit) {
            main.execute {
                if (shut.get()) return@execute
                val now = permissions.answerWithoutAsking(permission)
                if (now != null) {
                    quietly { result(now) }
                    return@execute
                }
                val code = allocateCode()
                if (code == null) {
                    // Every code is pending.
                    quietly { result(PermissionState.DENIED) }
                    return@execute
                }
                val before = permissions.rationaleBefore(permission)
                permissionResults[code] = { granted ->
                    // A failing read or write of the record still has to give an answer, or the
                    // plugin's call would wait for ever.
                    val state = try {
                        permissions.answer(permission, granted, before)
                    } catch (e: Throwable) {
                        if (e is VirtualMachineError) throw e
                        if (granted) PermissionState.GRANTED else PermissionState.DENIED
                    }
                    quietly { result(state) }
                }
                platform.requestPermission(permission, code)
            }
        }

        override fun startForResult(
            intent: Intent,
            result: (resultCode: Int, data: Intent?) -> Unit,
        ) {
            main.execute {
                if (shut.get()) return@execute
                val code = allocateCode()
                if (code == null) {
                    // Every code is pending.
                    quietly { result(Activity.RESULT_CANCELED, null) }
                    return@execute
                }
                activityResults[code] = result
                platform.startForResult(intent, code)
            }
        }

        override fun schedule(delayMs: Long, block: () -> Unit): Future<*> {
            if (shut.get()) return cancelledFuture()
            val slot = blocks.take() ?: throw RejectedExecutionException(TOO_MANY_BLOCKS)
            return try {
                val inner = executors.schedule(delayMs) {
                    // Released as it starts, so a block can schedule the next one.
                    slot.release()
                    if (!shut.get()) quietly(block)
                }
                SlotFuture(inner, slot)
            } catch (e: RejectedExecutionException) {
                // The shutdown began after the check above.
                slot.release()
                cancelledFuture()
            }
        }
    }

    private val entries = plugins.map { Entry(it) }

    /**
     * For tests: run on `plugin-control` just before and just after a listen task claims itself.
     */
    @Volatile internal var beforeListenClaim: (() -> Unit)? = null
    @Volatile internal var afterListenClaim: (() -> Unit)? = null

    /** For tests: runs for each code [allocateCode] looks at. */
    @Volatile internal var onCodeProbe: (() -> Unit)? = null

    /** For tests: gets the payload, already wiped, of a call refused for its sensitive flag. */
    @Volatile internal var afterFlagRefusal: ((ByteArray) -> Unit)? = null

    /** For tests. */
    internal val pendingCalls: Int get() = pending.size

    /** For tests. */
    internal fun scheduledBlocks(plugin: Plugin): Int =
        entries.first { it.plugin === plugin }.blocks.waiting

    /** For tests. */
    internal fun waitingCalls(plugin: Plugin): Int =
        entries.first { it.plugin === plugin }.waiting.size
    private val byChannel = entries.associateBy { it.plugin.channel }

    /** Calls handed to a plugin that are not answered, cancelled or abandoned. */
    private val pending = ConcurrentHashMap<Long, PluginCall>()

    private val shut = AtomicBoolean(false)

    /** Set in [shutdown] before it goes through the calls that never started. */
    @Volatile private var hasTakenWaiting = false

    /**
     * [closed] and [inFlight] change only under [gate]. [idle] signals that nothing is in flight.
     */
    private val gate = ReentrantLock()
    private val idle = gate.newCondition()
    private var closed = false
    private var inFlight = 0

    private val pump = Thread(::pumpLoop, "plugin-pump").apply { isDaemon = true }

    /**
     * Request codes, main thread only. The first is random, so that a result meant for an earlier
     * activity rarely hits a pending code.
     */
    private var nextCode =
        FIRST_REQUEST_CODE + random.nextInt(LAST_REQUEST_CODE - FIRST_REQUEST_CODE + 1)
    private val permissionResults = HashMap<Int, (Boolean) -> Unit>()
    private val activityResults = HashMap<Int, (Int, Intent?) -> Unit>()

    /** A delivery from [deliverSoon] is posted and has not run. */
    private var deliverSoonPosted = false

    /** Attaches every plugin and then starts the pump, so no call finds its plugin missing. */
    private fun begin() {
        for (entry in entries) quietly { entry.plugin.onAttach(entry) }
        pump.start()
    }

    /** Main thread. */
    fun foreground(foreground: Boolean) {
        if (shut.get()) return
        for (entry in entries) quietly { entry.plugin.onForeground(foreground) }
    }

    /**
     * Main thread. True for every code in the bridge's range, also when no request waits for it.
     * That one was answered already or meant an earlier activity.
     */
    fun onPermissionResult(requestCode: Int, granted: Boolean): Boolean {
        if (requestCode !in FIRST_REQUEST_CODE..LAST_REQUEST_CODE) return false
        val result = permissionResults.remove(requestCode)
        if (result != null && !shut.get()) quietly { result(granted) }
        return true
    }

    /** Main thread. As [onPermissionResult]. */
    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode !in FIRST_REQUEST_CODE..LAST_REQUEST_CODE) return false
        val result = activityResults.remove(requestCode)
        if (result != null && !shut.get()) quietly { result(resultCode, data) }
        return true
    }

    /**
     * Main thread, before `nativeDestroy`. Later calls do nothing. Closes the queue and the gate,
     * waits for the pump and the calls that run, gives each call that never started to
     * [Plugin.onUnrun], detaches the plugins in reverse order and releases the handle.
     *
     * All waits together take at most [joinTimeoutMs]. A thread that still runs after that is left
     * behind, and the handle is then leaked and not freed under it.
     */
    fun shutdown() {
        if (!shut.compareAndSet(false, true)) return
        val deadline = nanoTime() + TimeUnit.MILLISECONDS.toNanos(joinTimeoutMs)
        fun left() = deadline - nanoTime()
        // A VirtualMachineError is held until every step has run, then rethrown.
        var fatal: VirtualMachineError? = null
        fun step(block: () -> Unit) {
            try {
                quietly(block)
            } catch (e: VirtualMachineError) {
                if (fatal == null) fatal = e
            }
        }
        step { native.close() }
        gate.withLock { closed = true }
        afterGateShut?.let { step(it) }
        // An interrupted wait gives up, and the flag is set again for the caller.
        val pumpMs = (left() + 999_999) / 1_000_000
        // Thread.join(0) would wait for ever.
        if (pumpMs > 0) {
            try {
                pump.join(pumpMs)
            } catch (e: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        val pumpEnded = !pump.isAlive
        // A running onCall ends before its plugin is detached. The calls queued behind it see
        // `shut` and stay in `waiting`.
        executors.shutdownAll()
        executors.awaitAll(deadline, nanoTime)
        // Blocks that were not due were dropped without running.
        for (entry in entries) entry.blocks.releaseAll()
        // Before the first detach, which may be slow.
        hasTakenWaiting = true
        for (entry in entries) handOverUnrun(entry, ::step)
        for (entry in entries.asReversed()) {
            entry.listening = false
            step { entry.plugin.onDetach() }
        }
        // Rust has answered or dropped these.
        for (call in pending.values) call.abandon()
        pending.clear()
        permissionResults.clear()
        activityResults.clear()
        // A pump, reply or event that still runs would use a freed handle. The handle is leaked
        // then: one small allocation, with its queue already closed.
        if (pumpEnded && awaitDrained(left())) step { native.release() }
        fatal?.let { throw it }
    }

    private fun handOverUnrun(entry: Entry, step: (() -> Unit) -> Unit) {
        while (true) {
            val call = entry.waiting.poll() ?: return
            pending.remove(call.id)
            step { call.runUnrunOn(entry.plugin) }
        }
    }

    /** Waits until nothing is inside the gate. False after [timeoutNanos] or when interrupted. */
    private fun awaitDrained(timeoutNanos: Long): Boolean {
        var left = timeoutNanos
        gate.withLock {
            while (inFlight > 0) {
                if (left <= 0) return false
                try {
                    left = idle.awaitNanos(left)
                } catch (e: InterruptedException) {
                    Thread.currentThread().interrupt()
                    return false
                }
            }
        }
        return true
    }

    /** False once the gate is shut. Pair a true with [exit]. */
    private fun enter(): Boolean = gate.withLock {
        if (closed) return false
        inFlight++
        true
    }

    private fun exit() = gate.withLock {
        inFlight--
        if (inFlight == 0) idle.signalAll()
    }

    private fun send(id: Long, status: Int, code: Int, message: String?, payload: ByteArray?) {
        if (!enter()) return
        val wanted = try {
            native.reply(id, status, code, message, payload)
        } finally {
            exit()
        }
        if (wanted) postDeliver()
    }

    private fun postDeliver() {
        main.execute {
            if (!shut.get()) platform.delivered(native.deliver())
        }
    }

    /**
     * Main thread. Posts one delivery, for a host that has no frames to run plugin work in. Rust
     * answers some calls at once, and nothing else would hand those answers to the app.
     */
    fun deliverSoon() {
        if (shut.get() || deliverSoonPosted) return
        deliverSoonPosted = true
        main.execute {
            deliverSoonPosted = false
            if (!shut.get()) platform.delivered(native.deliver())
        }
    }

    /** Main thread. The next free code, or null when all are pending. */
    private fun allocateCode(): Int? {
        if (permissionResults.size + activityResults.size >= MAX_PENDING_REQUESTS) return null
        repeat(MAX_PENDING_REQUESTS) {
            onCodeProbe?.invoke()
            val code = nextCode
            nextCode = if (code >= LAST_REQUEST_CODE) FIRST_REQUEST_CODE else code + 1
            if (code !in permissionResults && code !in activityResults) return code
        }
        return null
    }

    private fun pumpLoop() {
        while (true) {
            val message = native.wait() ?: return
            try {
                handle(message)
            } catch (e: Throwable) {
                // One bad message or one throwing plugin must not stop the pump.
                if (e is VirtualMachineError) throw e
            } finally {
                // It may hold a sensitive payload.
                message.fill(0)
                postDeliver()
            }
        }
    }

    /** Pump thread. A message that cannot be decoded is dropped. */
    private fun handle(message: ByteArray) {
        val r = MessageReader(message)
        val kind = try {
            r.u8()
        } catch (e: DecodeException) {
            return
        }
        when (kind) {
            KIND_CALL -> handleCall(r)
            KIND_CANCEL -> {
                val (id, channel) = try {
                    Pair(r.u64(), r.str()).also { r.finish() }
                } catch (e: DecodeException) {
                    return
                }
                val entry = byChannel[channel] ?: return
                // Once shut no onCancel runs, and the call must not reach onUnrun either.
                if (shut.get()) return pending.remove(id)?.abandon() ?: Unit
                entry.hooks.execute {
                    // First, so that onCancel finds the call cancelled.
                    pending.remove(id)?.abandon()
                    if (!shut.get()) quietly { entry.plugin.onCancel(id) }
                }
            }
            KIND_LISTEN, KIND_UNLISTEN -> {
                val channel = try {
                    r.str().also { r.finish() }
                } catch (e: DecodeException) {
                    return
                }
                val entry = byChannel[channel] ?: return
                handleListen(entry, kind == KIND_LISTEN)
            }
            // Rust's wake (kind 4) needs only the delivery that pumpLoop posts.
        }
    }

    /**
     * Pump thread. Drops a Listen after a Listen and an Unlisten without a Listen. For a background
     * plugin an Unlisten whose Listen has not started drops both, which keeps its waiting hooks
     * within [MAX_QUEUED_LISTEN_HOOKS].
     */
    private fun handleListen(entry: Entry, listen: Boolean) {
        if (listen == entry.listenSent) return
        entry.listenSent = listen
        if (entry.hooks !== executors.control) {
            entry.hooks.execute { runListenHook(entry, listen) }
            return
        }
        if (listen) {
            val claim = ListenClaim()
            entry.queuedListen = claim
            claim.task = executors.submitHook { if (claimForRun(claim)) runListenHook(entry, true) }
            return
        }
        val claim = entry.queuedListen
        entry.queuedListen = null
        if (claim != null && claim.skip()) {
            claim.task?.cancel(false)
            return
        }
        entry.hooks.execute { runListenHook(entry, false) }
    }

    /** False when the pump skipped it. */
    private fun claimForRun(claim: ListenClaim): Boolean {
        beforeListenClaim?.invoke()
        val started = claim.start()
        if (started) afterListenClaim?.invoke()
        return started
    }

    private fun runListenHook(entry: Entry, listen: Boolean) {
        if (shut.get()) return
        entry.listening = listen
        quietly { if (listen) entry.plugin.onListen() else entry.plugin.onUnlisten() }
    }

    private fun handleCall(r: MessageReader) {
        // Without an id there is nobody to answer.
        val id = try {
            r.u64()
        } catch (e: DecodeException) {
            return
        }
        var payload: ByteArray? = null
        try {
            val channel = r.str()
            val method = r.u32().toInt()
            val sensitive = r.bool()
            payload = r.bytes()
            r.finish()
            val entry = byChannel[channel]
            if (entry == null) {
                if (sensitive) payload.fill(0)
                send(id, REPLY_MISSING, 0, null, null)
                return
            }
            if (sensitive != entry.sensitive) {
                // One half may hold a secret that it does not wipe. Checked first, so that no other
                // answer tells anything about the call.
                payload.fill(0)
                afterFlagRefusal?.invoke(payload)
                send(id, REPLY_BAD_MESSAGE, 0, null, null)
                return
            }
            if (payload.size > entry.maxMessage) {
                if (sensitive) payload.fill(0)
                send(id, REPLY_TOO_LARGE, 0, null, null)
                return
            }
            val call = PluginCall(
                id, method, payload, sensitive, channel, entry.background, entry.sink,
            )
            handOn(entry, call)
        } catch (e: DecodeException) {
            // It may be a secret, whatever the flag said.
            payload?.fill(0)
            send(id, REPLY_BAD_MESSAGE, 0, null, null)
        }
    }

    /**
     * Pump thread. Hands [call] to its plugin's executor, or answers it as refused: "busy" when the
     * plugin's queue is full, "host gone" when its executor is shut down.
     *
     * Any other throw goes on to [pumpLoop]. The call is ended first, unless its task had already
     * started, as it does with an executor that runs tasks inline.
     */
    private fun handOn(entry: Entry, call: PluginCall) {
        pending[call.id] = call
        val task = CallTask(call, entry.budget, entry.count) { runCall(entry, call) }
        if (!task.admit()) {
            if (shut.get()) {
                // Rust still held the call when its queue closed. Left for onUnrun.
                entry.waiting += call
                return endIfTooLate(entry, call)
            }
            refuse(entry, task, call, REPLY_BUSY)
            return
        }
        entry.waiting += call
        try {
            entry.executor.execute(task)
        } catch (e: RejectedExecutionException) {
            if (task.started) throw e
            // A pool refuses when it is shut down or when its queue is full.
            val shutDown = shut.get() || (entry.executor as? ExecutorService)?.isShutdown == true
            // Left in `waiting`, where shutdown finds it for onUnrun.
            if (shut.get()) {
                task.releaseAdmission()
                return endIfTooLate(entry, call)
            }
            refuse(entry, task, call, if (shutDown) REPLY_HOST_GONE else REPLY_BUSY)
        } catch (e: Throwable) {
            failedHandOff(entry, task, call, e)
        }
        endIfTooLate(entry, call)
    }

    /** Pump thread. Ends a call that arrived after [shutdown] went through the waiting ones. */
    private fun endIfTooLate(entry: Entry, call: PluginCall) {
        if (!hasTakenWaiting || !entry.waiting.remove(call)) return
        pending.remove(call.id)
        call.abandon()
    }

    /** Pump thread. Ends the call unless its task started, then rethrows [e]. */
    private fun failedHandOff(
        entry: Entry,
        task: CallTask,
        call: PluginCall,
        e: Throwable,
    ): Nothing {
        if (!task.started) {
            try {
                refuse(entry, task, call, REPLY_HOST_GONE)
            } catch (t: Throwable) {
                // An error that the runtime preallocated may come twice, and cannot suppress
                // itself.
                if (t !== e) e.addSuppressed(t)
            }
        }
        throw e
    }

    private fun refuse(entry: Entry, task: CallTask, call: PluginCall, status: Int) {
        task.releaseAdmission()
        entry.waiting.remove(call)
        pending.remove(call.id)
        call.abandon()
        send(call.id, status, 0, null, null)
    }

    /** Runs on the plugin's thread. */
    private fun runCall(entry: Entry, call: PluginCall) {
        // When shut, the call stays in `waiting` for onUnrun.
        if (shut.get() || !entry.waiting.remove(call)) return
        call.runOn(entry.plugin)
    }

    companion object {
        /** The status of a reply. `plugin_native::REPLY_*` in Rust are the same. */
        const val REPLY_OK = 0
        const val REPLY_UNKNOWN_METHOD = 1
        const val REPLY_BAD_MESSAGE = 2
        const val REPLY_PLUGIN_ERROR = 3
        const val REPLY_MISSING = 4
        const val REPLY_HOST_GONE = 5

        /** A call or a reply was over [Plugin.maxMessage]. */
        const val REPLY_TOO_LARGE = 6

        /** The plugin's queue was full, and the call did not reach it. */
        const val REPLY_BUSY = 7

        /** The error code when the plugin threw. */
        const val PLUGIN_THREW = -1

        /** The first byte of a message, written by `plugin_native::encode`. */
        private const val KIND_CALL = 0
        private const val KIND_CANCEL = 1
        private const val KIND_LISTEN = 2
        private const val KIND_UNLISTEN = 3

        const val FIRST_REQUEST_CODE = 0x7000
        private const val LAST_REQUEST_CODE = 0xffff

        /** One for each request code, permissions and activity results together. */
        const val MAX_PENDING_REQUESTS = LAST_REQUEST_CODE - FIRST_REQUEST_CODE + 1

        private const val JOIN_TIMEOUT_MS = 2_000L

        /**
         * Main thread. Checks the plugins, opens the native side, attaches every plugin and starts
         * the pump. Null when [open] gives null. Throws [IllegalStateException] for an empty or
         * repeated channel name, a negative [Plugin.maxMessage] or a [Plugin.concurrency] below 1.
         *
         * [backgroundFor] null makes a pool for each background plugin. [random], [nanoTime],
         * [afterGateShut] and [refusals] are for tests.
         */
        fun start(
            plugins: List<Plugin>,
            main: Executor,
            backgroundFor: ((Plugin) -> ExecutorService)?,
            platform: PluginPlatform,
            joinTimeoutMs: Long = JOIN_TIMEOUT_MS,
            random: Random = Random.Default,
            nanoTime: () -> Long = System::nanoTime,
            afterGateShut: (() -> Unit)? = null,
            refusals: RefusalRecord? = null,
            open: () -> RustPluginQueue?,
        ): PluginBridge? {
            val seen = HashSet<String>()
            val concurrencies = ArrayList<Int>(plugins.size)
            for (plugin in plugins) {
                val channel = plugin.channel
                check(channel.isNotEmpty()) { "a plugin has an empty channel name" }
                check(seen.add(channel)) { "two plugins use the channel $channel" }
                // The Gradle plugin refuses a reserved `framebind.` channel. It cannot be checked
                // here, since R8 renames the plugin classes.
                check(plugin.maxMessage >= 0) { "the plugin on $channel has a negative maxMessage" }
                // Read once, so that the pools get the value that is checked here.
                val concurrency = plugin.concurrency
                check(concurrency >= 1) { "the plugin on $channel has a concurrency below 1" }
                concurrencies += concurrency
            }
            val native = open() ?: return null
            val executors = PluginExecutors(plugins, concurrencies, main, backgroundFor)
            val record = refusals ?: PreferencesRefusalRecord { platform.activity }
            val bridge = PluginBridge(
                plugins, native, main, executors, platform, joinTimeoutMs, random, nanoTime,
                afterGateShut, record,
            )
            bridge.begin()
            return bridge
        }

        private fun cancelledFuture(): Future<*> = FutureTask<Unit> {}.apply { cancel(false) }

        /**
         * Ignores what a plugin throws, except a `VirtualMachineError`, so that one plugin's bug
         * does not stop the others.
         */
        private inline fun quietly(block: () -> Unit) {
            try {
                block()
            } catch (e: Throwable) {
                // Keeps an interrupt that the plugin turned into a throw.
                if (e is InterruptedException) Thread.currentThread().interrupt()
                if (e is VirtualMachineError) throw e
            }
        }
    }
}
