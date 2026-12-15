package dev.framebind.plugin.demo

import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Future
import java.util.concurrent.LinkedBlockingQueue
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The first user of `:host`'s test fixtures outside `:host`, written as a plugin author would.
 *
 * [DemoPlugin] runs on the main thread and posts to a main-looper `Handler` (see
 * `DemoPluginTest`); this is a small background, sensitive plugin instead: a method that answers
 * at once, one that waits for a deadline set with [PluginHost.schedule], and a cancel. The guide's
 * example (writing-a-plugin.md §8) is [theDeadlineAnswersOnlyWhenTheTestRunsIt], word for word.
 */
class PluginFixturesExampleTest {
    /** Method 1 doubles a u32; method 2 replies only when its scheduled deadline fires. */
    private class DoublerPlugin : Plugin {
        override val channel = "framebind.doubler"
        override val runsOnMain = false
        override val sensitive = true
        private lateinit var host: PluginHost
        private val deadlines = ConcurrentHashMap<Long, Future<*>>()

        override fun onAttach(host: PluginHost) {
            this.host = host
        }

        override fun onCall(call: PluginCall) {
            when (call.method) {
                1 -> {
                    val n = MessageReader(call.payload).run { u32().also { finish() } }
                    call.reply(MessageWriter().u32(n * 2).finish())
                }
                2 -> {
                    deadlines[call.id] = host.schedule(1_000) { call.error(1, "deadline") }
                    // Register first, then check: a cancel may already have run.
                    if (call.isCancelled) deadlines.remove(call.id)?.cancel(false)
                }
                else -> call.unknownMethod()
            }
        }

        override fun onCancel(callId: Long) {
            deadlines.remove(callId)?.cancel(false)
        }
    }

    private val answers = LinkedBlockingQueue<PluginAnswer>()

    @Test
    fun aCallIsAnsweredAndItsSensitivePayloadWiped() {
        val plugin = DoublerPlugin().apply { onAttach(TestPluginHost(sensitive = true)) }
        val payload = MessageWriter().u32(21).finish()
        val call = PluginTesting.forTest(plugin, 1, 1, payload) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        val reply = answers.single() as PluginAnswer.Reply
        assertEquals(42L, MessageReader(reply.payload).u32())
        assertArrayEquals(ByteArray(4), call.payload)
    }

    @Test
    fun theDeadlineAnswersOnlyWhenTheTestRunsIt() {
        val host = TestPluginHost(sensitive = true)
        val plugin = DoublerPlugin().apply { onAttach(host) }
        val call = PluginTesting.forTest(plugin, 2, 2, ByteArray(0)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertEquals(listOf(1_000L), host.scheduledDelays)
        assertTrue(answers.isEmpty())
        host.runScheduled()
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Error(1, "deadline")), answers.toList())
    }

    @Test
    fun aCancelDropsTheDeadline() {
        val host = TestPluginHost(sensitive = true)
        val plugin = DoublerPlugin().apply { onAttach(host) }
        val call = PluginTesting.forTest(plugin, 3, 2, ByteArray(0)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        PluginTesting.cancelForTest(call)
        plugin.onCancel(call.id)
        assertEquals(0, host.runScheduled())
        assertTrue(answers.isEmpty())
    }

    @Test
    fun anUnknownMethodIsSaidSo() {
        val plugin = DoublerPlugin().apply { onAttach(TestPluginHost()) }
        val call = PluginTesting.forTest(plugin, 4, 9, ByteArray(0)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.UnknownMethod), answers.toList())
    }
}
