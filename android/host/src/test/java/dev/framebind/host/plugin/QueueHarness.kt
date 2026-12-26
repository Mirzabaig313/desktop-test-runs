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

/**
 * A bridge on the fakes for the queue-bound tests. Main-thread plugins run through a direct
 * executor, as in [PluginBridgeTest]: a main-thread plugin's reply means the pump has handled
 * every earlier message in full.
 */
internal class QueueHarness {
    val direct = Executor { it.run() }
    val native = FakeNative()
    val platform = FakePlatform()
    var bridge: PluginBridge? = null

    /** Opened in [tearDown], so no plugin thread is left waiting on one after a failed test. */
    private val latches = mutableListOf<CountDownLatch>()

    fun tearDown() {
        for (latch in latches) while (latch.count > 0) latch.countDown()
        bridge?.shutdown()
    }

    fun latch(): CountDownLatch = CountDownLatch(1).also { latches += it }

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

    /** A main-thread plugin that answers at once: its reply means the pump handled all before. */
    fun marker() = TestPlugin(MARKER, native.log).apply { onCallDo = { it.reply() } }

    /**
     * A background plugin on [CHANNEL] whose calls with an id up to [blocking] wait for
     * [release]; every call records its id in [order] as its onCall starts, then replies.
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
                // A hang guard only, longer than filling the queue can take on a slow machine:
                // a release by timeout would drain the queue before the refusal is checked.
                release.await(25, TimeUnit.SECONDS)
            }
            c.reply()
        }
    }

    /**
     * Sends calls [ids] to [CHANNEL], each with a payload of [size] bytes, then a marker call
     * [markerId]; waits for the marker's reply, so the pump has handed every call on.
     * [sensitive] is the flag of the plugin on [CHANNEL].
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
     * Sends call [id] past a bound, then a marker: the refusal comes first, from the pump, as
     * [status] with no payload: [PluginBridge.REPLY_BUSY] for a full queue, the default.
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

    /** Hands every task to [pool], recording it in [handed] first, refused or not. */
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
