package dev.framebind.host.plugin

import dev.framebind.host.plugin.QueueHarness.Companion.CHANNEL
import dev.framebind.host.plugin.QueueHarness.Companion.MARKER_ID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A background plugin's listen and unlisten on `plugin-control`: a Listen still queued, not
 * started, when its Unlisten arrives is dropped with it; nothing else is merged. Each test holds
 * `plugin-control` (or parks the listen task through the bridge's claim seams) to pin its case.
 */
class PluginListenMergeTest {
    private val h = QueueHarness()
    private val native get() = h.native

    @After
    fun tearDown() = h.tearDown()

    /** A background plugin on [CHANNEL] that records its hooks in `seen`. */
    private fun plugin() = TestPlugin(CHANNEL, native.log, runsOnMain = false)

    private fun TestPlugin.next(): String = seen.poll(5, TimeUnit.SECONDS) ?: error("no hook")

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

    /** Waits until `plugin-control` has run every task queued before this call. */
    private fun drainControl(host: PluginHost) {
        val done = CountDownLatch(1)
        host.schedule(0) { done.countDown() }
        assertTrue(done.await(5, TimeUnit.SECONDS))
    }

    /** Sends [message] and a marker; the marker's reply means the pump handled [message]. */
    private fun sendAndMark(message: ByteArray, markerId: Long) {
        native.messages += message
        h.sendThenMark(LongRange.EMPTY, markerId)
    }

    private fun queued(b: PluginBridge) = b.executors.control!!.queue.size

    @Test(timeout = 30_000)
    fun aListenStillQueuedIsDroppedWithItsUnlisten() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        val release = holdControl(p.host!!)
        sendAndMark(listen(CHANNEL), MARKER_ID)
        assertEquals(1, queued(b))
        sendAndMark(unlisten(CHANNEL), MARKER_ID + 1)
        assertEquals("the pair left the queue", 0, queued(b))
        release.countDown()
        drainControl(p.host!!)
        assertTrue("a hook of the merged pair ran: ${p.seen}", p.seen.isEmpty())
        p.host!!.emit(1, byteArrayOf(1))
        assertTrue("emitted while not listening", native.events.isEmpty())
    }

    @Test(timeout = 30_000)
    fun aListenThatStartedRunsBeforeItsUnlisten() {
        val entered = CountDownLatch(1)
        val release = h.latch()
        val p = object : TestPlugin(CHANNEL, native.log, runsOnMain = false) {
            override fun onListen() {
                super.onListen()
                entered.countDown()
                release.await(25, TimeUnit.SECONDS)
            }
        }
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        native.messages += listen(CHANNEL)
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        sendAndMark(unlisten(CHANNEL), MARKER_ID)
        assertEquals("the unlisten waits behind the running listen", 1, queued(b))
        release.countDown()
        assertEquals(listOf("listen", "unlisten"), listOf(p.next(), p.next()))
    }

    @Test(timeout = 30_000)
    fun anUnlistenThenAListenAreNeverMerged() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        native.messages += listen(CHANNEL)
        assertEquals("listen", p.next())
        val release = holdControl(p.host!!)
        sendAndMark(unlisten(CHANNEL), MARKER_ID)
        sendAndMark(listen(CHANNEL), MARKER_ID + 1)
        assertEquals(2, queued(b))
        release.countDown()
        assertEquals(listOf("unlisten", "listen"), listOf(p.next(), p.next()))
        p.host!!.emit(4, byteArrayOf(4))
        assertEquals(4, native.events.poll(5, TimeUnit.SECONDS)!!.event)
    }

    @Test(timeout = 60_000)
    fun aBurstWhileListeningStaysWithinTheBoundAndEndsInTheLastState() {
        assertEquals(2, MAX_QUEUED_LISTEN_HOOKS)
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        native.messages += listen(CHANNEL)
        assertEquals("listen", p.next())
        val release = holdControl(p.host!!)
        // Unlisten, listen, ... 200 messages: Rust's last message is a listen.
        for (i in 0 until 200) {
            sendAndMark(if (i % 2 == 0) unlisten(CHANNEL) else listen(CHANNEL), MARKER_ID + i)
            assertTrue("queued ${queued(b)} after $i", queued(b) <= MAX_QUEUED_LISTEN_HOOKS)
        }
        release.countDown()
        drainControl(p.host!!)
        // Balanced: the plugin sees one unlisten and one listen, and ends listening.
        assertEquals(listOf("unlisten", "listen"), p.seen.toList())
        p.host!!.emit(7, byteArrayOf(7))
        assertEquals(7, native.events.poll(5, TimeUnit.SECONDS)!!.event)
    }

    @Test(timeout = 60_000)
    fun aBurstWhileNotListeningReachesThePluginAsNothing() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        val release = holdControl(p.host!!)
        // Listen, unlisten, ... 200 messages: Rust's last message is an unlisten.
        for (i in 0 until 200) {
            sendAndMark(if (i % 2 == 0) listen(CHANNEL) else unlisten(CHANNEL), MARKER_ID + i)
            assertTrue("queued ${queued(b)} after $i", queued(b) <= MAX_QUEUED_LISTEN_HOOKS)
        }
        assertEquals(0, queued(b))
        release.countDown()
        drainControl(p.host!!)
        assertTrue("a hook ran: ${p.seen}", p.seen.isEmpty())
    }

    @Test(timeout = 30_000)
    fun aSecondListenInARowIsDroppedSoThePluginStaysBalanced() {
        val p = plugin()
        h.start(p, h.marker())
        assertEquals("attach", p.next())
        native.messages += listen(CHANNEL)
        assertEquals("listen", p.next())
        sendAndMark(listen(CHANNEL), MARKER_ID)
        sendAndMark(unlisten(CHANNEL), MARKER_ID + 1)
        drainControl(p.host!!)
        // One onListen, one onUnlisten: the duplicate Listen never reached the plugin.
        assertEquals(listOf("unlisten"), p.seen.toList())
    }

    @Test(timeout = 30_000)
    fun aDoubleListenBehindAHeldControlThreadStillMergesWithItsUnlisten() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        val release = holdControl(p.host!!)
        sendAndMark(listen(CHANNEL), MARKER_ID)
        sendAndMark(listen(CHANNEL), MARKER_ID + 1)
        assertEquals("the duplicate Listen was queued", 1, queued(b))
        sendAndMark(unlisten(CHANNEL), MARKER_ID + 2)
        assertEquals(0, queued(b))
        release.countDown()
        drainControl(p.host!!)
        assertTrue("a hook ran: ${p.seen}", p.seen.isEmpty())
    }

    @Test(timeout = 30_000)
    fun anUnlistenWithNoListenBeforeItIsDropped() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        val release = holdControl(p.host!!)
        sendAndMark(unlisten(CHANNEL), MARKER_ID)
        assertEquals(0, queued(b))
        release.countDown()
        drainControl(p.host!!)
        assertTrue("a hook ran: ${p.seen}", p.seen.isEmpty())
    }

    @Test(timeout = 60_000)
    fun aBurstWithDuplicatesStaysWithinTheBoundAndBalanced() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        native.messages += listen(CHANNEL)
        assertEquals("listen", p.next())
        val release = holdControl(p.host!!)
        // U, U, L, L, U, U, ... 200 messages, each sent twice in a row: the last is a Listen.
        for (i in 0 until 200) {
            val message = if ((i / 2) % 2 == 0) unlisten(CHANNEL) else listen(CHANNEL)
            sendAndMark(message, MARKER_ID + i)
            assertTrue("queued ${queued(b)} after $i", queued(b) <= MAX_QUEUED_LISTEN_HOOKS)
        }
        release.countDown()
        drainControl(p.host!!)
        assertEquals(listOf("unlisten", "listen"), p.seen.toList())
    }

    @Test(timeout = 30_000)
    fun aMainThreadPluginGetsEveryListenAndUnlisten() {
        // Main-thread hooks run on the main executor (direct here), never merged.
        val p = TestPlugin("framebind.main", native.log)
        h.start(p, h.marker())
        assertEquals("attach", p.next())
        native.messages += listen("framebind.main")
        native.messages += unlisten("framebind.main")
        native.messages += listen("framebind.main")
        native.messages += unlisten("framebind.main")
        h.sendThenMark(LongRange.EMPTY, MARKER_ID)
        assertEquals(listOf("listen", "unlisten", "listen", "unlisten"), p.seen.toList())
    }

    @Test(timeout = 30_000)
    fun aListenQueuedAtShutdownNeverRuns() {
        val p = plugin()
        var release: CountDownLatch? = null
        val b = h.start(p, h.marker(), afterGateShut = { release?.countDown() })
        assertEquals("attach", p.next())
        release = holdControl(p.host!!)
        sendAndMark(listen(CHANNEL), MARKER_ID)
        assertEquals(1, queued(b))
        b.shutdown()
        assertTrue("an executor outlived the bridge", b.executors.allTerminated())
        // The queued Listen ran after shut, saw it, and did nothing; only the detach followed.
        assertEquals(listOf("detach"), p.seen.toList())
    }

    @Test(timeout = 30_000)
    fun anUnlistenThatClaimsTheListenFirstDropsBoth() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        // The listen task has left the queue and stops just before its claim.
        val atClaim = CountDownLatch(1)
        val go = h.latch()
        b.beforeListenClaim = {
            atClaim.countDown()
            go.await(25, TimeUnit.SECONDS)
        }
        native.messages += listen(CHANNEL)
        assertTrue(atClaim.await(5, TimeUnit.SECONDS))
        // The pump claims it first: the unlisten is not queued.
        sendAndMark(unlisten(CHANNEL), MARKER_ID)
        assertEquals(0, queued(b))
        go.countDown()
        drainControl(p.host!!)
        assertTrue("a hook of the merged pair ran: ${p.seen}", p.seen.isEmpty())
    }

    @Test(timeout = 30_000)
    fun aListenThatClaimsFirstRunsAndItsUnlistenFollows() {
        val p = plugin()
        val b = h.start(p, h.marker())
        assertEquals("attach", p.next())
        // The listen task has claimed itself and stops just before onListen.
        val claimed = CountDownLatch(1)
        val go = h.latch()
        b.afterListenClaim = {
            claimed.countDown()
            go.await(25, TimeUnit.SECONDS)
        }
        native.messages += listen(CHANNEL)
        assertTrue(claimed.await(5, TimeUnit.SECONDS))
        sendAndMark(unlisten(CHANNEL), MARKER_ID)
        assertEquals("the unlisten is queued", 1, queued(b))
        go.countDown()
        assertEquals(listOf("listen", "unlisten"), listOf(p.next(), p.next()))
    }
}
