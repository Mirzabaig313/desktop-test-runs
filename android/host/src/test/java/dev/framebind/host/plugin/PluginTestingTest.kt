package dev.framebind.host.plugin

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * [PluginTesting] and [PluginAnswer], through their public names only, as a plugin module
 * outside `:host` sees them. Each test checks a call built by the fixture behaves as the bridge's
 * does where a plugin can tell. [TestPluginHost] has its own test, `TestPluginHostTest`.
 */
class PluginTestingTest {
    private val answers = LinkedBlockingQueue<PluginAnswer>()

    private fun secret() = byteArrayOf(9, 8, 7, 6)

    /** A plugin whose [onCall] runs [body]; background by default. */
    private class BodyPlugin(
        override val runsOnMain: Boolean = false,
        override val sensitive: Boolean = false,
        override val maxMessage: Int = 1 shl 20,
        private val body: (PluginCall) -> Unit,
    ) : Plugin {
        override val channel = "framebind.testing"
        val cancelled = LinkedBlockingQueue<Long>()
        override fun onCall(call: PluginCall) = body(call)
        override fun onCancel(callId: Long) {
            cancelled += callId
        }
    }

    @Test
    fun aReplyReachesOnAnswerAsACopyAndTheArrayIsWiped() {
        val reply = byteArrayOf(4, 5, 6)
        val plugin = BodyPlugin(sensitive = true) { it.reply(reply) }
        val call = PluginTesting.forTest(plugin, 1, 1, secret()) { answers += it }
        assertTrue(PluginTesting.runOnCall(plugin, call))
        val answer = answers.single() as PluginAnswer.Reply
        assertArrayEquals("onAnswer got the bytes", byteArrayOf(4, 5, 6), answer.payload)
        assertTrue("the plugin's reply array was not wiped", isZeroFilled(reply))
        assertTrue("the payload was not wiped on the answer", isZeroFilled(call.payload))
    }

    @Test
    fun aCallHasThePluginsOwnFlag() {
        for (sensitive in listOf(true, false)) {
            val plugin = BodyPlugin(sensitive = sensitive) { it.reply() }
            val call = PluginTesting.forTest(plugin, 1, 1, secret()) { answers += it }
            PluginTesting.runOnCall(plugin, call)
            assertEquals(sensitive, call.sensitive)
            assertEquals("wiped only when sensitive", sensitive, isZeroFilled(call.payload))
        }
    }

    @Test
    fun aPlainCallKeepsItsPayloadAndReply() {
        val reply = byteArrayOf(4, 5, 6)
        val plugin = BodyPlugin { it.reply(reply) }
        val call = PluginTesting.forTest(plugin, 1, 1, secret()) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertFalse(call.sensitive)
        assertArrayEquals(secret(), call.payload)
        assertArrayEquals(byteArrayOf(4, 5, 6), reply)
    }

    @Test
    fun onlyTheFirstAnswerCounts() {
        val late = byteArrayOf(1, 2)
        val plugin = BodyPlugin(sensitive = true) {
            it.reply()
            it.error(3, "late")
            it.reply(late)
        }
        val call = PluginTesting.forTest(plugin, 2, 1, ByteArray(0)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Reply(ByteArray(0))), answers.toList())
        assertTrue("an ignored reply's array was kept", isZeroFilled(late))
    }

    @Test
    fun aBadPayloadIsABadMessage() {
        val plugin = BodyPlugin { call ->
            try {
                MessageReader(call.payload).run { u32().also { finish() } }
                call.reply()
            } catch (e: DecodeException) {
                call.badMessage()
            }
        }
        val call = PluginTesting.forTest(plugin, 3, 1, byteArrayOf(1)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertEquals(listOf(PluginAnswer.BadMessage), answers.toList())
    }

    @Test
    fun aReplyOverTheLimitIsTooLargeAndItsArrayWiped() {
        val reply = ByteArray(9) { 5 }
        val plugin = BodyPlugin(sensitive = true, maxMessage = 8) { it.reply(reply) }
        val call = PluginTesting.forTest(plugin, 1, 1, secret()) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertEquals(listOf(PluginAnswer.TooLarge), answers.toList())
        assertTrue(isZeroFilled(reply))
        assertTrue(isZeroFilled(call.payload))
    }

    @Test
    fun aReplyAtTheLimitIsAReply() {
        val plugin = BodyPlugin(maxMessage = 8) { it.reply(ByteArray(8)) }
        val call = PluginTesting.forTest(plugin, 1, 1, ByteArray(0)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Reply(ByteArray(8))), answers.toList())
    }

    @Test
    fun aCallOverTheLimitIsNotBuiltAndItsSensitivePayloadIsWiped() {
        val plugin = BodyPlugin(sensitive = true, maxMessage = 3) { fail("onCall ran") }
        val payload = secret()
        try {
            PluginTesting.forTest(plugin, 1, 1, payload) { answers += it }
            fail("a call over maxMessage was built")
        } catch (e: IllegalArgumentException) {
            assertTrue(e.message!!, e.message!!.contains("maxMessage"))
        }
        assertTrue(isZeroFilled(payload))
    }

    @Test
    fun aMainThreadPluginsCallIsWipedWhenOnCallReturnsNotOnTheAnswer() {
        val during = LinkedBlockingQueue<ByteArray>()
        val plugin = BodyPlugin(runsOnMain = true, sensitive = true) { call ->
            call.reply()
            during += call.payload.copyOf()
        }
        val call = PluginTesting.forTest(plugin, 8, 1, secret()) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertArrayEquals(
            "a main-thread payload was wiped on the answer",
            secret(),
            during.single(),
        )
        assertTrue(isZeroFilled(call.payload))
    }

    @Test
    fun aThrowingOnCallIsAPluginErrorWithTheClassNameOnly() {
        val plugin = BodyPlugin { throw IllegalStateException("secret detail") }
        val call = PluginTesting.forTest(plugin, 9, 1, ByteArray(0)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Error(-1, "IllegalStateException")),
            answers.toList(),
        )
    }

    @Test
    fun aCancelledSlowCallSendsNothing() {
        val kept = LinkedBlockingQueue<PluginCall>()
        val plugin = BodyPlugin(sensitive = true) { kept += it }
        val call = PluginTesting.forTest(plugin, 4, 1, secret()) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        PluginTesting.cancelForTest(call)
        plugin.onCancel(call.id)
        assertTrue(call.isCancelled)
        assertTrue("the payload was kept after the cancel", isZeroFilled(call.payload))
        val late = byteArrayOf(1)
        kept.single().reply(late)
        assertTrue("a cancelled call answered", answers.isEmpty())
        assertTrue("a late reply's array was kept", isZeroFilled(late))
        assertEquals(listOf(4L), plugin.cancelled.toList())
    }

    @Test
    fun aCancelBeforeOnCallMeansOnCallNeverRuns() {
        val plugin =
            BodyPlugin(sensitive = true) { throw AssertionError("onCall ran after its cancel") }
        val call = PluginTesting.forTest(plugin, 5, 1, secret()) { answers += it }
        PluginTesting.cancelForTest(call)
        assertFalse(PluginTesting.runOnCall(plugin, call))
        assertTrue(call.isCancelled)
        assertTrue(isZeroFilled(call.payload))
        assertTrue(answers.isEmpty())
    }

    @Test
    fun aCancelDuringOnCallKeepsThePayloadUntilOnCallReturns() {
        val started = CountDownLatch(1)
        val cancelled = CountDownLatch(1)
        val seen = LinkedBlockingQueue<ByteArray>()
        val plugin = BodyPlugin(sensitive = true) { call ->
            started.countDown()
            assertTrue(cancelled.await(5, TimeUnit.SECONDS))
            // Still intact: the bridge never wipes under a running onCall.
            seen += call.payload.copyOf()
            if (!call.isCancelled) call.reply()
        }
        val call = PluginTesting.forTest(plugin, 6, 1, secret()) { answers += it }
        val runner = Thread { PluginTesting.runOnCall(plugin, call) }
        runner.start()
        assertTrue(started.await(5, TimeUnit.SECONDS))
        PluginTesting.cancelForTest(call)
        cancelled.countDown()
        runner.join(5_000)
        assertFalse(runner.isAlive)
        assertArrayEquals(secret(), seen.single())
        assertTrue("not wiped once onCall returned", isZeroFilled(call.payload))
        assertTrue(answers.isEmpty())
    }

    @Test
    fun aCancelAfterTheAnswerChangesNothing() {
        val plugin = BodyPlugin { it.error(7, "no") }
        val call = PluginTesting.forTest(plugin, 7, 1, ByteArray(0)) { answers += it }
        PluginTesting.runOnCall(plugin, call)
        PluginTesting.cancelForTest(call)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Error(7, "no")), answers.toList())
        // The bridge forgets an answered call, so its cancel finds nothing to mark.
        assertFalse("an answered call became isCancelled", call.isCancelled)
    }

    @Test
    fun repliesCompareByTheirBytes() {
        assertEquals(PluginAnswer.Reply(byteArrayOf(1, 2)), PluginAnswer.Reply(byteArrayOf(1, 2)))
        assertEquals(
            PluginAnswer.Reply(byteArrayOf(1, 2)).hashCode(),
            PluginAnswer.Reply(byteArrayOf(1, 2)).hashCode(),
        )
        assertNotEquals(
            PluginAnswer.Reply(byteArrayOf(1, 2)),
            PluginAnswer.Reply(byteArrayOf(1, 3)),
        )
    }

    @Test
    fun toStringShowsLengthsOnly() {
        val marker = 77.toByte()
        val text = PluginAnswer.Reply(byteArrayOf(marker, marker)).toString()
        assertFalse("bytes printed: $text", text.contains("77"))
        assertTrue("no length: $text", text.contains("len=2"))
    }

    @Test
    fun isZeroFilledOnlyForAllZeroBytes() {
        assertTrue(isZeroFilled(ByteArray(0)))
        assertTrue(isZeroFilled(ByteArray(3)))
        assertFalse(isZeroFilled(byteArrayOf(0, 0, 1)))
        assertFalse(isZeroFilled(byteArrayOf(-128, 0)))
    }
}
