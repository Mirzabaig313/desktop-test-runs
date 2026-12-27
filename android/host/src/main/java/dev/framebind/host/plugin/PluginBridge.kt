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
 * The Kotlin half of the plugin channel; the Rust half is `framebind_core::plugin::PluginBridge`,
 * its twin. One pump thread takes Rust's messages
 * ([RustPluginQueue.wait]), decodes them and hands each to its plugin on the plugin's thread; the
 * plugins' replies and events go back through a gate.
 *
 * Rules (the `RustBridge` plugin KDoc has Rust's side of them):
 * - Plugins are attached in the same step that starts the pump, so a call Rust queued at start-up
 *   never waits with no pump, and never reaches a plugin that is not attached.
 * - Every time the wait returns a message, one delivery is posted to the main thread (Rust may
 *   have answered a call itself), and one more each time a reply or an event returns true.
 * - Replies and events pass a gate: an in-flight count, shut at [shutdown]. Once shut, they are
 *   no-ops. The handle is released only after the pump has ended and the count is back to 0.
 * - A plugin that throws anything (an `Error` too: `TODO()`, `assert`) never takes the app down:
 *   its call is answered with a plugin error, another hook's throw is ignored. Only a
 *   `VirtualMachineError` (out of memory, stack overflow) goes on, after the call is answered.
 * - Sensitive bytes are zero-filled once handed on: the message from Rust after decoding, a
 *   call's payload (see [PluginCall]) and its reply, and every array any plugin gives to
 *   [PluginHost.emit], sent or dropped.
 * - A call whose sensitive flag differs from its plugin's [Plugin.sensitive] is answered
 *   [REPLY_BAD_MESSAGE] before any other check, its payload zero-filled, and never reaches the
 *   plugin, as a Rust platform half's host refuses it. A Listen carries no flag, so a channel
 *   Rust only listens on is not checked.
 * - [Plugin.maxMessage] is enforced here as in Rust: a call over it is answered
 *   [REPLY_TOO_LARGE] without reaching the plugin, a reply over it is replaced by
 *   [REPLY_TOO_LARGE], and an event over it is dropped, before anything is copied into Rust.
 * - Threads ([PluginExecutors]): a main-thread plugin's calls and hooks run on the main thread
 *   in arrival order. A background plugin's calls run on its own pool; its cancel, listen and
 *   unlisten run on the one `plugin-control` thread, in arrival order, possibly while its
 *   onCall runs, and are not ordered with its calls. A cancel never wipes a payload under a
 *   running onCall ([PluginCall.abandon]). A call that finds its plugin's queue full
 *   ([MAX_QUEUED_CALLS], [MAX_QUEUED_BYTES]; for a main-thread plugin, its calls posted and not
 *   started) is answered [REPLY_BUSY] on the pump thread, its payload wiped when sensitive, and
 *   never reaches the plugin; one whose executor is shut down is answered [REPLY_HOST_GONE]. A
 *   plugin has at most [MAX_SCHEDULED_BLOCKS] scheduled blocks waiting; past that
 *   [PluginHost.schedule] throws.
 * - Channels: one plugin per channel, checked in [start]. The `framebind.` prefix (AGENTS.md
 *   rule 10) is not checked at run time: the Gradle plugin's plugin-list check refuses it at
 *   build time, on the channel in a plugin crate's `Cargo.toml` metadata, for a crate whose
 *   name does not start with `framebind-`; it does not read [Plugin.channel].
 * - Nothing is logged.
 */
internal class PluginBridge private constructor(
    private val plugins: List<Plugin>,
    private val native: RustPluginQueue,
    private val main: Executor,
    /** Each plugin's executor; the bridge shuts the background ones down. Tests read it too. */
    internal val executors: PluginExecutors,
    private val platform: PluginPlatform,
    /** [shutdown]'s whole budget, shared by every wait in it. */
    private val joinTimeoutMs: Long,
    random: Random,
    private val nanoTime: () -> Long,
    /** Tests only: runs in [shutdown] right after the gate is shut. */
    private val afterGateShut: (() -> Unit)?,
    /** The refusal record of [PluginHost.requestPermissionState]. */
    refusals: RefusalRecord,
) {
    /** The permission reads; the declared set is read here, once, as the bridge starts. */
    private val permissions = PermissionRules(platform, refusals)

    /** One plugin, with the state the bridge keeps for it. */
    private inner class Entry(val plugin: Plugin) : PluginHost {
        val executor: Executor = executors.forCalls(plugin)

        /** Where this plugin's cancel, listen and unlisten run. */
        val hooks: Executor = executors.forHooks(plugin)

        /** [Plugin.maxMessage] and [Plugin.sensitive], read once. */
        val maxMessage = plugin.maxMessage
        val sensitive = plugin.sensitive

        /** Calls run on the plugin's pool, as [executors] read [Plugin.runsOnMain] once. */
        val background = executors.isBackground(plugin)

        /** This plugin's queued payload bytes ([MAX_QUEUED_BYTES]). */
        val budget: QueuedBytes? = executors.budgetFor(plugin)

        /** A main-thread plugin's posted calls ([MAX_QUEUED_CALLS]); null in the background. */
        val count: QueuedCalls? = executors.countFor(plugin)

        /** This plugin's waiting [schedule] blocks, at most [MAX_SCHEDULED_BLOCKS]. */
        val blocks = ScheduledBlocks()

        /** Between onListen and onUnlisten: emit goes through. */
        @Volatile var listening = false

        /** Pump thread only: the claim of the last Listen sent to `plugin-control`, if any. */
        var queuedListen: ListenClaim? = null

        /** Pump thread only: the last Listen or Unlisten passed on was a Listen. */
        var listenSent = false

        /**
         * The calls handed to [executor] and not started, in the order they came. Whoever takes one
         * out of it runs it: the plugin's thread its onCall, or [shutdown] its onUnrun.
         */
        val waiting = ConcurrentLinkedQueue<PluginCall>()

        /** Where this plugin's calls answer: a reply over [maxMessage] is not sent. */
        val sink = ReplySink { id, status, code, message, payload ->
            pending.remove(id)
            if (status == REPLY_OK && payload != null && payload.size > maxMessage) {
                // A sensitive plugin's array is wiped before the refusal leaves, so no reader of
                // the refusal can find the bytes still there; the call's own answer wipes it
                // again afterwards.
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
                // Rust has its copy, or the event was dropped. Whatever [sensitive] says: no
                // message shows a Rust half that only listens and disagrees.
                payload.fill(0)
            }
        }

        override fun requestPermission(permission: String, result: (granted: Boolean) -> Unit) {
            main.execute {
                if (shut.get()) return@execute
                val code = allocateCode()
                if (code == null) {
                    // Every code is pending: answered as not granted, never asked.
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
                    // Every code is pending: answered as not granted, never asked.
                    quietly { result(PermissionState.DENIED) }
                    return@execute
                }
                val before = permissions.rationaleBefore(permission)
                permissionResults[code] = { granted ->
                    // The state first, so a failing read or record write still answers: the
                    // plugin's call would wait for ever without its result.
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
                    // Every code is pending: answered as cancelled, never started.
                    quietly { result(Activity.RESULT_CANCELED, null) }
                    return@execute
                }
                activityResults[code] = result
                platform.startForResult(intent, code)
            }
        }

        /** Any thread. Throws past [MAX_SCHEDULED_BLOCKS] waiting; see [PluginHost.schedule]. */
        override fun schedule(delayMs: Long, block: () -> Unit): Future<*> {
            if (shut.get()) return cancelledFuture()
            val slot = blocks.take() ?: throw RejectedExecutionException(TOO_MANY_BLOCKS)
            return try {
                val inner = executors.schedule(delayMs) {
                    // Started: no longer waiting, so a block may schedule its successor.
                    slot.release()
                    if (!shut.get()) quietly(block)
                }
                SlotFuture(inner, slot)
            } catch (e: RejectedExecutionException) {
                // Shutdown began after the check above.
                slot.release()
                cancelledFuture()
            }
        }
    }

    private val entries = plugins.map { Entry(it) }

    /**
     * Tests only: runs on `plugin-control` in a listen task just before it claims itself
     * ([ListenClaim.start]), and [afterListenClaim] just after a claim that succeeded. Null in
     * production, which passes both points.
     */
    @Volatile internal var beforeListenClaim: (() -> Unit)? = null
    @Volatile internal var afterListenClaim: (() -> Unit)? = null

    /** Tests only: runs for each code [allocateCode] looks at. Null in production. */
    @Volatile internal var onCodeProbe: (() -> Unit)? = null

    /**
     * Tests only: runs on the pump thread with the payload of a call refused for its sensitive
     * flag, zero-filled by then; no plugin sees that array. Null in production.
     */
    @Volatile internal var afterFlagRefusal: ((ByteArray) -> Unit)? = null

    /** Tests only: how many calls are handed to a plugin and not ended. */
    internal val pendingCalls: Int get() = pending.size

    /** Tests only: [plugin]'s waiting scheduled blocks ([MAX_SCHEDULED_BLOCKS]). */
    internal fun scheduledBlocks(plugin: Plugin): Int =
        entries.first { it.plugin === plugin }.blocks.waiting

    /** Tests only: [plugin]'s calls that never started and are not ended. */
    internal fun waitingCalls(plugin: Plugin): Int =
        entries.first { it.plugin === plugin }.waiting.size
    private val byChannel = entries.associateBy { it.plugin.channel }

    /** Calls handed to a plugin and not answered, cancelled or abandoned yet. */
    private val pending = ConcurrentHashMap<Long, PluginCall>()

    /** Set once, on the main thread, as [shutdown] begins. */
    private val shut = AtomicBoolean(false)

    /** Set in [shutdown] before it goes through the calls that never started. */
    @Volatile private var hasTakenWaiting = false

    /** The gate: [closed] and [inFlight] change only under [gate]; [idle] signals 0 in flight. */
    private val gate = ReentrantLock()
    private val idle = gate.newCondition()
    private var closed = false
    private var inFlight = 0

    private val pump = Thread(::pumpLoop, "plugin-pump").apply { isDaemon = true }

    /**
     * Main thread only: request codes and their callbacks. The first code is random, so a result
     * meant for an earlier activity (recreated meanwhile) is unlikely to hit a pending code.
     */
    private var nextCode =
        FIRST_REQUEST_CODE + random.nextInt(LAST_REQUEST_CODE - FIRST_REQUEST_CODE + 1)
    private val permissionResults = HashMap<Int, (Boolean) -> Unit>()
    private val activityResults = HashMap<Int, (Int, Intent?) -> Unit>()

    /** Main thread: a [deliverSoon] delivery is posted and has not run yet. */
    private var deliverSoonPosted = false

    /** Attaches every plugin, in list order, then starts the pump: one step (see the class doc). */
    private fun begin() {
        for (entry in entries) quietly { entry.plugin.onAttach(entry) }
        pump.start()
    }

    /** Main thread. [Plugin.onForeground] on each plugin, in list order. */
    fun foreground(foreground: Boolean) {
        if (shut.get()) return
        for (entry in entries) quietly { entry.plugin.onForeground(foreground) }
    }

    /**
     * Main thread. True for any code in the bridge's range ([FIRST_REQUEST_CODE] to 0xffff):
     * the pending request's callback runs once; a code not pending (answered already, or meant
     * for an earlier activity) is ignored.
     */
    fun onPermissionResult(requestCode: Int, granted: Boolean): Boolean {
        if (requestCode !in FIRST_REQUEST_CODE..LAST_REQUEST_CODE) return false
        val result = permissionResults.remove(requestCode)
        if (result != null && !shut.get()) quietly { result(granted) }
        return true
    }

    /** Main thread. As [onPermissionResult], for an activity result. */
    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode !in FIRST_REQUEST_CODE..LAST_REQUEST_CODE) return false
        val result = activityResults.remove(requestCode)
        if (result != null && !shut.get()) quietly { result(resultCode, data) }
        return true
    }

    /**
     * Main thread, from the activity's destroy path before `nativeDestroy`; runs once (later
     * calls return at once). Closes the queue (Rust answers pending calls "host gone"), shuts
     * the gate, joins the pump, which first takes the calls Rust still had queued, lets running
     * background calls and the control thread's hook or block end (queued hooks are skipped,
     * scheduled blocks not yet due dropped), hands each call that never started to its plugin's
     * [Plugin.onUnrun], detaches the plugins in reverse order, then releases the handle.
     *
     * The waits share one budget ([joinTimeoutMs], 2 s), so the main thread is held at most
     * that long whatever the plugins do. What has not ended by then is left behind: a plugin
     * is detached all the same, and the handle is leaked rather than freed under a thread that
     * may still use it.
     */
    fun shutdown() {
        if (!shut.compareAndSet(false, true)) return
        val deadline = nanoTime() + TimeUnit.MILLISECONDS.toNanos(joinTimeoutMs)
        fun left() = deadline - nanoTime()
        // A VirtualMachineError from a step (a plugin's hook) is held until every step has run,
        // then rethrown: the other plugins are still detached and the handle still released.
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
        // An interrupt never cuts shutdown short: each wait that is interrupted gives up (the
        // handle is then leaked if anything may still use it) and the flag is set again for
        // the caller.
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
        // A background onCall still running ends before its plugin is detached, within the
        // budget. Calls queued behind it see `shut` and stay in `waiting`; hooks and blocks
        // queued on the control thread see it too and do nothing.
        executors.shutdownAll()
        executors.awaitAll(deadline, nanoTime)
        // Blocks not due were dropped by shutdownAll without running: their slots go back.
        for (entry in entries) entry.blocks.releaseAll()
        // Before the first detach: a slow one keeps no plugin from what its app asked for last.
        hasTakenWaiting = true
        for (entry in entries) handOverUnrun(entry, ::step)
        for (entry in entries.asReversed()) {
            entry.listening = false
            step { entry.plugin.onDetach() }
        }
        // Rust has answered or dropped these: a later reply is ignored, a payload wiped.
        for (call in pending.values) call.abandon()
        pending.clear()
        permissionResults.clear()
        activityResults.clear()
        // A pump still running (stuck in a plugin's hook, or in the wait) would use a freed
        // handle, and so would a reply or event still inside native code: in either case the
        // handle is leaked instead. It is one small allocation per activity, and the queue
        // behind it is closed already. With the pump still running there is no point waiting
        // for the replies.
        if (pumpEnded && awaitDrained(left())) step { native.release() }
        fatal?.let { throw it }
    }

    /** Main thread, in [shutdown]: each call of [entry] that never started, in its own [step]. */
    private fun handOverUnrun(entry: Entry, step: (() -> Unit) -> Unit) {
        while (true) {
            val call = entry.waiting.poll() ?: return
            pending.remove(call.id)
            step { call.runUnrunOn(entry.plugin) }
        }
    }

    /**
     * Waits until no reply or event is in flight, at most [timeoutNanos]; the gate is shut
     * already. False on timeout, and when interrupted (the flag is set again): not drained.
     */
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

    /** Enters the gate; false once it is shut. Pair a true with [exit]. */
    private fun enter(): Boolean = gate.withLock {
        if (closed) return false
        inFlight++
        true
    }

    private fun exit() = gate.withLock {
        inFlight--
        if (inFlight == 0) idle.signalAll()
    }

    /** Any thread: one answer to Rust through the gate, and its delivery when Rust wants one. */
    private fun send(id: Long, status: Int, code: Int, message: String?, payload: ByteArray?) {
        if (!enter()) return
        val wanted = try {
            native.reply(id, status, code, message, payload)
        } finally {
            exit()
        }
        if (wanted) postDeliver()
    }

    /** Any thread: one [RustPluginQueue.deliver] on the main thread, skipped once shut down. */
    private fun postDeliver() {
        main.execute {
            if (!shut.get()) platform.delivered(native.deliver())
        }
    }

    /**
     * Main thread. Posts one [RustPluginQueue.deliver], unless one from here is still waiting;
     * none once shut down. For a host that has no frame to run plugin work in (no surface):
     * Rust answers some calls at once (over the limit, after close), and without a frame
     * nothing else would hand those answers to the app.
     */
    fun deliverSoon() {
        if (shut.get() || deliverSoonPosted) return
        deliverSoonPosted = true
        main.execute {
            deliverSoonPosted = false
            if (!shut.get()) platform.delivered(native.deliver())
        }
    }

    /**
     * Main thread. The next free code at or above [FIRST_REQUEST_CODE], wrapping below 0x10000;
     * null when [MAX_PENDING_REQUESTS] are pending. The count answers that at once; the lap of
     * the range is bounded all the same.
     */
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
                // A plugin's executor refused the work, a main-thread plugin threw (it runs here
                // when the main executor is direct, as in tests), or a bug here: the pump goes on.
                if (e is VirtualMachineError) throw e
            } finally {
                // A sensitive call's payload is in these bytes.
                message.fill(0)
                postDeliver()
            }
        }
    }

    /** Pump thread: decodes one message and hands it on; a bad one is dropped. */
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
                // Once shut no onCancel runs, and the call must not reach onUnrun.
                if (shut.get()) return pending.remove(id)?.abandon() ?: Unit
                entry.hooks.execute {
                    // Rust has dropped the call: a reply is discarded, a payload wiped (after
                    // onCall, if it runs). First, so onCancel finds the call isCancelled.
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
            // Kind 4 (Rust's wake) or a kind not known here: dropped; pumpLoop's delivery runs
            // the values.
        }
    }

    /**
     * Pump thread: hands a Listen or Unlisten to [entry]'s hooks. A Listen after a Listen, or
     * an Unlisten with no Listen before it, is dropped, for every plugin. A main-thread plugin
     * gets every other one, as it comes, never merged. For a background plugin, an Unlisten
     * whose Listen is still queued and not started drops both ([ListenClaim]): the plugin sees
     * neither hook, and its listen and unlisten tasks waiting on `plugin-control` stay within
     * [MAX_QUEUED_LISTEN_HOOKS]. Every other Listen and Unlisten runs, in arrival order.
     */
    private fun handleListen(entry: Entry, listen: Boolean) {
        // A Listen after a Listen, or an Unlisten with no Listen before it, would unbalance the
        // plugin's hooks and break the queue's bound: dropped, whatever the sender did.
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
            // Never started, and now never runs: take it out of the queue.
            claim.task?.cancel(false)
            return
        }
        entry.hooks.execute { runListenHook(entry, false) }
    }

    /** `plugin-control`: claims a Listen task for its run; false when the pump skipped it. */
    private fun claimForRun(claim: ListenClaim): Boolean {
        beforeListenClaim?.invoke()
        val started = claim.start()
        if (started) afterListenClaim?.invoke()
        return started
    }

    /** [entry]'s hook thread: one Listen or Unlisten, skipped once shut down. */
    private fun runListenHook(entry: Entry, listen: Boolean) {
        if (shut.get()) return
        entry.listening = listen
        quietly { if (listen) entry.plugin.onListen() else entry.plugin.onUnlisten() }
    }

    private fun handleCall(r: MessageReader) {
        // Without an id there is no one to answer: dropped.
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
                // The two halves disagree: one of them may hold a secret it does not wipe.
                // First, so no other answer says anything about such a call.
                payload.fill(0)
                afterFlagRefusal?.invoke(payload)
                send(id, REPLY_BAD_MESSAGE, 0, null, null)
                return
            }
            if (payload.size > entry.maxMessage) {
                // Over the plugin's limit: refused here as Rust would, and onCall never runs.
                if (sensitive) payload.fill(0)
                send(id, REPLY_TOO_LARGE, 0, null, null)
                return
            }
            val call = PluginCall(
                id, method, payload, sensitive, channel, entry.background, entry.sink,
            )
            handOn(entry, call)
        } catch (e: DecodeException) {
            // The payload may be a secret's, so wiped whatever the sensitive flag said.
            payload?.fill(0)
            send(id, REPLY_BAD_MESSAGE, 0, null, null)
        }
    }

    /**
     * Pump thread: hands [call] to its plugin's executor, or refuses it. A call that does not
     * fit its plugin's queue ([MAX_QUEUED_BYTES], [MAX_QUEUED_CALLS]: the count of a main-thread
     * plugin's posted calls, or a full pool queue) is answered `REPLY_BUSY`; one whose executor
     * is shut down is answered `REPLY_HOST_GONE`. A refused call is wiped and answered here, its
     * one answer: its task never runs, and [PluginCall.abandon] makes later answers no-ops.
     *
     * Any other throw from the hand-off is not a refusal and goes on to [pumpLoop] (which
     * rethrows a `VirtualMachineError`). If the task had not started, the call is first ended
     * as a refused one (`REPLY_HOST_GONE`), so its bytes, its `pending` entry and its answer
     * are not left behind. If it had started (a direct executor runs it inline), its own path
     * answered it.
     */
    private fun handOn(entry: Entry, call: PluginCall) {
        pending[call.id] = call
        val task = CallTask(call, entry.budget, entry.count) { runCall(entry, call) }
        if (!task.admit()) {
            if (shut.get()) {
                // Rust's queue still had it at the close, within a bound of its own. It never
                // runs, and "busy" would reach nobody.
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
            // A pool that is shut down belongs to a host going away; any other refusal is its
            // full queue (`AbortPolicy`).
            val shutDown = shut.get() || (entry.executor as? ExecutorService)?.isShutdown == true
            // Left in `waiting`: shutdown hands it to the plugin, as every call that never ran.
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

    /** Pump thread: ends a call that came once [shutdown] had gone through the waiting ones. */
    private fun endIfTooLate(entry: Entry, call: PluginCall) {
        if (!hasTakenWaiting || !entry.waiting.remove(call)) return
        pending.remove(call.id)
        call.abandon()
    }

    /**
     * Pump thread: the hand-off threw [e], not a refusal. Ends the call as a refused one if its
     * task never started, then rethrows [e]; a throw from that refusal is added to [e] as
     * suppressed, so [e] wins.
     */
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
                // The same instance (a runtime's preallocated error) cannot suppress itself.
                if (t !== e) e.addSuppressed(t)
            }
        }
        throw e
    }

    /** Pump thread: ends a call whose task never ran with [status]; see [handOn]. */
    private fun refuse(entry: Entry, task: CallTask, call: PluginCall, status: Int) {
        task.releaseAdmission()
        entry.waiting.remove(call)
        pending.remove(call.id)
        call.abandon()
        send(call.id, status, 0, null, null)
    }

    /** On the plugin's thread. */
    private fun runCall(entry: Entry, call: PluginCall) {
        // Rust has answered it "host gone" already; shutdown hands it to the plugin's onUnrun.
        if (shut.get() || !entry.waiting.remove(call)) return
        // Cancelled before it started: abandon wiped the payload, and the plugin never sees it.
        call.runOn(entry.plugin)
    }

    companion object {
        /**
         * Reply status codes; `framebind-android`'s `plugin_native::REPLY_*` match them, and
         * Rust maps each to a `PluginError` (`reply_result`).
         */
        const val REPLY_OK = 0
        const val REPLY_UNKNOWN_METHOD = 1
        const val REPLY_BAD_MESSAGE = 2
        const val REPLY_PLUGIN_ERROR = 3
        const val REPLY_MISSING = 4
        const val REPLY_HOST_GONE = 5

        /** Over [Plugin.maxMessage]: a call refused before [Plugin.onCall], or a reply not sent. */
        const val REPLY_TOO_LARGE = 6

        /**
         * A queue in front of the plugin was full ([MAX_QUEUED_CALLS], [MAX_QUEUED_BYTES]): the
         * call was refused before [Plugin.onCall] and never reached the plugin. Rust's
         * `PluginError::Busy`. [REPLY_HOST_GONE] stays for a host that is gone (an executor shut
         * down).
         */
        const val REPLY_BUSY = 7

        /** The plugin error code of a call whose plugin threw. */
        const val PLUGIN_THREW = -1

        /** Message kinds, the first byte; `plugin_native::encode` writes them. */
        private const val KIND_CALL = 0
        private const val KIND_CANCEL = 1
        private const val KIND_LISTEN = 2
        private const val KIND_UNLISTEN = 3

        /** Request codes for permissions and activity results: 0x7000 up, below 0x10000. */
        const val FIRST_REQUEST_CODE = 0x7000
        private const val LAST_REQUEST_CODE = 0xffff

        /**
         * The most permission requests and activity results pending at once, both together:
         * one per request code, 36,864. A request made while every code is pending is answered
         * at once on the main thread (no permission; `RESULT_CANCELED` and no data) and never
         * reaches the platform. A code is free again once its result arrives, and all at
         * [shutdown]: a code whose result never arrives stays used until then.
         */
        const val MAX_PENDING_REQUESTS = LAST_REQUEST_CODE - FIRST_REQUEST_CODE + 1

        /** [shutdown]'s budget for all its waits: the pump, background calls, replies in flight. */
        private const val JOIN_TIMEOUT_MS = 2_000L

        /**
         * Main thread. Checks [plugins]' channels, opens the native side ([open]; null means
         * none, and nothing is attached), attaches every plugin and starts the pump. Throws
         * [IllegalStateException] for an empty channel name, two plugins with one, a negative
         * [Plugin.maxMessage] or a [Plugin.concurrency] below 1, before [open] runs. It does not
         * check the reserved `framebind.` prefix: that check is the Gradle plugin's, at build
         * time (see the class doc).
         * [backgroundFor] gives each plugin off the main thread its executor; null makes a pool
         * per plugin ([PluginExecutors]). Either way the bridge shuts them down.
         *
         * [random] picks the first request code, [nanoTime] times [shutdown]'s budget and
         * [afterGateShut] runs inside [shutdown] right after the gate is shut: test seams, left
         * at their defaults in production. [refusals] is the refusal record of
         * [PluginHost.requestPermissionState]; null (production) is the host's private
         * preferences file, opened from [PluginPlatform.activity] at its first use.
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
                // The reserved `framebind.` prefix is checked at build time only (the Gradle
                // plugin's plugin-list check). A check on the class name here cannot work: R8
                // renames plugin classes in a release build.
                check(plugin.maxMessage >= 0) { "the plugin on $channel has a negative maxMessage" }
                // Read once: the pools are sized from the value checked here.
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

        /** A future for a block that will never run: [PluginHost.schedule] once shut down. */
        private fun cancelledFuture(): Future<*> = FutureTask<Unit> {}.apply { cancel(false) }

        /**
         * A hook's throw is ignored, an `Error` too: one plugin's bug must not stop the others
         * or the app. Only a `VirtualMachineError` goes on.
         */
        private inline fun quietly(block: () -> Unit) {
            try {
                block()
            } catch (e: Throwable) {
                // Ignored, and never logged. An interrupt a hook swallowed into a throw is kept.
                if (e is InterruptedException) Thread.currentThread().interrupt()
                if (e is VirtualMachineError) throw e
            }
        }
    }
}
