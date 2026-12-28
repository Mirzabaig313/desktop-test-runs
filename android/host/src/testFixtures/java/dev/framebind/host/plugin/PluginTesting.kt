package dev.framebind.host.plugin

import java.util.Collections
import java.util.WeakHashMap
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Builds and drives a [PluginCall] in a JVM test of a plugin, without the bridge or a device. Add
 * `testImplementation(testFixtures(project(":host")))` to the plugin module.
 *
 * The calls follow the bridge's rules: only the first answer counts, sensitive arrays are
 * overwritten with zeros, and a cancelled call sends nothing.
 */
object PluginTesting {
    /** Whether each call from [forTest] was answered. */
    private val answered = Collections.synchronizedMap(WeakHashMap<PluginCall, AtomicBoolean>())

    /**
     * A call as the bridge builds it for [plugin]. Its first answer reaches [onAnswer] on the
     * answering thread, a reply as a copy of its bytes.
     *
     * @throws IllegalArgumentException when [payload] is over [Plugin.maxMessage]. The bridge
     *     refuses such a call before [Plugin.onCall].
     */
    fun forTest(
        plugin: Plugin,
        id: Long,
        method: Int,
        payload: ByteArray,
        onAnswer: (PluginAnswer) -> Unit,
    ): PluginCall {
        val sensitive = plugin.sensitive
        val maxMessage = plugin.maxMessage
        if (payload.size > maxMessage) {
            if (sensitive) payload.fill(0)
            throw IllegalArgumentException(
                "a payload of ${payload.size} bytes is over the plugin's maxMessage " +
                    "($maxMessage): " +
                    "the bridge answers that call \"too large\" without running onCall",
            )
        }
        val done = AtomicBoolean(false)
        val sink = ReplySink { _, status, code, message, reply ->
            done.set(true)
            onAnswer(answerOf(status, code, message, reply, maxMessage))
        }
        val call = PluginCall(
            id, method, payload, sensitive, plugin.channel, !plugin.runsOnMain, sink,
        )
        answered[call] = done
        return call
    }

    /**
     * Runs [Plugin.onCall] with [call] on this thread, as the bridge does. False when the call was
     * cancelled first. What it throws is answered as a plugin error of code -1. To cancel while it
     * runs, call this from another thread.
     */
    fun runOnCall(plugin: Plugin, call: PluginCall): Boolean = call.runOn(plugin)

    /**
     * Runs [Plugin.onUnrun] with [call] on this thread, as the bridge does for a call that never
     * started. False when the call was cancelled first. What it throws is ignored. Call
     * [Plugin.onDetach] next.
     */
    fun unrunForTest(plugin: Plugin, call: PluginCall): Boolean =
        try {
            call.runUnrunOn(plugin)
        } catch (e: Throwable) {
            if (e is VirtualMachineError) throw e
            true
        }

    /**
     * Cancels [call] as the bridge does before [Plugin.onCancel]. An answered call stays as it is.
     * Any thread. Call the plugin's `onCancel(call.id)` next.
     */
    fun cancelForTest(call: PluginCall) {
        if (answered[call]?.get() == true) return
        call.abandon()
    }

    /**
     * Whether every byte is 0, to check that a sensitive array was overwritten. True for an empty
     * array.
     */
    fun isZeroFilled(bytes: ByteArray): Boolean = bytes.all { it == 0.toByte() }

    private fun answerOf(
        status: Int,
        code: Int,
        message: String?,
        reply: ByteArray?,
        maxMessage: Int,
    ): PluginAnswer =
        when (status) {
            PluginBridge.REPLY_OK ->
                if (reply != null && reply.size > maxMessage) {
                    PluginAnswer.TooLarge
                } else {
                    PluginAnswer.Reply(reply?.copyOf() ?: ByteArray(0))
                }
            PluginBridge.REPLY_PLUGIN_ERROR -> PluginAnswer.Error(code, message ?: "")
            PluginBridge.REPLY_UNKNOWN_METHOD -> PluginAnswer.UnknownMethod
            PluginBridge.REPLY_BAD_MESSAGE -> PluginAnswer.BadMessage
            // A PluginCall sends only the statuses above.
            else -> throw IllegalStateException("status $status")
        }
}
