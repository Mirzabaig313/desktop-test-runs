package dev.framebind.host.plugin

import java.util.concurrent.CountDownLatch
import java.util.concurrent.Future
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The cap on a plugin's waiting [PluginHost.schedule] blocks ([MAX_SCHEDULED_BLOCKS]): past it
 * `schedule` throws, and a block leaves the count once, as it starts, as its future is
 * cancelled, or at close, whichever comes first.
 */
class PluginScheduleCapTest {
    private val h = QueueHarness()

    @After
    fun tearDown() = h.tearDown()

    private fun background() = TestPlugin("framebind.timer", h.native.log, runsOnMain = false)

    /** Holds `plugin-control` in a block until the returned latch is opened. */
    private fun holdControl(host: PluginHost): CountDownLatch {
        val held = CountDownLatch(1)
        val release = h.latch()
        host.schedule(0) {
            held.countDown()
            release.await(25, TimeUnit.SECONDS)
        }
        assertTrue(held.await(5, TimeUnit.SECONDS))
        return release
    }

    @Test(timeout = 30_000)
    fun scheduleThrowsPastTheCapAndACancelFreesOneSlot() {
        assertEquals(1_024, MAX_SCHEDULED_BLOCKS)
        val p = background()
        val b = h.start(p)
        val host = p.host!!
        val futures = List(MAX_SCHEDULED_BLOCKS) { host.schedule(60_000) {} }
        assertEquals(MAX_SCHEDULED_BLOCKS, b.scheduledBlocks(p))
        try {
            host.schedule(60_000) {}
            fail("a block past the cap was taken")
        } catch (e: RejectedExecutionException) {
            assertEquals(TOO_MANY_BLOCKS, e.message)
        }
        assertTrue(futures[0].cancel(false))
        assertEquals(MAX_SCHEDULED_BLOCKS - 1, b.scheduledBlocks(p))
        assertFalse("a second cancel", futures[0].cancel(false))
        assertEquals(MAX_SCHEDULED_BLOCKS - 1, b.scheduledBlocks(p))
        host.schedule(60_000) {}
        assertEquals(MAX_SCHEDULED_BLOCKS, b.scheduledBlocks(p))
        b.shutdown()
        assertEquals("blocks dropped at close still counted", 0, b.scheduledBlocks(p))
    }

    @Test(timeout = 30_000)
    fun aBlockLeavesTheCountAsItStarts() {
        val p = background()
        val b = h.start(p)
        val host = p.host!!
        val release = holdControl(host)
        val seen = LinkedBlockingQueue<Int>()
        host.schedule(0) { seen += b.scheduledBlocks(p) }
        host.schedule(0) { seen += b.scheduledBlocks(p) }
        assertEquals(2, b.scheduledBlocks(p))
        release.countDown()
        assertEquals(listOf(1, 0), List(2) { seen.poll(5, TimeUnit.SECONDS) })
    }

    @Test(timeout = 30_000)
    fun aBlockCancelledBeforeItRunsLeavesTheCountOnce() {
        val p = background()
        val b = h.start(p)
        val host = p.host!!
        val release = holdControl(host)
        val ran = LinkedBlockingQueue<String>()
        val f = host.schedule(0) { ran += "cancelled" }
        assertEquals(1, b.scheduledBlocks(p))
        assertTrue(f.cancel(false))
        assertFalse(f.cancel(false))
        assertEquals(0, b.scheduledBlocks(p))
        host.schedule(0) { ran += "after" }
        release.countDown()
        assertEquals("after", ran.poll(5, TimeUnit.SECONDS))
        assertTrue("the cancelled block ran", ran.isEmpty())
        assertEquals(0, b.scheduledBlocks(p))
    }

    @Test(timeout = 30_000)
    fun aBlockThatCancelsItsOwnFutureWhileRunningLeavesTheCountOnce() {
        val p = background()
        val b = h.start(p)
        val host = p.host!!
        val release = holdControl(host)
        val own = AtomicReference<Future<*>>()
        val seen = LinkedBlockingQueue<String>()
        own.set(host.schedule(0) {
            // Running: the slot is given back already, and this cancel must not give it twice.
            val cancelled = own.get().cancel(false)
            seen += "cancelled=$cancelled count=${b.scheduledBlocks(p)}"
        })
        // A block that stays waiting: a second release of the first slot would take this one.
        host.schedule(60_000) {}
        assertEquals(2, b.scheduledBlocks(p))
        release.countDown()
        assertEquals("cancelled=true count=1", seen.poll(5, TimeUnit.SECONDS))
        assertEquals(1, b.scheduledBlocks(p))
    }

    @Test(timeout = 30_000)
    fun scheduleAfterCloseReturnsACancelledFutureAndTakesNoSlot() {
        val p = background()
        val b = h.start(p)
        val host = p.host!!
        b.shutdown()
        val late = host.schedule(0) {}
        assertTrue(late.isCancelled)
        assertEquals(0, b.scheduledBlocks(p))
        // Never a throw after close, even for more blocks than the cap.
        repeat(MAX_SCHEDULED_BLOCKS + 1) { assertTrue(host.schedule(0) {}.isCancelled) }
        assertEquals(0, b.scheduledBlocks(p))
    }

    @Test(timeout = 30_000)
    fun aMainThreadPluginsBlockFreesItsSlotAsItStarts() {
        val p = TestPlugin("framebind.main", h.native.log)
        val b = h.start(p)
        val seen = LinkedBlockingQueue<String>()
        p.host!!.schedule(0) { seen += "count=${b.scheduledBlocks(p)}" }
        assertEquals("count=0", seen.poll(5, TimeUnit.SECONDS))
        assertEquals(0, b.scheduledBlocks(p))
    }

    @Test(timeout = 30_000)
    fun aMainThreadPluginsBlocksAreCappedToo() {
        val p = TestPlugin("framebind.main", h.native.log)
        val b = h.start(p)
        repeat(MAX_SCHEDULED_BLOCKS) { p.host!!.schedule(60_000) {} }
        assertEquals(MAX_SCHEDULED_BLOCKS, b.scheduledBlocks(p))
        try {
            p.host!!.schedule(60_000) {}
            fail("a block past the cap was taken")
        } catch (e: RejectedExecutionException) {
            assertEquals(TOO_MANY_BLOCKS, e.message)
        }
    }
}
