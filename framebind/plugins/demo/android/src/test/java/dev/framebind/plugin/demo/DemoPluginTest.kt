package dev.framebind.plugin.demo

import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.util.concurrent.LinkedBlockingQueue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * [DemoPlugin]'s calls that post nothing, through `:host`'s test fixtures, on the plugin as an
 * app makes it (on the main looper, which is never reached here). A slow call with a valid
 * duration (method 3), its cancel and the tick are in [DemoPluginPostingTest]. Device info
 * (method 1) with the device's strings reads the host's activity and its package manager, and
 * `TestPluginHost` has no activity: it is checked on a device.
 */
class DemoPluginTest {
    private val answers = LinkedBlockingQueue<PluginAnswer>()
    private val plugin = DemoPlugin().apply { onAttach(TestPluginHost()) }

    private fun callAndAnswers(method: Int, payload: ByteArray): List<PluginAnswer> {
        val call = PluginTesting.forTest(plugin, 1, method, payload) { answers += it }
        assertTrue(PluginTesting.runOnCall(plugin, call))
        return answers.toList()
    }

    @Test
    fun theChannelContractIsTheConstantsAndTheRustHalfs() {
        assertEquals("framebind.demo", DemoPlugin.CHANNEL)
        assertEquals(1 shl 20, DemoPlugin.MAX_MESSAGE_BYTES)
        assertEquals(false, DemoPlugin.SENSITIVE)
        assertEquals(DemoPlugin.CHANNEL, plugin.channel)
        assertEquals(DemoPlugin.MAX_MESSAGE_BYTES, plugin.maxMessage)
        assertEquals(DemoPlugin.SENSITIVE, plugin.sensitive)
    }

    @Test
    fun theFailureMethodIsPluginError7() {
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Error(7, "demo failure")),
            callAndAnswers(METHOD_FAIL, ByteArray(0)),
        )
    }

    @Test
    fun aSlowCallWithABadPayloadIsABadMessage() {
        assertEquals(
            listOf(PluginAnswer.BadMessage),
            callAndAnswers(METHOD_SLOW, byteArrayOf(1, 2)),
        )
    }

    @Test
    fun aSlowCallOverTenSecondsIsABadMessage() {
        val payload = MessageWriter().u32(10_001).finish()
        assertEquals(listOf(PluginAnswer.BadMessage), callAndAnswers(METHOD_SLOW, payload))
    }

    @Test
    fun anUnknownMethodIsSaidSo() {
        assertEquals(listOf(PluginAnswer.UnknownMethod), callAndAnswers(99, ByteArray(0)))
    }

    @Test
    fun aCancelOfAnUnknownIdIsIgnored() {
        plugin.onCancel(42)
        assertTrue(answers.isEmpty())
    }

    private companion object {
        const val METHOD_FAIL = 2
        const val METHOD_SLOW = 3
    }
}
