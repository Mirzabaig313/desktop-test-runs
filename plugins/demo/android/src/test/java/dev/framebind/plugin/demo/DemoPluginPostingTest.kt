package dev.framebind.plugin.demo

import dev.framebind.host.plugin.EmittedEvent
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * [DemoPlugin]'s posted work (the slow reply, its cancel and the tick) on a manual queue in
 * place of the main looper: a posted block runs only when the test runs it, never on a clock.
 */
class DemoPluginPostingTest {
    private val queue = ManualQueue()
    private val host = TestPluginHost()
    private val plugin = DemoPlugin(queue).apply { onAttach(host) }
    private val answers = ArrayList<Pair<Long, PluginAnswer>>()

    /** Posted blocks with their delays, in the order posted; [remove] takes out its own. */
    private class ManualQueue : DemoPlugin.Posting {
        val waiting = ArrayList<Pair<Long, Runnable>>()

        override fun post(delayMs: Long, block: Runnable) {
            waiting += delayMs to block
        }

        override fun remove(block: Runnable) {
            waiting.removeAll { it.second === block }
        }

        fun delays(): List<Long> = waiting.map { it.first }

        /** Takes the oldest posted block out and runs it. */
        fun runOldest() = waiting.removeAt(0).second.run()
    }

    private fun call(id: Long, method: Int, payload: ByteArray) {
        val call = PluginTesting.forTest(plugin, id, method, payload) { answers += id to it }
        assertTrue(PluginTesting.runOnCall(plugin, call))
    }

    private fun slow(id: Long, millis: Long) =
        call(id, METHOD_SLOW, MessageWriter().u32(millis).finish())

    private fun assertTick(seconds: Long, event: EmittedEvent?) {
        checkNotNull(event) { "no tick" }
        assertEquals(EVENT_TICK, event.event)
        assertArrayEquals(MessageWriter().u64(seconds).finish(), event.payload)
    }

    @Test
    fun aSlowCallIsAnsweredOnlyWhenItsDelayedReplyRuns() {
        slow(1, 500)
        assertTrue("answered before its delay", answers.isEmpty())
        assertEquals(listOf(500L), queue.delays())
        queue.runOldest()
        assertEquals(listOf(1L to PluginAnswer.Reply(ByteArray(0))), answers)
        assertTrue(queue.waiting.isEmpty())
    }

    @Test
    fun aCancelRemovesOnlyItsOwnSlowReply() {
        slow(1, 500)
        slow(2, 700)
        plugin.onCancel(1)
        assertEquals(listOf(700L), queue.delays())
        queue.runOldest()
        assertEquals(listOf(2L to PluginAnswer.Reply(ByteArray(0))), answers)
        // A cancel after the answer finds nothing to remove.
        plugin.onCancel(2)
        assertTrue(queue.waiting.isEmpty())
    }

    @Test
    fun theTickCountsSecondsWhileListeningAndStopsOnUnlisten() {
        host.listen(plugin)
        assertEquals(listOf(1_000L), queue.delays())
        queue.runOldest()
        assertTick(1, host.events.poll())
        assertEquals("the tick posts itself again", listOf(1_000L), queue.delays())
        queue.runOldest()
        assertTick(2, host.events.poll())
        host.unlisten(plugin)
        assertTrue(queue.waiting.isEmpty())
    }

    @Test
    fun aNewListenCountsFromOneAgainWithOneTick() {
        host.listen(plugin)
        queue.runOldest()
        assertTick(1, host.events.poll())
        host.listen(plugin)
        assertEquals("two ticks posted", listOf(1_000L), queue.delays())
        queue.runOldest()
        assertTick(1, host.events.poll())
    }

    @Test
    fun detachRemovesTheSlowRepliesAndTheTick() {
        host.listen(plugin)
        slow(1, 500)
        plugin.onDetach()
        assertTrue(queue.waiting.isEmpty())
        assertTrue(answers.isEmpty())
    }

    /**
     * Device info past [DemoPlugin.onDetach]: the plugin has no host and says so. The answer
     * with the device's strings reads the host's activity, and [TestPluginHost] has none: it is
     * checked on a device.
     */
    @Test
    fun deviceInfoAfterDetachIsError1Detached() {
        plugin.onDetach()
        call(1, METHOD_DEVICE_INFO, ByteArray(0))
        assertEquals(listOf(1L to PluginAnswer.Error(1, "detached")), answers)
    }

    private companion object {
        const val METHOD_DEVICE_INFO = 1
        const val METHOD_SLOW = 3
        const val EVENT_TICK = 1
    }
}
