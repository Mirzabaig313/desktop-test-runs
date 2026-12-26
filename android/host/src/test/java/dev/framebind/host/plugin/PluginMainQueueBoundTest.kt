package dev.framebind.host.plugin

import java.util.concurrent.Executor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A main-thread plugin's posted calls have the same bounds as a background plugin's queue:
 * [MAX_QUEUED_CALLS] calls and [MAX_QUEUED_BYTES] of payload waiting for the main thread. A call
 * past either is answered [PluginBridge.REPLY_BUSY] by the pump and never posted; a call leaves
 * the count as its task starts. The main thread here is a queue the test runs by hand.
 */
class PluginMainQueueBoundTest {
    private val native = FakeNative()

    /** Everything posted to the main thread, run only by [runMain]. */
    private val posted = LinkedBlockingQueue<Runnable>()
    private val main = Executor { posted += it }
    private var bridge: PluginBridge? = null

    private val plugin = TestPlugin(CHANNEL, native.log).apply { onCallDo = { it.reply() } }

    @After
    fun tearDown() {
        runMain()
        bridge?.shutdown()
        runMain()
    }

    private fun start() {
        bridge = PluginBridge.start(listOf(plugin), main, null, FakePlatform()) { native }
    }

    /** Runs what waits for the main thread, on this thread, until nothing does. */
    private fun runMain() {
        while (true) (posted.poll() ?: return).run()
    }

    private fun nextReply(): Reply = native.replies.poll(5, TimeUnit.SECONDS) ?: error("no reply")

    private fun send(id: Long, size: Int) {
        native.messages += call(id, CHANNEL, 0, ByteArray(size))
    }

    @Test(timeout = 30_000)
    fun aCallPastTheCountIsAnsweredBusyAndTheRestRunWhenTheMainThreadDoes() {
        start()
        val last = MAX_QUEUED_CALLS.toLong()
        for (id in 1L..last) send(id, 0)
        send(last + 1, 0)
        val refused = nextReply()
        assertEquals("the call past the bound, before any posted call ran", last + 1, refused.id)
        assertEquals(PluginBridge.REPLY_BUSY, refused.status)
        assertNull(refused.payload)
        runMain()
        val answered = List(MAX_QUEUED_CALLS) { nextReply() }
        assertEquals((1L..last).toList(), answered.map { it.id })
        assertTrue(answered.all { it.status == PluginBridge.REPLY_OK })
        // The posted calls ran, so the count is back to 0.
        send(last + 2, 0)
        // The call reaches the main queue on the pump thread; the deadline is a hang guard.
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (native.replies.isEmpty()) {
            assertTrue("no reply", System.nanoTime() < deadline)
            runMain()
            Thread.yield()
        }
        assertEquals(PluginBridge.REPLY_OK, nextReply().status)
    }

    @Test(timeout = 30_000)
    fun aCallPastTheByteBudgetIsAnsweredBusyAndAnEmptyCallStillGetsIn() {
        start()
        val mib = 1 shl 20
        val fill = MAX_QUEUED_BYTES / mib
        for (id in 1L..fill) send(id, mib)
        send(fill + 1, 1)
        val refused = nextReply()
        assertEquals(fill + 1, refused.id)
        assertEquals(PluginBridge.REPLY_BUSY, refused.status)
        send(fill + 2, 0)
        send(fill + 3, 1)
        assertEquals("still over the budget", fill + 3, nextReply().id)
        runMain()
        val ids = List(fill.toInt() + 1) { nextReply().id }
        assertEquals((1L..fill).toList() + (fill + 2), ids)
    }

    private companion object {
        const val CHANNEL = "framebind.main"
    }
}
