package dev.framebind.host.plugin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** [DelayedReply]: one answer, after its interval, and at once when nothing can be delayed. */
class DelayedReplyTest {
    private val answers = ArrayList<PluginAnswer>()

    private val plugin = object : Plugin {
        override val channel = "test.delayed"
        override val sensitive = false
        override fun onCall(call: PluginCall) = Unit
    }

    private fun replyThrough(host: TestPluginHost) {
        val call = PluginTesting.forTest(plugin, 1, 1, ByteArray(0)) { answers += it }
        DelayedReply.replyAfterInterval(call, host, 1_250, byteArrayOf(7))
    }

    @Test
    fun theReplyWaitsForTheInterval() {
        val host = TestPluginHost()
        replyThrough(host)
        assertTrue(answers.isEmpty())
        assertEquals(listOf(1_250L), host.scheduledDelays)
        host.runScheduled()
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Reply(byteArrayOf(7))), answers)
    }

    @Test
    fun aRefusedDelayStillAnswers() {
        // It throws nothing: on the gate's thread that would end the app.
        replyThrough(TestPluginHost(scheduleLimit = 0))
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Reply(byteArrayOf(7))), answers)
    }
}
