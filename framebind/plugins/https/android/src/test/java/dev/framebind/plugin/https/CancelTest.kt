package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginHost
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Future
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The connect watchdog, a cancel from Rust and a detach: each ends the connection, and the call
 * is answered once (or not at all when Rust cancelled it). The watchdog's block and `onCancel`
 * run inside the fake's `connect()`, write and read, where the platform's calls block.
 */
class CancelTest {
    private val base = TestRequest(connectMs = 7_000)

    @Test
    fun theWatchdogAnswersCodeTwoAndDisconnects() {
        lateinit var harness: Harness
        var byWatchdog = 0
        harness = Harness(
            Script(
                onConnect = {
                    harness.host.runScheduled()
                    byWatchdog = harness.connection.disconnects
                },
            ),
        )
        assertEquals(errorOf(HttpsErrorCode.TIMEOUT), harness.run(base))
        assertEquals("the watchdog disconnects during connect", 1, byWatchdog)
        assertFalse(harness.connection.responseRead)
    }

    @Test
    fun theWatchdogIsArmedBeforeConnect() {
        lateinit var harness: Harness
        var delays: List<Long> = emptyList()
        harness = Harness(Script(onConnect = { delays = harness.host.scheduledDelays }))
        harness.run(base)
        assertEquals(listOf(7_000L), delays)
    }

    @Test
    fun aReturnedConnectCancelsTheWatchdog() {
        val harness = Harness(Script(body = "ok".toByteArray()))
        val answer = harness.run(base)
        assertEquals(replyOf(200, body = "ok".toByteArray()), answer)
        assertEquals(emptyList<Long>(), harness.host.scheduledDelays)
        assertEquals(0, harness.host.runScheduled())
        assertEquals(0, harness.connection.disconnects)
    }

    @Test
    fun aLateConnectAnswersCodeTwoOnce() {
        lateinit var harness: Harness
        val script = Script(
            connectsAfterDisconnect = true,
            onConnect = { harness.host.runScheduled() },
        )
        harness = Harness(script)
        assertEquals(errorOf(HttpsErrorCode.TIMEOUT), harness.run(base.posting("{}".toByteArray())))
        val c = harness.connection
        assertTrue("connect returned", c.isConnected)
        assertFalse("no body sent", c.outputOpened)
        assertFalse(c.responseRead)
        assertTrue(harness.allocated.isEmpty())
    }

    @Test
    fun aRefusedExecutorConnectsNothing() {
        val harness = Harness(scheduleLimit = 0)
        assertEquals(errorOf(HttpsErrorCode.IO), harness.run(base.posting("{}".toByteArray())))
        val c = harness.connection
        assertEquals(0, c.connects)
        assertEquals(1, c.disconnects)
        assertTrue(harness.payload.all { it == 0.toByte() })
    }

    @Test
    fun aShutDownHostConnectsNothing() {
        val opened = ArrayList<FakeHttpsConnection>()
        val connector = HttpsConnector(
            open = { url -> FakeHttpsConnection(url, Script()).also { opened += it } },
        )
        val plugin = HttpsPlugin(VECTOR_HOSTS, connector)
        // After shutdown the bridge's schedule hands back a future that is already cancelled.
        val host = object : PluginHost by TestPluginHost(sensitive = true) {
            override fun schedule(delayMs: Long, block: () -> Unit): Future<*> =
                FutureTask { block() }.apply { cancel(false) }
        }
        plugin.onAttach(host)
        assertEquals(errorOf(HttpsErrorCode.IO), answerOf(plugin, base.encode()))
        assertEquals(0, opened.single().connects)
        assertEquals(1, opened.single().disconnects)
    }

    @Test
    fun aCancelDuringOpenConnectsNothing() {
        lateinit var harness: Harness
        harness = Harness(Script(onOpen = { PluginTesting.cancelForTest(harness.call!!) }))
        assertNull(harness.run(base))
        val c = harness.connection
        assertEquals(0, c.connects)
        assertEquals(1, c.disconnects)
    }

    @Test
    fun aCancelDuringConfigureNeverConnects() {
        lateinit var harness: Harness
        harness = Harness(Script(onConfigure = { harness.cancel() }))
        assertNull(harness.run(base.posting("{\"a\":1}".toByteArray())))
        val c = harness.connection
        assertEquals("no DNS, TCP, TLS or request headers", 0, c.connects)
        assertFalse(c.outputOpened)
        assertEquals("the watchdog is cancelled", emptyList<Long>(), harness.host.scheduledDelays)
    }

    @Test
    fun aCancelDuringConnectDisconnects() {
        lateinit var harness: Harness
        var byCancel = 0
        harness = Harness(
            Script(
                onConnect = {
                    harness.cancel()
                    byCancel = harness.connection.disconnects
                },
            ),
        )
        assertNull(harness.run(base.posting("{}".toByteArray())))
        assertEquals("onCancel disconnects during connect", 1, byCancel)
        val c = harness.connection
        assertFalse(c.outputOpened)
        assertEquals("the watchdog is cancelled", emptyList<Long>(), harness.host.scheduledDelays)
    }

    @Test
    fun aCancelAfterConnectSendsNoBody() {
        lateinit var harness: Harness
        val script = Script(
            connectsAfterDisconnect = true,
            onConnect = { PluginTesting.cancelForTest(harness.call!!) },
        )
        harness = Harness(script)
        assertNull(harness.run(base.posting("{\"a\":1}".toByteArray())))
        val c = harness.connection
        assertTrue(c.isConnected)
        assertFalse(c.outputOpened)
        assertFalse(c.responseRead)
        assertEquals(1, c.disconnects)
    }

    @Test
    fun aCancelAfterTheBodyReadsNoResponse() {
        lateinit var harness: Harness
        harness = Harness(Script(onWrite = { PluginTesting.cancelForTest(harness.call!!) }))
        assertNull(harness.run(base.posting("{}".toByteArray())))
        val c = harness.connection
        assertTrue(c.output.closed)
        assertFalse(c.responseRead)
        assertEquals(1, c.disconnects)
    }

    @Test
    fun cancelMidReadDisconnectsAndIgnoresTheAnswer() {
        lateinit var harness: Harness
        var byCancel = 0
        val script = Script(
            body = ByteArray(50_000) { 7 },
            chunk = 1_000,
            onRead = {
                harness.cancel()
                byCancel = harness.connection.disconnects
            },
        )
        harness = Harness(script)
        assertNull(harness.run(base))
        assertEquals("onCancel disconnects mid-read", 1, byCancel)
        val c = harness.connection
        assertTrue(c.input.closed)
        assertTrue(harness.everyBufferIsZero())
    }

    @Test
    fun aCancelForAnotherCallChangesNothing() {
        lateinit var harness: Harness
        harness = Harness(
            Script(body = "ok".toByteArray(), onRead = { harness.plugin.onCancel(99) }),
        )
        val answer = harness.run(base)
        assertEquals(replyOf(200, body = "ok".toByteArray()), answer)
        assertEquals(0, harness.connection.disconnects)
    }

    @Test
    fun detachDisconnectsEveryConnection() {
        val inRead = CountDownLatch(2)
        val release = CountDownLatch(1)
        val script = Script(
            body = ByteArray(10),
            onRead = {
                inRead.countDown()
                release.await(HANG_GUARD_S, TimeUnit.SECONDS)
            },
        )
        val harness = Harness(script)
        val flights = (0..1).map { i -> harness.flight(base, id = 10L + i) }
        val threads = flights.map { flight -> Thread { flight.run() }.apply { start() } }
        assertTrue("both calls reached their read", inRead.await(HANG_GUARD_S, TimeUnit.SECONDS))
        harness.plugin.onDetach()
        assertEquals(listOf(1, 1), harness.opened.map { it.disconnects })
        release.countDown()
        for (t in threads) t.join(HANG_GUARD_S * 1_000)
        assertEquals(List(2) { errorOf(HttpsErrorCode.IO) }, flights.map { it.answer })
        assertTrue(harness.everyBufferIsZero())
    }

    @Test
    fun aThrowingDisconnectLeavesNoConnectionOpen() {
        val first = IllegalStateException("first")
        val second = IllegalStateException("second")
        val (thrown, disconnects) = detachWhileDisconnectsThrow(listOf(first, second))
        assertEquals("every connection is disconnected", listOf(1, 1), disconnects)
        assertSame("the first throw, after the loop", first, thrown)
        assertEquals(listOf<Throwable>(second), thrown?.suppressed?.toList())
    }

    @Test
    fun aFatalErrorIsRethrownAfterEveryDisconnect() {
        // Each connection in turn throws the error, as the map's order is not promised.
        for (errorFirst in listOf(true, false)) {
            val error = OutOfMemoryError("fake")
            val other = IllegalStateException("other")
            val throws = if (errorFirst) listOf(error, other) else listOf(other, error)
            val (thrown, disconnects) = detachWhileDisconnectsThrow(throws)
            assertEquals("error first: $errorFirst", listOf(1, 1), disconnects)
            assertSame("error first: $errorFirst", error, thrown)
        }
    }

    /**
     * Parks two calls in their read and detaches while each `disconnect()` throws the next of
     * [throws], in the order the connections are disconnected; what `onDetach` threw (null for
     * nothing) and each connection's disconnects, read before the calls end.
     */
    private fun detachWhileDisconnectsThrow(throws: List<Throwable>): Pair<Throwable?, List<Int>> {
        val inRead = CountDownLatch(2)
        val release = CountDownLatch(1)
        val left = ArrayDeque(throws)
        val script = Script(
            body = ByteArray(10),
            onRead = {
                inRead.countDown()
                release.await(HANG_GUARD_S, TimeUnit.SECONDS)
            },
            onDisconnect = { synchronized(left) { left.removeFirstOrNull() }?.let { throw it } },
        )
        val harness = Harness(script)
        val flights = (0..1).map { i -> harness.flight(base, id = 10L + i) }
        val threads = flights.map { flight -> Thread { flight.run() }.apply { start() } }
        try {
            assertTrue("both calls in their read", inRead.await(HANG_GUARD_S, TimeUnit.SECONDS))
            val thrown = try {
                harness.plugin.onDetach()
                null
            } catch (e: Throwable) {
                e
            }
            return thrown to harness.opened.map { it.disconnects }
        } finally {
            release.countDown()
            for (t in threads) t.join(HANG_GUARD_S * 1_000)
        }
    }
}
