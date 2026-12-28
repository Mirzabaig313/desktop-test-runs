package dev.framebind.host.plugin

import java.util.concurrent.AbstractExecutorService
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue

/**
 * A bridge on the fakes. Main-thread plugins run through a direct executor, as in
 * [PluginBridgeTest].
 */
internal class QueueHarness {
    val direct = Executor { it.run() }
    val native = FakeNative()
    val platform = FakePlatform()
    var bridge: PluginBridge? = null

    /** Opened in [tearDown], so that a failed test leaves no plugin thread waiting. */
    private val latches = mutableListOf<CountDownLatch>()

    fun tearDown() {
        for (latch in latches) while (latch.count > 0) latch.countDown()
        bridge?.shutdown()
    }

    fun latch(): CountDownLatch = CountDownLatch(1).also { latches += it }

    /** Blocks `plugin-control` until the returned latch is opened. */
    fun holdControl(host: PluginHost): CountDownLatch {
        val held = CountDownLatch(1)
        val release = latch()
        host.schedule(0) {
            held.countDown()
            release.await(25, TimeUnit.SECONDS)
        }
        assertTrue(held.await(5, TimeUnit.SECONDS))
        return release
    }

    fun start(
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

    fun nextReply(): Reply = native.replies.poll(5, TimeUnit.SECONDS) ?: error("no reply")

    /** Answers at once. Its reply means that the pump has handled everything before. */
    fun marker() = TestPlugin(MARKER, native.log).apply { onCallDo = { it.reply() } }

    /**
     * A background plugin whose calls with an id up to [blocking] wait for [release]. Each call
     * adds its id to [order] as it starts.
     */
    fun blockingPlugin(
        blocking: Long,
        release: CountDownLatch,
        entered: CountDownLatch,
        order: LinkedBlockingQueue<Long>,
        concurrency: Int = 1,
        sensitive: Boolean = false,
        maxMessage: Int = 1 shl 20,
    ) = TestPlugin(
        CHANNEL, native.log, runsOnMain = false, maxMessage = maxMessage, sensitive = sensitive,
        concurrency = concurrency,
    ).apply {
        onCallDo = { c ->
            order += c.id
            if (c.id <= blocking) {
                entered.countDown()
                // Longer than filling the queue takes on a slow machine. A timeout would empty the
                // queue before the refusal is checked.
                release.await(25, TimeUnit.SECONDS)
            }
            c.reply()
        }
    }

    /**
     * Sends the calls [ids] and then a marker, and waits for the marker's reply. [sensitive] is the
     * flag of the plugin on [CHANNEL].
     */
    fun sendThenMark(
        ids: LongRange,
        markerId: Long,
        size: Int = 1,
        sensitive: Boolean = false,
    ) {
        for (id in ids) {
            native.messages += call(id, CHANNEL, 0, ByteArray(size) { id.toByte() }, sensitive)
        }
        native.messages += call(markerId, MARKER, 0, ByteArray(0))
        assertEquals(markerId, nextReply().id)
    }

    /**
     * Sends call [id] past a limit and then a marker, and checks that the refusal comes first.
     * [sensitive] is the flag of the plugin on [CHANNEL].
     */
    fun assertRefused(
        id: Long,
        markerId: Long,
        payload: ByteArray = byteArrayOf(9),
        status: Int = PluginBridge.REPLY_BUSY,
        sensitive: Boolean = false,
    ) {
        native.messages += call(id, CHANNEL, 0, payload, sensitive)
        native.messages += call(markerId, MARKER, 0, ByteArray(0))
        val r = nextReply()
        assertEquals("the call past the bound was not answered before the marker", id, r.id)
        assertEquals(status, r.status)
        assertNull(r.payload)
        assertEquals(markerId, nextReply().id)
    }

    /** Records every task in [handed] before [pool] takes or refuses it. */
    class RecordingExecutor(
        private val pool: ThreadPoolExecutor,
        private val handed: LinkedBlockingQueue<Runnable>,
    ) : AbstractExecutorService() {
        override fun execute(command: Runnable) {
            handed += command
            pool.execute(command)
        }
        override fun shutdown() = pool.shutdown()
        override fun shutdownNow(): MutableList<Runnable> = pool.shutdownNow()
        override fun isShutdown() = pool.isShutdown
        override fun isTerminated() = pool.isTerminated
        override fun awaitTermination(timeout: Long, unit: TimeUnit) =
            pool.awaitTermination(timeout, unit)
    }

    companion object {
        const val CHANNEL = "framebind.bounded"
        const val MARKER = "framebind.marker"
        const val MARKER_ID = 1_000_000L
    }
}
