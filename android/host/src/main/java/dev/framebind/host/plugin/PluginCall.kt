package dev.framebind.host.plugin

private val EMPTY = ByteArray(0)

/** Where a [PluginCall]'s first answer goes: the bridge, which gates it and delivers it. */
internal fun interface ReplySink {
    /** Sends one answer to Rust; a `REPLY_*` [status] of [PluginBridge]. */
    fun send(id: Long, status: Int, code: Int, message: String?, payload: ByteArray?)
}

/**
 * One call. Exactly one of the reply methods takes effect; later ones are ignored. Thread-safe:
 * answer from any thread, now or after [Plugin.onCall] returns. A call cancelled by Rust, or
 * still open when the plugin is detached, is already answered; replying to it does nothing.
 *
 * On a [sensitive] call the bridge zero-fills
 * [payload] once it is used: when [Plugin.onCall] returns for a main-thread plugin, when the
 * call is answered for a background one (even while [Plugin.onCall] still runs: finish reading
 * the payload before you reply, and reply with a copy, never with [payload] itself), and when
 * it is cancelled or the plugin detached. Copy what you need to keep. The array given to
 * [reply] is zero-filled too once Rust has copied it (or once it is refused for being over
 * [Plugin.maxMessage]). A call the bridge refuses before
 * [Plugin.onCall] (its plugin's queue full, by count or by bytes) never reaches the plugin: a
 * sensitive payload is zero-filled at once, and Rust gets "busy". A cancelled call's payload is
 * wiped at once if [Plugin.onCall] had not started (it then never starts), or once
 * [Plugin.onCall] has returned, never under a running [Plugin.onCall]; the same holds at
 * shutdown, so an [Plugin.onCall] that never returns keeps its payload (the bridge does not
 * interrupt it). The payload is zero-filled once, whichever of these comes first.
 */
class PluginCall internal constructor(
    val id: Long,
    val method: Int,
    val payload: ByteArray,
    /**
     * Whether the channel carries secrets: always the plugin's own [Plugin.sensitive], as the
     * bridge refuses a call whose flag differs. The payload and the reply are then zero-filled.
     */
    val sensitive: Boolean,
    private val channel: String,
    /** A background plugin's payload is wiped on the answer, a main-thread one's after onCall. */
    private val wipePayloadOnAnswer: Boolean,
    private val sink: ReplySink,
) {
    /**
     * Guards the call's state below, so a cancel and the start or end of [Plugin.onCall] (on
     * different threads) never interleave into a missed or a second wipe.
     */
    private val lock = Any()

    /** An answer was sent, or the call was abandoned: later answers are ignored. */
    private var answered = false

    /** [abandon] ran: Rust cancelled the call, or the bridge dropped it. */
    private var cancelled = false

    /** [beginOnCall] returned true and [onCallReturned] has not run yet. */
    private var running = false

    /** The payload has been zero-filled; it never is twice. */
    private var wiped = false

    /**
     * Any thread. True once Rust cancelled this call or the bridge shut down with it pending; set
     * before [Plugin.onCancel] runs. A plugin that keeps per-call work for [Plugin.onCancel] to
     * stop registers that work first, then checks this, and stops at once if it is true: a
     * cancel that came before the registration has already run its [Plugin.onCancel]. That
     * registry is used from [Plugin.onCall]'s thread and from `plugin-control` at once, so it
     * must be thread-safe (a `ConcurrentHashMap`, say).
     */
    val isCancelled: Boolean get() = synchronized(lock) { cancelled }

    /** Tests only: how many times the payload was zero-filled (0 or 1). */
    internal val payloadWipes: Int get() = synchronized(lock) { if (wiped) 1 else 0 }

    /** Success, with [payload] as the result. */
    fun reply(payload: ByteArray = EMPTY) = answer(PluginBridge.REPLY_OK, 0, null, payload)

    /**
     * The plugin's own error: a [code] it defines and a short [message] (Rust keeps 256
     * chars). Never a secret.
     */
    fun error(code: Int, message: String) =
        answer(PluginBridge.REPLY_PLUGIN_ERROR, code, message, null)

    /** The plugin has no method [method]. */
    fun unknownMethod() = answer(PluginBridge.REPLY_UNKNOWN_METHOD, 0, null, null)

    /** The payload could not be decoded or holds a bad value. */
    fun badMessage() = answer(PluginBridge.REPLY_BAD_MESSAGE, 0, null, null)

    private fun answer(status: Int, code: Int, message: String?, reply: ByteArray?) {
        try {
            val first = synchronized(lock) { !answered.also { answered = true } }
            if (!first) return
            try {
                sink.send(id, status, code, message, reply)
            } finally {
                // The background rule: the plugin answered, so it is done with the payload.
                if (wipePayloadOnAnswer) synchronized(lock) { wipePayloadLocked() }
            }
        } finally {
            // An ignored answer's array is wiped too: it was handed over all the same.
            if (sensitive) reply?.fill(0)
        }
    }

    /**
     * The plugin's thread, before [Plugin.onCall]: claims the call for it. False when the call
     * was abandoned already (cancelled or dropped): then [Plugin.onCall] must not run, and
     * [abandon] has wiped the payload. True marks [Plugin.onCall] running; pair it with
     * [onCallReturned].
     */
    internal fun beginOnCall(): Boolean = synchronized(lock) {
        if (cancelled) return false
        running = true
        true
    }

    /**
     * Any thread (the cancel hook, a refused hand-off, shutdown): marks the call answered and
     * cancelled without sending anything (Rust has already answered it, or dropped it). A
     * sensitive payload is zero-filled now, or, while [Plugin.onCall] runs, by [onCallReturned].
     * Later answers are ignored.
     */
    internal fun abandon() = synchronized(lock) {
        answered = true
        cancelled = true
        if (!running) wipePayloadLocked()
    }

    /**
     * The plugin's thread, as [Plugin.onCall] returns (after a true [beginOnCall]). Wipes a
     * sensitive payload by the main-thread rule (it goes once [Plugin.onCall] returns), or when the
     * call was abandoned while [Plugin.onCall] ran.
     */
    internal fun onCallReturned() = synchronized(lock) {
        running = false
        if (!wipePayloadOnAnswer || cancelled) wipePayloadLocked()
    }

    /**
     * The plugin's thread: runs [plugin]'s [Plugin.onCall] with this call, as the bridge does.
     * Not at all when the call was abandoned first (false); otherwise [Plugin.onCall] runs
     * (true), a throw from it answers the call with a plugin error of code
     * [PluginBridge.PLUGIN_THREW] and the exception's class name only (its message may hold
     * anything), and [onCallReturned] runs. Even an `Error` (`TODO()`, `assert`) is answered:
     * one plugin's bug must not take the app down; a `VirtualMachineError` is then rethrown.
     * The bridge and `PluginTesting.runOnCall` both run calls through here.
     */
    internal fun runOn(plugin: Plugin): Boolean {
        if (!beginOnCall()) return false
        try {
            plugin.onCall(this)
        } catch (e: Throwable) {
            error(PluginBridge.PLUGIN_THREW, e.javaClass.simpleName)
            if (e is VirtualMachineError) throw e
        } finally {
            onCallReturned()
        }
        return true
    }

    /**
     * Main thread, at shutdown, for a call that never started: runs [plugin]'s [Plugin.onUnrun] as
     * the bridge does. Not at all when the call was abandoned or started (false). No answer counts,
     * the payload is zero-filled whatever [sensitive] says, and a throw goes on to the caller.
     */
    internal fun runUnrunOn(plugin: Plugin): Boolean {
        val isUnrun = synchronized(lock) {
            val isFree = !cancelled && !running
            if (isFree) {
                answered = true
                running = true
            }
            isFree
        }
        if (!isUnrun) return false
        try {
            plugin.onUnrun(this)
        } finally {
            synchronized(lock) {
                running = false
                cancelled = true
                if (!wiped) {
                    wiped = true
                    payload.fill(0)
                }
            }
        }
        return true
    }

    /** Under [lock]: zero-fills a sensitive payload, once. */
    private fun wipePayloadLocked() {
        if (!sensitive || wiped) return
        wiped = true
        payload.fill(0)
    }

    /**
     * Channel, id and method, and the length of a plain call only: a payload is never printed,
     * and a sensitive call's length is not either (the Rust `Payload` prints the same way).
     */
    override fun toString(): String =
        if (sensitive) {
            "PluginCall(channel=$channel, id=$id, method=$method, sensitive)"
        } else {
            "PluginCall(channel=$channel, id=$id, method=$method, len=${payload.size})"
        }
}
