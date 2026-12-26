package dev.framebind.host.plugin

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import dev.framebind.host.plugin.QueueHarness.Companion.CHANNEL
import dev.framebind.host.plugin.QueueHarness.Companion.MARKER_ID
import dev.framebind.host.plugin.QueueHarness.RecordingExecutor
import java.util.concurrent.AbstractExecutorService
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The count bound on a background plugin's queue ([MAX_QUEUED_CALLS]): a call past it is
 * answered `REPLY_BUSY` on the pump thread, once, its payload wiped, and the calls already
 * queued still run. Also the refusal path's edges: after shutdown began, a later cancel, and an
 * exception that is not a refusal.
 */
class PluginQueueBoundTest {
    private val h = QueueHarness()
    private val native get() = h.native

    @After
    fun tearDown() = h.tearDown()

    @Test(timeout = 30_000)
    fun aFullQueueRefusesTheNextCallAndTheQueuedCallsStillRunInOrder() {
        val release = h.latch()
        val entered = CountDownLatch(1)
        val order = LinkedBlockingQueue<Long>()
        h.start(h.blockingPlugin(blocking = 1, release, entered, order), h.marker())
        native.messages += call(1, CHANNEL, 0, byteArrayOf(1))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        val lastQueued = 1L + MAX_QUEUED_CALLS
        h.sendThenMark(2L..lastQueued, MARKER_ID)
        val refused = lastQueued + 1
        h.assertRefused(refused, MARKER_ID + 1)
        release.countDown()
        val answered = List(MAX_QUEUED_CALLS + 1) { h.nextReply() }
        assertEquals((1L..lastQueued).toList(), answered.map { it.id })
        assertTrue(answered.all { it.status == PluginBridge.REPLY_OK })
        val ran = List(MAX_QUEUED_CALLS + 1) { order.poll(5, TimeUnit.SECONDS) }
        val inOrder = (1L..lastQueued).toList()
        assertEquals("onCall out of order, or run for the refused call", inOrder, ran)
        // Drained: a new call is taken again.
        native.messages += call(refused + 1, CHANNEL, 0, ByteArray(0))
        assertEquals(refused + 1, h.nextReply().id)
        assertEquals(refused + 1, order.poll(5, TimeUnit.SECONDS))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 2)
        assertTrue("a second answer for the refused call", native.replies.isEmpty())
    }

    @Test(timeout = 30_000)
    fun aRefusedSensitiveCallsPayloadIsZeroFilledAndALateAnswerIsIgnored() {
        val release = h.latch()
        val entered = CountDownLatch(1)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 1, release, entered, order, sensitive = true)
        // The default pool, wrapped only to see the task it refuses.
        val handed = LinkedBlockingQueue<Runnable>()
        h.start(p, h.marker(), backgroundFor = {
            RecordingExecutor(PluginExecutors.newPool(1), handed)
        })
        native.messages += call(1, CHANNEL, 0, byteArrayOf(1), sensitive = true)
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        val lastQueued = 1L + MAX_QUEUED_CALLS
        h.sendThenMark(2L..lastQueued, MARKER_ID, sensitive = true)
        val refused = lastQueued + 1
        h.assertRefused(
            refused, MARKER_ID + 1, payload = byteArrayOf(7, 7, 7), sensitive = true,
        )
        val call = handed.map { (it as CallTask).call }.single { it.id == refused }
        assertEquals(1, call.payloadWipes)
        assertTrue("the refused payload was not zero-filled", isZeroFilled(call.payload))
        assertEquals(3, call.payload.size)
        // Answered already: a reply from anywhere now sends nothing.
        call.reply(byteArrayOf(5))
        release.countDown()
        assertEquals((1L..lastQueued).toList(), List(MAX_QUEUED_CALLS + 1) { h.nextReply().id })
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 2)
        assertTrue("a second answer for the refused call", native.replies.isEmpty())
    }

    @Test(timeout = 30_000)
    fun aPoolOfConcurrencyTwoRefusesPastTwoRunningAndTheBound() {
        val release = h.latch()
        val entered = CountDownLatch(2)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 2, release, entered, order, concurrency = 2)
        val b = h.start(p, h.marker())
        native.messages += call(1, CHANNEL, 0, byteArrayOf(1))
        native.messages += call(2, CHANNEL, 0, byteArrayOf(2))
        assertTrue("two calls did not run at once", entered.await(5, TimeUnit.SECONDS))
        val lastQueued = 2L + MAX_QUEUED_CALLS
        h.sendThenMark(3L..lastQueued, MARKER_ID)
        val refused = lastQueued + 1
        h.assertRefused(refused, MARKER_ID + 1)
        release.countDown()
        val answered = List(MAX_QUEUED_CALLS + 2) { h.nextReply() }
        assertEquals((1L..lastQueued).toSet(), answered.map { it.id }.toSet())
        native.messages += call(refused + 1, CHANNEL, 0, ByteArray(0))
        assertEquals(refused + 1, h.nextReply().id)
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 2)
        assertTrue("a second answer for the refused call", native.replies.isEmpty())
        assertEquals("a third thread was made", 2, b.executors.largestPoolSize(p))
    }

    @Test
    fun everyPoolHoldsTheSameBoundAndRefusesPastIt() {
        assertEquals("the twin of Rust's MAX_QUEUED (framebind-host)", 1_024, MAX_QUEUED_CALLS)
        val one = TestPlugin("framebind.one", native.log, runsOnMain = false)
        val three = TestPlugin("framebind.three", native.log, runsOnMain = false, concurrency = 3)
        val executors = PluginExecutors(listOf(one, three), listOf(1, 3), h.direct, null)
        try {
            for (plugin in listOf(one, three)) {
                val pool = executors.forCalls(plugin) as ThreadPoolExecutor
                assertEquals(MAX_QUEUED_CALLS, pool.queue.remainingCapacity())
                assertTrue(pool.rejectedExecutionHandler is ThreadPoolExecutor.AbortPolicy)
            }
        } finally {
            executors.shutdownAll()
        }
    }

    @Test(timeout = 30_000)
    fun cancelsQueuedBehindABusyControlThreadAreNeverDropped() {
        val cancels = LinkedBlockingQueue<Long>()
        val p = object : TestPlugin(CHANNEL, native.log, runsOnMain = false) {
            override fun onCancel(callId: Long) {
                cancels += callId
            }
        }
        val b = h.start(p, h.marker())
        // The control thread is held, so every cancel waits in its queue.
        val held = CountDownLatch(1)
        val release = h.latch()
        p.host!!.schedule(0) {
            held.countDown()
            release.await(25, TimeUnit.SECONDS)
        }
        assertTrue(held.await(5, TimeUnit.SECONDS))
        // More cancels than a pool's bound plus Rust's queue: the control queue refuses none,
        // since a dropped cancel leaves its call running.
        val count = 2L * MAX_QUEUED_CALLS + 1
        for (id in 1L..count) native.messages += cancel(id, CHANNEL)
        h.sendThenMark(LongRange.EMPTY, MARKER_ID)
        // Checked while the thread is still held, so a release by the hang guard cannot pass.
        assertEquals("cancels queued", count.toInt(), b.executors.control!!.queue.size)
        release.countDown()
        val ran = List(count.toInt()) { cancels.poll(5, TimeUnit.SECONDS) }
        assertEquals((1L..count).toList(), ran)
    }

    @Test(timeout = 30_000)
    fun aCallRefusedAfterShutdownBeganIsWipedAndNotAnswered() {
        // A main-thread plugin holds the pump (direct executor) until the gate is shut.
        val pumpHeld = CountDownLatch(1)
        val pumpRelease = h.latch()
        val gate = TestPlugin("framebind.gate", native.log).apply {
            onCallDo = {
                pumpHeld.countDown()
                pumpRelease.await(25, TimeUnit.SECONDS)
            }
        }
        val p = TestPlugin(CHANNEL, native.log, runsOnMain = false, sensitive = true)
        val handed = LinkedBlockingQueue<Runnable>()
        val shutPool = PluginExecutors.newPool(1).apply { shutdown() }
        val b = h.start(
            gate, p, backgroundFor = { RecordingExecutor(shutPool, handed) },
            afterGateShut = { pumpRelease.countDown() },
        )
        native.messages += call(1, "framebind.gate", 0, ByteArray(0))
        assertTrue(pumpHeld.await(5, TimeUnit.SECONDS))
        native.messages += call(2, CHANNEL, 0, byteArrayOf(7, 7), sensitive = true)
        b.shutdown()
        val refused = handed.map { (it as CallTask).call }.single()
        assertEquals(2L, refused.id)
        assertEquals(1, refused.payloadWipes)
        assertTrue(isZeroFilled(refused.payload))
        assertTrue("an answer passed the shut gate", native.replies.isEmpty())
        assertTrue("onCall ran", p.calls.isEmpty())
        assertEquals(0L, b.executors.queuedBytes(p))
    }

    @Test(timeout = 30_000)
    fun aCancelAfterARefusalOnlyRunsOnCancel() {
        val p = TestPlugin(CHANNEL, native.log, runsOnMain = false)
        val shutPool = PluginExecutors.newPool(1).apply { shutdown() }
        h.start(p, h.marker(), backgroundFor = { shutPool })
        assertEquals("attach", p.seen.poll(5, TimeUnit.SECONDS))
        // A shut-down pool means the host is going: host gone, not busy.
        h.assertRefused(1, MARKER_ID, status = PluginBridge.REPLY_HOST_GONE)
        // The pump handled the refusal in full before it reads this cancel.
        native.messages += cancel(1, CHANNEL)
        assertEquals("cancel=1", p.seen.poll(5, TimeUnit.SECONDS))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 1)
        assertTrue("a second answer for the refused call", native.replies.isEmpty())
        assertTrue("onCall ran", p.calls.isEmpty())
    }

    /**
     * An executor that records each task, then throws [failure] without running it: a hand-off
     * that fails in a way other than a refusal.
     */
    private class ThrowingExecutor(
        private val failure: () -> Throwable,
        val handed: LinkedBlockingQueue<Runnable> = LinkedBlockingQueue(),
    ) : AbstractExecutorService() {
        @Volatile private var shut = false
        @Volatile var thrower: Thread? = null
        override fun execute(command: Runnable) {
            // The thread first, so a test that sees the task also sees who handed it on.
            thrower = Thread.currentThread()
            handed += command
            throw failure()
        }
        override fun shutdown() {
            shut = true
        }
        override fun shutdownNow(): MutableList<Runnable> {
            shut = true
            return mutableListOf()
        }
        override fun isShutdown() = shut
        override fun isTerminated() = shut
        override fun awaitTermination(timeout: Long, unit: TimeUnit) = true
    }

    @Test(timeout = 30_000)
    fun aHandOffThatThrowsBeforeTheTaskRanAnswersOnceAndGivesTheBytesBack() {
        val failing = ThrowingExecutor({ IllegalStateException("executor bug") })
        val p = TestPlugin(CHANNEL, native.log, runsOnMain = false, sensitive = true)
        val b = h.start(p, h.marker(), backgroundFor = { failing })
        // Answered once, before the marker, and the pump goes on.
        // Not a full queue: a hand-off that failed ends the call as host gone.
        h.assertRefused(
            1, MARKER_ID, payload = byteArrayOf(7, 7), status = PluginBridge.REPLY_HOST_GONE,
            sensitive = true,
        )
        val call = (failing.handed.single() as CallTask).call
        assertEquals(1, call.payloadWipes)
        assertTrue(isZeroFilled(call.payload))
        assertEquals("bytes held after a failed hand-off", 0L, b.executors.queuedBytes(p))
        call.reply(byteArrayOf(5))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 1)
        assertTrue("a second answer for the failed call", native.replies.isEmpty())
        assertTrue("onCall ran", p.calls.isEmpty())
    }

    @Test(timeout = 30_000)
    fun aVirtualMachineErrorFromTheHandOffIsAnsweredThenRethrown() {
        val failing = ThrowingExecutor({ OutOfMemoryError() })
        val p = TestPlugin(CHANNEL, native.log, runsOnMain = false)
        val b = h.start(p, backgroundFor = { failing })
        native.messages += call(1, CHANNEL, 0, byteArrayOf(7))
        val r = h.nextReply()
        assertEquals(1L, r.id)
        assertEquals(PluginBridge.REPLY_HOST_GONE, r.status)
        assertEquals(0L, b.executors.queuedBytes(p))
        // Rethrown: the error ends the pump thread (its uncaught-exception handler takes it).
        val pump = failing.thrower!!
        pump.join(5_000)
        assertTrue("the error was kept, not rethrown", !pump.isAlive)
    }

    @Test(timeout = 30_000)
    fun theSameErrorFromTheHandOffAndItsRefusalIsStillRethrown() {
        // One preallocated error, as a runtime may throw under nested exhaustion: the hand-off
        // and the refusal's answer throw the very same instance.
        val shared = OutOfMemoryError("shared")
        val failing = ThrowingExecutor({ shared })
        val p = TestPlugin(CHANNEL, native.log, runsOnMain = false)
        val b = h.start(p, backgroundFor = { failing })
        native.replyThrowable = shared
        native.messages += call(1, CHANNEL, 0, byteArrayOf(7))
        assertTrue(failing.handed.poll(5, TimeUnit.SECONDS) != null)
        val pump = failing.thrower!!
        // Self-suppression would throw IllegalArgumentException in its place, which the pump
        // swallows: the pump would then live on.
        pump.join(5_000)
        assertTrue("the error was replaced, not rethrown", !pump.isAlive)
        assertEquals(0L, b.executors.queuedBytes(p))
    }

    @Test(timeout = 30_000)
    fun anExceptionFromAnInlineHandOffIsNotTakenForARefusal() {
        // An executor that runs the call on the pump, as a test seam may: a failure inside it
        // is not the executor refusing the call, so the call is not answered "host gone".
        val inline = object : AbstractExecutorService() {
            @Volatile private var shut = false
            override fun execute(command: Runnable) = command.run()
            override fun shutdown() {
                shut = true
            }
            override fun shutdownNow(): MutableList<Runnable> {
                shut = true
                return mutableListOf()
            }
            override fun isShutdown() = shut
            override fun isTerminated() = shut
            override fun awaitTermination(timeout: Long, unit: TimeUnit) = true
        }
        val p = TestPlugin(CHANNEL, native.log, runsOnMain = false)
        // onCall throws; its plugin-error answer then fails inside the native reply.
        p.onCallDo = { throw IllegalStateException("plugin bug") }
        h.start(p, h.marker(), backgroundFor = { inline })
        native.replyThrowsOnce = true
        native.messages += call(1, CHANNEL, 0, ByteArray(0))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID)
        assertTrue("answered host gone", native.replies.isEmpty())
    }
}
