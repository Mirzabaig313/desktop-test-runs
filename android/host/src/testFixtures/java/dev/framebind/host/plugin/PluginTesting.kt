package dev.framebind.host.plugin

import java.util.Collections
import java.util.WeakHashMap
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Tests only (`:host`'s test fixtures; never in the app): build and drive a [PluginCall] in a
 * JVM unit test of a plugin's Kotlin half, without the bridge or a device. Add
 * `testImplementation(testFixtures(project(":host")))` to the plugin module's build file.
 *
 * The calls are real [PluginCall]s, so they keep the bridge's rules: one answer counts, a
 * sensitive payload and reply are zero-filled when the bridge would zero-fill them, and a
 * cancelled call sends nothing. Like the bridge, nothing here logs.
 */
object PluginTesting {
    /**
     * Whether each call built by [forTest] has been answered, as the bridge's pending table
     * knows.
     */
    private val answered = Collections.synchronizedMap(WeakHashMap<PluginCall, AtomicBoolean>())

    /**
     * A call [id] for [method] with [payload], built as the bridge builds one for [plugin]: it
     * reads the plugin's [Plugin.runsOnMain], [Plugin.sensitive], [Plugin.maxMessage] and
     * [Plugin.channel], so the call cannot disagree with the plugin under test: the bridge
     * refuses a call whose sensitive flag differs, so there is none to build.
     *
     * The call's first answer reaches [onAnswer] on the answering thread, before the call
     * zero-fills anything: a reply's bytes arrive as a copy. Later answers are ignored. A reply
     * over [Plugin.maxMessage] arrives as [PluginAnswer.TooLarge], as Rust would see it.
     *
     * When the plugin is sensitive, the payload and every reply array are zero-filled
     * as the bridge does: for a background plugin the payload once the call is answered, for a
     * main-thread plugin once [Plugin.onCall] returns ([runOnCall]), and in both cases on a cancel
     * (never under a running [Plugin.onCall]).
     *
     * @throws IllegalArgumentException when [payload] is over [Plugin.maxMessage]: the bridge
     * answers such a call "too large" and never runs [Plugin.onCall], so there is no call to
     * test. A sensitive payload is zero-filled first, as the bridge does.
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
     * Runs [plugin]'s [Plugin.onCall] with [call] on this thread, as the bridge does: not at all
     * when the call was cancelled first (returns false); otherwise [Plugin.onCall] runs (returns
     * true), a throw from it answers the call with a plugin error of code -1 and the exception's
     * class name, and the call learns that [Plugin.onCall] has returned, which a cancel during
     * it and a main-thread call's wipe wait for. Call it from a thread of the test's own to let a
     * cancel arrive while [Plugin.onCall] runs.
     */
    fun runOnCall(plugin: Plugin, call: PluginCall): Boolean = call.runOn(plugin)

    /**
     * What the bridge does as it shuts down with [call] still waiting for a thread: runs
     * [plugin]'s [Plugin.onUnrun] on this thread and returns true, or false when the call was
     * cancelled first. No answer counts, the payload is zero-filled, and a throw is ignored, except
     * a [VirtualMachineError]. Then call [Plugin.onDetach] yourself.
     */
    fun unrunForTest(plugin: Plugin, call: PluginCall): Boolean =
        try {
            call.runUnrunOn(plugin)
        } catch (e: Throwable) {
            if (e is VirtualMachineError) throw e
            true
        }

    /**
     * What the bridge does when Rust cancels [call], before it runs [Plugin.onCancel]. If the
     * call has not been answered, it becomes [PluginCall.isCancelled], later answers are ignored,
     * and a sensitive payload is zero-filled now, or once [Plugin.onCall] returns if it is
     * running. If it has been answered, nothing changes: the bridge has forgotten the call, and
     * [PluginCall.isCancelled] stays false. Any thread. Then call the plugin's
     * `onCancel(call.id)` yourself, as the bridge would in both cases.
     */
    fun cancelForTest(call: PluginCall) {
        if (answered[call]?.get() == true) return
        call.abandon()
    }

    /**
     * Whether every byte of [bytes] is 0: what a test checks after a sensitive array is handed on
     * and zero-filled (guideline 73). An empty array counts as zero-filled.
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
            // A PluginCall sends only the four statuses above.
            else -> throw IllegalStateException("status $status")
        }
}
