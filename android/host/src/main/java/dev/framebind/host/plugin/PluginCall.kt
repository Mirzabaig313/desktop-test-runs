package dev.framebind.host.plugin

private val EMPTY = ByteArray(0)

/** Where a [PluginCall]'s first answer goes. */
internal fun interface ReplySink {
    /** [status] is one of [PluginBridge]'s `REPLY_*`. */
    fun send(id: Long, status: Int, code: Int, message: String?, payload: ByteArray?)
}

/**
 * One call from Rust. Answer it from any thread, in [Plugin.onCall] or later. Only the first answer
 * counts, and none does once the call is cancelled or the plugin detached.
 *
 * On a [sensitive] call the bridge overwrites [payload] with zeros after use. For a main-thread
 * plugin that is when [Plugin.onCall] returns. For a background one it is when the call is
 * answered, so finish reading first and never reply with [payload] itself. A cancelled call's
 * payload goes too, but never while [Plugin.onCall] runs. Copy what you need to keep. The array
 * given to [reply] is overwritten as well.
 */
class PluginCall internal constructor(
    val id: Long,
    val method: Int,
    val payload: ByteArray,
    /** The plugin's own [Plugin.sensitive]. */
    val sensitive: Boolean,
    private val channel: String,
    /** A background plugin's payload is wiped on the answer, a main-thread one's after onCall. */
    private val wipePayloadOnAnswer: Boolean,
    private val sink: ReplySink,
) {
    /**
     * Guards the fields below. A cancel and the start or end of [Plugin.onCall] come on different
     * threads, and the payload must be wiped exactly once.
     */
    private val lock = Any()

    private var answered = false

    /** Rust cancelled the call, or the bridge dropped it. */
    private var cancelled = false

    /** [Plugin.onCall] or [Plugin.onUnrun] runs with this call. */
    private var running = false

    private var wiped = false

    /**
     * True once Rust cancelled this call or the activity was destroyed, and before
     * [Plugin.onCancel] runs. See there how to use it.
     */
    val isCancelled: Boolean get() = synchronized(lock) { cancelled }

    /** For tests. */
    internal val payloadWipes: Int get() = synchronized(lock) { if (wiped) 1 else 0 }

    /** Answers with success and [payload]. */
    fun reply(payload: ByteArray = EMPTY) = answer(PluginBridge.REPLY_OK, 0, null, payload)

    /**
     * Answers with an error of the plugin: a [code] that it defines and a [message], of which Rust
     * keeps 256 characters. Put no secret in it.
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
                // A background plugin has read the payload once it answers.
                if (wipePayloadOnAnswer) synchronized(lock) { wipePayloadLocked() }
            }
        } finally {
            // The array of an ignored answer is wiped too.
            if (sensitive) reply?.fill(0)
        }
    }

    /**
     * Claims the call before [Plugin.onCall]. False when it was abandoned: [Plugin.onCall] must
     * then not run. Pair a true with [onCallReturned].
     */
    internal fun beginOnCall(): Boolean = synchronized(lock) {
        if (cancelled) return false
        running = true
        true
    }

    /**
     * Ends the call without an answer, since Rust has already answered or dropped it. While
     * [Plugin.onCall] runs, [onCallReturned] wipes the payload.
     */
    internal fun abandon() = synchronized(lock) {
        answered = true
        cancelled = true
        if (!running) wipePayloadLocked()
    }

    internal fun onCallReturned() = synchronized(lock) {
        running = false
        if (!wipePayloadOnAnswer || cancelled) wipePayloadLocked()
    }

    /**
     * Runs [plugin]'s [Plugin.onCall], unless the call was abandoned (false). What it throws
     * becomes a plugin error with only the class name, since the message may hold anything. That
     * includes an `Error` such as `TODO()`. A `VirtualMachineError` is rethrown after the answer.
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
     * At shutdown: runs [plugin]'s [Plugin.onUnrun], unless the call was abandoned or has started
     * (false). The payload is wiped whatever [sensitive] says. What it throws goes on to the
     * caller.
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

    /** Call with [lock] held. */
    private fun wipePayloadLocked() {
        if (!sensitive || wiped) return
        wiped = true
        payload.fill(0)
    }

    /** Never prints a payload, nor the length of a sensitive one. */
    override fun toString(): String =
        if (sensitive) {
            "PluginCall(channel=$channel, id=$id, method=$method, sensitive)"
        } else {
            "PluginCall(channel=$channel, id=$id, method=$method, len=${payload.size})"
        }
}
