package dev.framebind.host.plugin

import dev.framebind.host.plugin.QueueHarness.Companion.CHANNEL
import dev.framebind.host.plugin.QueueHarness.Companion.MARKER_ID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The byte budget on a background plugin's queue ([MAX_QUEUED_BYTES]): a call whose payload
 * does not fit is refused as a call past the count is, a lone call always gets in, and the
 * bytes counted go back to 0 once the queue empties, whichever way each call leaves it.
 */
class PluginQueueBytesTest {
    private val h = QueueHarness()
    private val native get() = h.native

    @After
    fun tearDown() = h.tearDown()

    private val mib = 1 shl 20

    /** The calls that fill the budget at 1 MiB each, after the running call 1. */
    private val fill = MAX_QUEUED_BYTES / (1 shl 20)

    @Test(timeout = 30_000)
    fun aBurstOfLargeCallsIsRefusedPastTheBudgetWhileEmptyCallsStillGetIn() {
        assertEquals(16L shl 20, MAX_QUEUED_BYTES)
        val release = h.latch()
        val entered = CountDownLatch(1)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 1, release, entered, order)
        val b = h.start(p, h.marker())
        native.messages += call(1, CHANNEL, 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        val lastQueued = 1L + fill
        h.sendThenMark(2L..lastQueued, MARKER_ID, size = mib)
        assertEquals(MAX_QUEUED_BYTES, b.executors.queuedBytes(p))
        h.assertRefused(lastQueued + 1, MARKER_ID + 1, payload = ByteArray(mib))
        assertEquals("a refusal holds no bytes", MAX_QUEUED_BYTES, b.executors.queuedBytes(p))
        // A zero-length payload counts no bytes: only the count bounds it.
        val empty = lastQueued + 2
        native.messages += call(empty, CHANNEL, 0, ByteArray(0))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 2)
        release.countDown()
        val ids = List(fill.toInt() + 2) { h.nextReply().id }
        assertEquals((1L..lastQueued).toList() + empty, ids)
        assertEquals("bytes left after the queue drained", 0L, b.executors.queuedBytes(p))
    }

    @Test(timeout = 30_000)
    fun aLoneCallLargerThanTheBudgetIsAdmittedOnAnEmptyQueue() {
        val big = MAX_QUEUED_BYTES.toInt() + 4 * mib
        val release = h.latch()
        val entered = CountDownLatch(1)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 1, release, entered, order, maxMessage = big)
        val b = h.start(p, h.marker())
        native.messages += call(1, CHANNEL, 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        // Nothing queued: admitted whatever its size.
        native.messages += call(2, CHANNEL, 0, ByteArray(big))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID)
        assertEquals(big.toLong(), b.executors.queuedBytes(p))
        // Over the budget now: even one byte is refused.
        h.assertRefused(3, MARKER_ID + 1, payload = byteArrayOf(1))
        release.countDown()
        assertEquals(listOf(1L, 2L), List(2) { h.nextReply().id })
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 2)
        assertEquals(0L, b.executors.queuedBytes(p))
    }

    @Test(timeout = 30_000)
    fun aZeroLengthCallGetsInWhileALoneCallOverTheBudgetWaits() {
        val big = MAX_QUEUED_BYTES.toInt() + 2 * mib
        val release = h.latch()
        val entered = CountDownLatch(1)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 1, release, entered, order, maxMessage = big)
        val b = h.start(p, h.marker())
        native.messages += call(1, CHANNEL, 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        native.messages += call(2, CHANNEL, 0, ByteArray(big))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID)
        assertEquals(big.toLong(), b.executors.queuedBytes(p))
        // Over the budget, yet a zero-length payload is bounded by the count alone.
        native.messages += call(3, CHANNEL, 0, ByteArray(0))
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 1)
        release.countDown()
        assertEquals(listOf(1L, 2L, 3L), List(3) { h.nextReply().id })
        assertEquals(0L, b.executors.queuedBytes(p))
    }

    @Test(timeout = 30_000)
    fun theBytesOfACancelledQueuedCallLeaveWithItsTask() {
        val release = h.latch()
        val entered = CountDownLatch(1)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 1, release, entered, order)
        val b = h.start(p, h.marker())
        native.messages += call(1, CHANNEL, 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        h.sendThenMark(2L..2L, MARKER_ID, size = 1_000)
        assertEquals(1_000L, b.executors.queuedBytes(p))
        native.messages += cancel(2, CHANNEL)
        assertEquals("attach", p.seen.poll(5, TimeUnit.SECONDS))
        assertEquals("cancel=2", p.seen.poll(5, TimeUnit.SECONDS))
        // The task still holds the array until it leaves the queue: counted till then.
        assertEquals("a cancel gave the bytes back early", 1_000L, b.executors.queuedBytes(p))
        release.countDown()
        assertEquals(1L, h.nextReply().id)
        // Call 3 runs after the cancelled task left the queue (one thread, arrival order).
        native.messages += call(3, CHANNEL, 0, ByteArray(0))
        assertEquals(3L, h.nextReply().id)
        assertEquals(0L, b.executors.queuedBytes(p))
        assertEquals("onCall ran for the cancelled call", listOf(1L, 3L), order.toList())
    }

    @Test(timeout = 30_000)
    fun theBytesOfCallsQueuedAtCloseGoBackAsTheyLeave() {
        val release = h.latch()
        val entered = CountDownLatch(1)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 1, release, entered, order)
        val b = h.start(p, h.marker(), afterGateShut = { release.countDown() })
        native.messages += call(1, CHANNEL, 0, ByteArray(0))
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        h.sendThenMark(2L..3L, MARKER_ID, size = 1_000)
        assertEquals(2_000L, b.executors.queuedBytes(p))
        b.shutdown()
        assertTrue(b.executors.allTerminated())
        assertEquals(0L, b.executors.queuedBytes(p))
        assertEquals("a queued call reached onCall after close", listOf(1L), order.toList())
    }

    @Test(timeout = 30_000)
    fun aPoolOfConcurrencyTwoCountsOnlyTheCallsWaiting() {
        val release = h.latch()
        val entered = CountDownLatch(2)
        val order = LinkedBlockingQueue<Long>()
        val p = h.blockingPlugin(blocking = 2, release, entered, order, concurrency = 2)
        val b = h.start(p, h.marker())
        native.messages += call(1, CHANNEL, 0, ByteArray(mib))
        native.messages += call(2, CHANNEL, 0, ByteArray(mib))
        assertTrue("two calls did not run at once", entered.await(5, TimeUnit.SECONDS))
        // The two running calls left the count as they started.
        h.sendThenMark(LongRange.EMPTY, MARKER_ID)
        assertEquals(0L, b.executors.queuedBytes(p))
        val lastQueued = 2L + fill
        h.sendThenMark(3L..lastQueued, MARKER_ID + 1, size = mib)
        h.assertRefused(lastQueued + 1, MARKER_ID + 2, payload = ByteArray(mib))
        release.countDown()
        val ids = List(fill.toInt() + 2) { h.nextReply().id }
        assertEquals((1L..lastQueued).toSet(), ids.toSet())
        h.sendThenMark(LongRange.EMPTY, MARKER_ID + 3)
        assertEquals(0L, b.executors.queuedBytes(p))
        assertEquals("a third thread was made", 2, b.executors.largestPoolSize(p))
    }
}
