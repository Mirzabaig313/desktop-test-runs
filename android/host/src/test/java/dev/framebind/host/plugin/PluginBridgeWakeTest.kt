package dev.framebind.host.plugin

import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Rust sends the one-byte message `[4]` when a value waits for the UI thread. The pump must post
 * one delivery for it, though Kotlin has no branch for that kind.
 *
 * The main executor is direct, so a delivery runs on the pump thread before the next
 * [RustPluginQueue.wait]. Once the pump waits again, the counts are exact.
 */
class PluginBridgeWakeTest {
    private val direct = Executor { it.run() }
    private val native = WakeCountingNative()
    private val platform = FakePlatform()
    private var bridge: PluginBridge? = null
    private val background = Executors.newSingleThreadExecutor()

    @After
    fun tearDown() {
        bridge?.shutdown()
        background.shutdownNow()
    }

    private fun start(vararg plugins: Plugin): PluginBridge {
        val b = PluginBridge.start(plugins.toList(), direct, { background }, platform) { native }
        assertNotNull(b)
        bridge = b
        return b!!
    }

    /** Waits until the pump has entered [RustPluginQueue.wait] [times] more times. */
    private fun awaitWaits(times: Int = 1) {
        assertTrue(
            "the pump did not wait again",
            native.waits.tryAcquire(times, 5, TimeUnit.SECONDS),
        )
    }

    /** Queues [message] and waits until the pump has handled it. */
    private fun send(message: ByteArray) {
        native.messages += message
        awaitWaits()
    }

    private fun assertDeliveries(expected: Int) {
        assertEquals("deliveries the native side ran", expected, native.delivers.get())
        assertEquals("deliveries the platform saw", expected, platform.delivered.get())
    }

    @Test
    fun aWakePostsExactlyOneDelivery() {
        start()
        awaitWaits()
        assertDeliveries(0)
        send(byteArrayOf(WAKE))
        assertDeliveries(1)
    }

    @Test
    fun anUnknownKindPostsExactlyOneDeliveryToo() {
        start()
        awaitWaits()
        send(byteArrayOf(9))
        assertDeliveries(1)
    }

    @Test
    fun aWakeReachesNoPlugin() {
        val p = TestPlugin("framebind.wake", mutableListOf())
        start(p)
        awaitWaits()
        send(byteArrayOf(WAKE))
        assertEquals(listOf("attach"), p.seen.toList())
        assertTrue("no call", p.calls.isEmpty())
        assertTrue("no reply", native.replies.isEmpty())
    }

    @Test
    fun wakesInARowPostOneDeliveryEach() {
        start()
        awaitWaits()
        repeat(3) { native.messages += byteArrayOf(WAKE) }
        awaitWaits(3)
        assertDeliveries(3)
    }

    @Test
    fun aWakeBetweenTwoCallsLeavesThemAlone() {
        val p = TestPlugin("framebind.echo", mutableListOf())
        p.onCallDo = { c -> c.reply(byteArrayOf(c.id.toByte())) }
        start(p)
        awaitWaits()
        native.messages += call(1, "framebind.echo", 0, byteArrayOf(5))
        native.messages += byteArrayOf(WAKE)
        native.messages += call(2, "framebind.echo", 0, byteArrayOf(6))
        awaitWaits(3)
        assertEquals(listOf(1L, 2L), p.calls.map { it.id })
        assertEquals(listOf(1L, 2L), native.replies.map { it.id })
        assertArrayEquals(byteArrayOf(2), native.replies.last().payload)
        // One for each message and one for each reply that Rust took.
        assertDeliveries(5)
        assertEquals(listOf("attach"), p.seen.toList())
    }

    @Test
    fun aWakeAfterShutdownDoesNothing() {
        val b = start()
        awaitWaits()
        b.shutdown()
        native.messages += byteArrayOf(WAKE)
        assertEquals("the pump ended, so the handle was released", 1, native.releases.get())
        assertEquals("nobody took the wake", 1, native.messages.size)
        assertDeliveries(0)
    }

    private companion object {
        /** `KIND_WAKE` in Rust's `plugin_native`. */
        const val WAKE: Byte = 4
    }
}

/**
 * [waits] gets a permit each time the pump enters [wait]. An empty message stands for the close.
 */
internal class WakeCountingNative : RustPluginQueue {
    val waits = Semaphore(0)
    val messages = LinkedBlockingQueue<ByteArray>()
    val replies = LinkedBlockingQueue<Reply>()
    val delivers = AtomicInteger()
    val releases = AtomicInteger()
    @Volatile private var closed = false

    override fun wait(): ByteArray? {
        if (closed) return null
        waits.release()
        val m = messages.take()
        if (m.isEmpty()) {
            closed = true
            return null
        }
        return m
    }

    override fun reply(
        id: Long,
        status: Int,
        code: Int,
        message: String?,
        payload: ByteArray?,
    ): Boolean {
        replies += Reply(id, status, code, message, payload?.copyOf())
        return true
    }

    override fun event(channel: String, event: Int, payload: ByteArray): Boolean = false

    override fun deliver(): Boolean {
        delivers.incrementAndGet()
        return false
    }

    override fun close() {
        messages += ByteArray(0)
    }

    override fun release() {
        releases.incrementAndGet()
    }
}
