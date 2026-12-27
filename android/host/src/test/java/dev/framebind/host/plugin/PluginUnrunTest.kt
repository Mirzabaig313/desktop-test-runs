package dev.framebind.host.plugin

import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** A call that waited as the host closed is handed to its plugin's `onUnrun`, once. */
class PluginUnrunTest {
    private val h = QueueHarness()
    private val native = h.native

    @After
    fun tearDown() = h.tearDown()

    /** One call handed over: its id and what its payload held then. */
    private class Unrun(val call: PluginCall, val payload: List<Byte>)

    private inner class Unrunner(
        channel: String = QueueHarness.CHANNEL,
        sensitive: Boolean = true,
        runsOnMain: Boolean = false,
        private val onUnrunDo: (PluginCall) -> Unit = {},
    ) : TestPlugin(channel, native.log, runsOnMain = runsOnMain, sensitive = sensitive) {
        val unrun = ArrayList<Unrun>()
        val threads = HashSet<Thread>()

        override fun onUnrun(call: PluginCall) {
            unrun += Unrun(call, call.payload.toList())
            threads += Thread.currentThread()
            native.log += "unrun=${call.id}:$channel"
            onUnrunDo(call)
        }
    }

    /**
     * Starts [plugin] and others, parks its first call and queues the calls 2 and 3 behind it. The
     * first call ends once the gate is shut.
     */
    private fun parked(plugin: Unrunner, vararg others: Plugin): PluginBridge {
        val release = h.latch()
        val entered = CountDownLatch(1)
        plugin.onCallDo = {
            entered.countDown()
            release.await(25, TimeUnit.SECONDS)
        }
        val all = arrayOf(plugin, *others, h.marker())
        val b = h.start(*all, afterGateShut = { release.countDown() })
        val channel = plugin.channel
        native.messages += call(1, channel, 0, byteArrayOf(9), plugin.sensitive)
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        native.messages += call(2, channel, 0, byteArrayOf(2), plugin.sensitive)
        native.messages += call(3, channel, 0, byteArrayOf(3, 3), plugin.sensitive)
        h.sendThenMark(LongRange.EMPTY, QueueHarness.MARKER_ID)
        return b
    }

    @Test(timeout = 30_000)
    fun queuedCallsAreHandedOverBeforeTheDetach() {
        val p = Unrunner()
        parked(p).shutdown()
        assertEquals(listOf(2L, 3L), p.unrun.map { it.call.id })
        assertEquals(listOf(listOf<Byte>(2), listOf<Byte>(3, 3)), p.unrun.map { it.payload })
        assertEquals(setOf(Thread.currentThread()), p.threads)
        val log = native.log.toList()
        val order = listOf("close", "unrun=2:framebind.bounded", "unrun=3:framebind.bounded",
            "detach:framebind.bounded")
        assertEquals(order, log.filter { it in order })
        assertEquals("onCall ran for the first alone", listOf(1L), p.calls.map { it.id })
    }

    @Test(timeout = 30_000)
    fun everyUnrunCallComesBeforeAnyDetach() {
        val p = Unrunner()
        val last = TestPlugin("framebind.last", native.log)
        parked(p, last).shutdown()
        val log = native.log.toList()
        val firstDetach = log.indexOfFirst { it.startsWith("detach:") }
        assertTrue(log.indexOf("unrun=3:framebind.bounded") in 0 until firstDetach)
    }

    @Test(timeout = 30_000)
    fun aCallBehindOneThatHangsIsHandedOver() {
        val p = Unrunner()
        val release = h.latch()
        val entered = CountDownLatch(1)
        p.onCallDo = {
            entered.countDown()
            release.await(25, TimeUnit.SECONDS)
        }
        val clock = { if (native.log.contains("wait-null")) TimeUnit.SECONDS.toNanos(60) else 0L }
        val b = PluginBridge.start(
            listOf(p, h.marker()), h.direct, backgroundFor = null, platform = h.platform,
            joinTimeoutMs = 60_000, nanoTime = clock,
        ) { native }!!
        h.bridge = b
        native.messages += call(1, p.channel, 0, byteArrayOf(9), sensitive = true)
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        h.sendThenMark(2L..2L, QueueHarness.MARKER_ID, sensitive = true)
        b.shutdown()
        assertEquals(listOf(2L), p.unrun.map { it.call.id })
        release.countDown()
    }

    @Test(timeout = 30_000)
    fun aMainThreadPluginsPostedCallIsHandedOver() {
        val posted = LinkedBlockingQueue<Runnable>()
        val p = Unrunner(runsOnMain = true)
        val b = PluginBridge.start(
            listOf(p), Executor { posted += it }, backgroundFor = null,
            platform = h.platform,
        ) { native }!!
        h.bridge = b
        native.messages += call(1, p.channel, 0, byteArrayOf(1), sensitive = true)
        // The call, then the delivery posted after it.
        val task = posted.poll(5, TimeUnit.SECONDS)!!
        posted.poll(5, TimeUnit.SECONDS)!!
        b.shutdown()
        assertEquals(listOf(1L), p.unrun.map { it.call.id })
        task.run()
        assertTrue("it never runs after", p.calls.isEmpty())
        assertEquals(1, p.unrun.size)
    }

    @Test(timeout = 30_000)
    fun noAnswerOfAnUnrunCallCounts() {
        val reply = byteArrayOf(5)
        val p = Unrunner(onUnrunDo = { it.reply(reply) })
        parked(p).shutdown()
        assertTrue(native.replies.isEmpty())
        assertTrue("its array is wiped", PluginTesting.isZeroFilled(reply))
    }

    @Test(timeout = 30_000)
    fun itsPayloadIsWipedWhateverItDoes() {
        for (sensitive in listOf(true, false)) {
            val payload = byteArrayOf(1, 2)
            val unrun = PluginCall(1, 0, payload, sensitive, "a.b", true) { _, _, _, _, _ -> }
            val p = Unrunner(onUnrunDo = { throw IllegalStateException("a text") })
            try {
                unrun.runUnrunOn(p)
                fail("the bridge ignores the throw, not the call")
            } catch (e: IllegalStateException) {
                assertTrue(PluginTesting.isZeroFilled(unrun.payload))
            }
            assertFalse("once", unrun.runUnrunOn(p))
        }
    }

    @Test(timeout = 30_000)
    fun aThrowStopsNothing() {
        val p = Unrunner(onUnrunDo = { throw IllegalStateException("no") })
        parked(p).shutdown()
        assertEquals(listOf(2L, 3L), p.unrun.map { it.call.id })
        assertTrue("detach:framebind.bounded" in native.log)
        assertTrue(p.unrun.all { PluginTesting.isZeroFilled(it.call.payload) })
        assertEquals(1, native.releases.get())
    }

    @Test(timeout = 30_000)
    fun aCancelledCallIsNotHandedOver() {
        val p = Unrunner()
        val b = parked(p)
        native.messages += cancel(2, p.channel)
        while (p.seen.poll(5, TimeUnit.SECONDS)!! != "cancel=2") Unit
        b.shutdown()
        assertEquals(listOf(3L), p.unrun.map { it.call.id })
    }

    @Test(timeout = 30_000)
    fun aCallThatRanIsNotHandedOver() {
        val p = Unrunner()
        p.onCallDo = { it.reply() }
        val b = h.start(p)
        native.messages += call(1, p.channel, 0, byteArrayOf(1), sensitive = true)
        assertEquals(1L, h.nextReply().id)
        b.shutdown()
        assertTrue(p.unrun.isEmpty())
    }

    @Test
    fun byDefaultTheCallIsDropped() {
        val payload = byteArrayOf(1)
        val p = TestPlugin("a.b", native.log)
        val call = PluginTesting.forTest(p, 1, 0, payload) { fail("answered") }
        assertTrue(PluginTesting.unrunForTest(p, call))
        assertArrayEquals(byteArrayOf(0), payload)
        assertTrue(p.calls.isEmpty())
    }

    /**
     * Holds the pump in a main-thread plugin's call, sends [messages] behind it, and shuts down:
     * Rust's queue still has them at the close.
     */
    private fun shutWithQueuedInRust(
        p: Unrunner,
        messages: List<ByteArray>,
        beforehand: () -> Unit = {},
    ) {
        val held = CountDownLatch(1)
        val release = h.latch()
        val gate = TestPlugin("framebind.gate", native.log).apply {
            onCallDo = {
                held.countDown()
                release.await(25, TimeUnit.SECONDS)
            }
        }
        val b = h.start(p, gate, afterGateShut = { release.countDown() })
        beforehand()
        native.messages += call(1, "framebind.gate", 0, ByteArray(0))
        assertTrue(held.await(5, TimeUnit.SECONDS))
        native.messages += messages
        b.shutdown()
    }

    @Test(timeout = 30_000)
    fun callsStillInRustsQueueAreHandedOver() {
        for (runsOnMain in listOf(false, true)) {
            h.tearDown()
            native.reopen()
            val p = Unrunner(runsOnMain = runsOnMain)
            val sent = (2L..4L).map { call(it, p.channel, 0, byteArrayOf(it.toByte()), true) }
            shutWithQueuedInRust(p, sent)
            assertEquals(listOf(2L, 3L, 4L), p.unrun.map { it.call.id })
            assertEquals(listOf(listOf<Byte>(2), listOf<Byte>(3), listOf<Byte>(4)),
                p.unrun.map { it.payload })
            assertTrue("onCall ran", p.calls.isEmpty())
            assertTrue("Rust's bytes are wiped", sent.all { PluginTesting.isZeroFilled(it) })
            assertTrue(native.replies.isEmpty())
        }
    }

    @Test(timeout = 30_000)
    fun aCancelBehindACallInRustsQueueCounts() {
        val p = Unrunner()
        val sent = listOf(call(2, p.channel, 0, byteArrayOf(2), true), cancel(2, p.channel),
            call(3, p.channel, 0, byteArrayOf(3), true))
        shutWithQueuedInRust(p, sent)
        assertEquals(listOf(3L), p.unrun.map { it.call.id })
        assertFalse("no hook runs once shut", p.seen.contains("cancel=2"))
    }

    @Test(timeout = 60_000)
    fun aFullPluginQueueRefusesNoneAtTheClose() {
        val p = Unrunner()
        val entered = CountDownLatch(1)
        val stuck = h.latch()
        p.onCallDo = {
            entered.countDown()
            stuck.await(25, TimeUnit.SECONDS)
        }
        // The plugin's thread hangs until the pump has taken everything.
        native.onWaitNull = { stuck.countDown() }
        // More calls than one queue holds, and more bytes.
        val sent = (2L..2_000L).map { call(it, p.channel, 0, ByteArray(20_000), true) }
        shutWithQueuedInRust(p, sent) {
            native.messages += call(9_999, p.channel, 0, byteArrayOf(1), true)
            assertTrue(entered.await(5, TimeUnit.SECONDS))
        }
        assertEquals((2L..2_000L).toList(), p.unrun.map { it.call.id })
    }

    @Test
    fun aReplyInOnUnrunReachesNobody() {
        val p = Unrunner(onUnrunDo = {
            it.reply(byteArrayOf(1))
            it.error(1, "no")
        })
        val answers = ArrayList<PluginAnswer>()
        val call = PluginTesting.forTest(p, 1, 0, byteArrayOf(1)) { answers += it }
        assertTrue(PluginTesting.unrunForTest(p, call))
        assertTrue(answers.isEmpty())
    }

    @Test(timeout = 60_000)
    fun aRefusedCallIsNotKept() {
        val p = Unrunner(sensitive = false)
        val entered = CountDownLatch(1)
        val stuck = h.latch()
        p.onCallDo = {
            entered.countDown()
            stuck.await(25, TimeUnit.SECONDS)
        }
        val b = h.start(p, h.marker())
        native.messages += call(1, p.channel, 0, byteArrayOf(1))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        val full = MAX_QUEUED_CALLS.toLong()
        h.sendThenMark(2..full + 1, QueueHarness.MARKER_ID)
        assertEquals(MAX_QUEUED_CALLS, b.waitingCalls(p))
        h.assertRefused(full + 2, QueueHarness.MARKER_ID + 1)
        assertEquals(MAX_QUEUED_CALLS, b.waitingCalls(p))
        stuck.countDown()
    }

    @Test(timeout = 30_000)
    fun aCallThatComesAfterTheShutdownIsEnded() {
        val p = Unrunner()
        val held = CountDownLatch(1)
        val release = h.latch()
        val gate = TestPlugin("framebind.gate", native.log).apply {
            onCallDo = {
                held.countDown()
                release.await(25, TimeUnit.SECONDS)
            }
        }
        // The budget is over as the shutdown begins, so it does not wait for the pump.
        var now = 0L
        val b = PluginBridge.start(
            listOf(p, gate), h.direct, backgroundFor = null, platform = h.platform,
            joinTimeoutMs = 1_000, nanoTime = { now.also { now += TimeUnit.SECONDS.toNanos(2) } },
        ) { native }!!
        h.bridge = b
        val ended = CountDownLatch(1)
        native.onWaitNull = { ended.countDown() }
        native.messages += call(1, "framebind.gate", 0, ByteArray(0))
        assertTrue(held.await(5, TimeUnit.SECONDS))
        val late = call(2, p.channel, 0, byteArrayOf(2), true)
        native.messages += late
        b.shutdown()
        release.countDown()
        assertTrue(ended.await(5, TimeUnit.SECONDS))
        assertTrue("nobody is there to take it", p.unrun.isEmpty())
        assertEquals("and nothing keeps it", 0, b.waitingCalls(p) + b.pendingCalls)
    }
}
