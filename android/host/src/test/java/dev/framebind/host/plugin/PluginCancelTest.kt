package dev.framebind.host.plugin

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A cancel before, during and after [Plugin.onCall], against the default pools. Main-thread
 * plugins run through a direct executor, as in [PluginBridgeTest]: a main-thread plugin's reply
 * means the pump has handled every earlier message in full.
 */
class PluginCancelTest {
    private val direct = Executor { it.run() }
    private val native = FakeNative()
    private val platform = FakePlatform()
    private var bridge: PluginBridge? = null

    /** Opened in [tearDown], so no plugin thread is left waiting on one after a failed test. */
    private val latches = mutableListOf<CountDownLatch>()

    @After
    fun tearDown() {
        for (latch in latches) while (latch.count > 0) latch.countDown()
        bridge?.shutdown()
    }

    private fun latch(): CountDownLatch = CountDownLatch(1).also { latches += it }

    private fun start(
        vararg plugins: Plugin,
        backgroundFor: ((Plugin) -> ExecutorService)? = null,
        afterGateShut: (() -> Unit)? = null,
    ): PluginBridge {
        val b = PluginBridge.start(
            plugins.toList(), direct, backgroundFor = backgroundFor, platform = platform,
            afterGateShut = afterGateShut,
        ) { native }
        assertNotNull(b)
        bridge = b
        return b!!
    }

    private fun nextReply(): Reply = native.replies.poll(5, TimeUnit.SECONDS) ?: error("no reply")
    private fun TestPlugin.next(): String =
        seen.poll(5, TimeUnit.SECONDS) ?: error("no hook on $channel")

    /**
     * A main-thread plugin that answers at once: its reply means the pump handled everything
     * before.
     */
    private fun marker() =
        TestPlugin("framebind.marker", native.log).apply { onCallDo = { it.reply() } }

    @Test
    fun aCancelForAnUnknownCallOnlyRunsOnCancel() {
        val p = TestPlugin("framebind.cancel", native.log, runsOnMain = false)
            .apply { onCallDo = { it.reply() } }
        start(p)
        assertEquals("attach", p.next())
        native.messages += cancel(77, "framebind.cancel")
        assertEquals("cancel=77", p.next())
        native.messages += call(1, "framebind.cancel", 0, ByteArray(0))
        assertEquals("the next reply is the following call's", 1L, nextReply().id)
        assertTrue("nothing else was replied", native.replies.isEmpty())
    }

    @Test(timeout = 30_000)
    fun callsQueuedAtShutdownNeverRun() {
        val stuck = latch()
        val p = TestPlugin("framebind.queue", native.log, runsOnMain = false)
        p.onCallDo = { c -> if (c.id == 1L) stuck.await(30, TimeUnit.SECONDS) }
        start(p, marker(), afterGateShut = { stuck.countDown() })
        native.messages += call(1, "framebind.queue", 0, byteArrayOf(1))
        assertEquals(1L, p.calls.poll(5, TimeUnit.SECONDS)!!.id)
        native.messages += call(2, "framebind.queue", 0, byteArrayOf(2))
        native.messages += call(3, "framebind.queue", 0, byteArrayOf(3))
        native.messages += call(4, "framebind.marker", 0, ByteArray(0))
        // Calls 2 and 3 are in the pool's queue behind call 1.
        assertEquals(4L, nextReply().id)
        bridge!!.shutdown()
        assertTrue("onCall ran for a queued call", p.calls.isEmpty())
        assertTrue("a queued call was replied", native.replies.isEmpty())
    }

    @Test
    fun aMainThreadPluginsCancelStillFollowsItsCall() {
        val p = TestPlugin("framebind.main", native.log)
        p.onCallDo = { native.log += "oncall:${it.id}" }
        start(p, marker())
        native.messages += call(5, "framebind.main", 0, ByteArray(0))
        native.messages += cancel(5, "framebind.main")
        native.messages += call(6, "framebind.marker", 0, ByteArray(0))
        assertEquals(6L, nextReply().id)
        val order = native.log.filter { it.startsWith("oncall:") || it.startsWith("cancel=") }
        assertEquals(listOf("oncall:5", "cancel=5:framebind.main"), order)
    }

    @Test
    fun isCancelledIsTrueWhenOnCancelRuns() {
        val seenInOnCancel = LinkedBlockingQueue<Boolean>()
        val keptByPlugin = AtomicReference<PluginCall>()
        val p = object : TestPlugin("framebind.kept", native.log, runsOnMain = false) {
            override fun onCancel(callId: Long) {
                seenInOnCancel += keptByPlugin.get().isCancelled
                super.onCancel(callId)
            }
        }
        // onCall keeps the call and returns without answering it.
        val isKept = CountDownLatch(1)
        p.onCallDo = {
            keptByPlugin.set(it)
            isKept.countDown()
        }
        start(p)
        native.messages += call(1, "framebind.kept", 0, ByteArray(0))
        val kept = p.calls.poll(5, TimeUnit.SECONDS)!!
        // `calls` gets the call before onCallDo runs.
        assertTrue(isKept.await(5, TimeUnit.SECONDS))
        assertFalse(kept.isCancelled)
        native.messages += cancel(1, "framebind.kept")
        assertEquals(true, seenInOnCancel.poll(5, TimeUnit.SECONDS))
    }

    @Test
    fun aCancelForAFinishedCallOnlyRunsOnCancel() {
        val p = TestPlugin("framebind.done", native.log, runsOnMain = false)
            .apply { onCallDo = { it.reply(byteArrayOf(1)) } }
        start(p)
        assertEquals("attach", p.next())
        native.messages += call(1, "framebind.done", 0, ByteArray(0))
        assertEquals(1L, nextReply().id)
        native.messages += cancel(1, "framebind.done")
        assertEquals("cancel=1", p.next())
        native.messages += call(2, "framebind.done", 0, ByteArray(0))
        assertEquals("no second reply for call 1", 2L, nextReply().id)
        assertFalse(p.calls.poll()!!.isCancelled)
    }

    @Test(timeout = 30_000)
    fun aCancelBeforeTheCallStartsSkipsOnCall() {
        val release = latch()
        val ran = LinkedBlockingQueue<Long>()
        val p = TestPlugin("framebind.queue", native.log, runsOnMain = false, sensitive = true)
        p.onCallDo = { c ->
            ran += c.id
            if (c.id == 1L) release.await(5, TimeUnit.SECONDS)
            c.reply()
        }
        start(p, marker())
        assertEquals("attach", p.next())
        native.messages += call(1, "framebind.queue", 0, byteArrayOf(1), sensitive = true)
        assertEquals(1L, p.calls.poll(5, TimeUnit.SECONDS)!!.id)
        native.messages += call(2, "framebind.queue", 0, byteArrayOf(2), sensitive = true)
        native.messages += call(9, "framebind.marker", 0, ByteArray(0))
        // Call 2 is in the pool's queue behind call 1.
        assertEquals(9L, nextReply().id)
        native.messages += cancel(2, "framebind.queue")
        // On plugin-control, while call 1 still holds the pool's one thread.
        assertEquals("cancel=2", p.next())
        assertEquals(1L, release.count)
        release.countDown()
        assertEquals(1L, nextReply().id)
        native.messages += call(3, "framebind.queue", 0, byteArrayOf(3), sensitive = true)
        assertEquals("nothing was replied for call 2", 3L, nextReply().id)
        assertEquals("onCall ran for call 2", listOf(1L, 3L), ran.toList())
    }

    @Test(timeout = 30_000)
    fun aCancelDuringOnCallKeepsThePayloadUntilOnCallReturns() {
        val secret = byteArrayOf(5, 6, 7, 8)
        val cancelled = latch()
        val copy = LinkedBlockingQueue<ByteArray>()
        val lateReply = byteArrayOf(4, 4)
        val p = object : TestPlugin(
            "framebind.secret", native.log, runsOnMain = false, sensitive = true,
        ) {
            override fun onCancel(callId: Long) {
                super.onCancel(callId)
                cancelled.countDown()
            }
        }
        p.onCallDo = { c ->
            if (c.id == 1L) {
                cancelled.await(5, TimeUnit.SECONDS)
                copy += c.payload.copyOf()
                // After the cancel: not sent, and wiped.
                c.reply(lateReply)
            } else {
                c.reply()
            }
        }
        start(p)
        native.messages += call(1, "framebind.secret", 0, secret.copyOf(), sensitive = true)
        val first = p.calls.poll(5, TimeUnit.SECONDS)!!
        native.messages += cancel(1, "framebind.secret")
        assertArrayEquals("wiped under the running onCall", secret, copy.poll(5, TimeUnit.SECONDS))
        // Call 2 runs on the pool's one thread: call 1's runCall, its finally included, is over.
        native.messages += call(2, "framebind.secret", 0, byteArrayOf(1), sensitive = true)
        assertEquals(2L, p.calls.poll(5, TimeUnit.SECONDS)!!.id)
        assertEquals("only call 2 was replied", 2L, nextReply().id)
        assertTrue(isZeroFilled(first.payload))
        assertEquals(1, first.payloadWipes)
        assertTrue("the late reply's array", isZeroFilled(lateReply))
        assertTrue(native.replies.isEmpty())
    }

    /**
     * Whatever thread delivers the cancel (`plugin-control` since 4b; a second thread of the
     * plugin's own pool, `concurrency = 2`, when this test was written), it never zero-fills the
     * payload under a running onCall.
     */
    @Test(timeout = 30_000)
    fun aCancelOnAnotherThreadNeverWipesAPayloadUnderARunningOnCall() {
        val secret = byteArrayOf(5, 6, 7, 8)
        val cancelled = latch()
        val heldCopy = LinkedBlockingQueue<ByteArray>()
        val cancelledSeen = LinkedBlockingQueue<Boolean>()
        val p = object : TestPlugin(
            "framebind.held", native.log, runsOnMain = false, sensitive = true, concurrency = 2,
        ) {
            override fun onCancel(callId: Long) {
                super.onCancel(callId)
                cancelled.countDown()
            }
        }
        p.onCallDo = { c ->
            cancelled.await(5, TimeUnit.SECONDS)
            // The cancel has run in full (abandon, then onCancel), and onCall still holds the call.
            cancelledSeen += c.isCancelled
            heldCopy += c.payload.copyOf()
        }
        start(p)
        native.messages += call(1, "framebind.held", 0, secret.copyOf(), sensitive = true)
        val c = p.calls.poll(5, TimeUnit.SECONDS)!!
        native.messages += cancel(1, "framebind.held")
        assertEquals(true, cancelledSeen.poll(5, TimeUnit.SECONDS))
        assertArrayEquals(
            "wiped under the running onCall",
            secret,
            heldCopy.poll(5, TimeUnit.SECONDS),
        )
        // Once onCall has returned, runCall's finally wipes it, once.
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (c.payloadWipes == 0) {
            assertTrue("never wiped after onCall returned", System.nanoTime() < deadline)
            Thread.yield()
        }
        assertTrue(isZeroFilled(c.payload))
        assertEquals(1, c.payloadWipes)
        assertTrue("a cancelled call was replied", native.replies.isEmpty())
    }
}
