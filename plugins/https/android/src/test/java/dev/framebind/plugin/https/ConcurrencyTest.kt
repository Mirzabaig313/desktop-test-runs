package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.net.URL
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Several calls at once, run as the bridge runs them: on a pool of the plugin's `concurrency`
 * threads, a call past them waiting in arrival order ([CallPool]). A call stalled in `connect()`
 * holds no other call while a thread is free; a cancel, a watchdog or a wipe of one call leaves
 * every other call's connection, arrays and answer alone; `onDetach` disconnects every running
 * call. The hooks of the fake connection park a call where the platform's calls block.
 */
class ConcurrencyTest {
    @Test
    fun bothFormsDefaultToTwoCallsAtOnce() {
        assertEquals(2, HttpsPlugin(VECTOR_HOSTS).concurrency)
        assertEquals(2, HttpsPlugin().concurrency)
    }

    @Test
    fun bothFormsTakeOneToEight() {
        assertEquals(2, HttpsPlugin.DEFAULT_CONCURRENCY)
        assertEquals(8, HttpsPlugin.MAX_CONCURRENCY)
        for (value in 1..8) {
            assertEquals(value, HttpsPlugin(VECTOR_HOSTS, value).concurrency)
            assertEquals(value, HttpsPlugin(value).concurrency)
        }
    }

    @Test
    fun aConcurrencyOutsideOneToEightIsRefused() {
        val messages = HashSet<String?>()
        for (value in listOf(0, -1, 9, Int.MIN_VALUE, Int.MAX_VALUE)) {
            val forms = listOf({ HttpsPlugin(VECTOR_HOSTS, value) }, { HttpsPlugin(value) })
            for (make in forms) {
                messages += assertThrows(IllegalArgumentException::class.java) { make() }.message
            }
        }
        assertEquals("one fixed message, naming no value", setOf(OUT_OF_BOUND), messages)
    }

    @Test
    fun theFormerConstructorsKeepTheirJvmSignatures() {
        val plugin = HttpsPlugin::class.java
        val set = Set::class.java
        // A Java caller of the forms that existed before the argument still compiles.
        assertEquals(2, plugin.getConstructor().newInstance().concurrency)
        assertEquals(2, plugin.getConstructor(set).newInstance(VECTOR_HOSTS).concurrency)
        assertEquals(3, plugin.getConstructor(Integer.TYPE).newInstance(3).concurrency)
        val both = plugin.getConstructor(set, Integer.TYPE)
        assertEquals(4, both.newInstance(VECTOR_HOSTS, 4).concurrency)
    }

    @Test
    fun aStalledConnectHoldsNoOtherCall() {
        val stalled = CountDownLatch(1)
        val release = CountDownLatch(1)
        val a = Script(body = A_BODY, onConnect = { park(stalled, release) })
        val harness = Harness(scriptOf = byPath("/a" to a, "/b" to Script(body = B_BODY)))
        CallPool(harness, release).use { pool ->
            val first = harness.flight(TestRequest(path = "/a"), id = 1)
            val second = harness.flight(TestRequest(path = "/b"), id = 2)
            pool.start(first)
            assertTrue("the first call stalls in connect", passes(stalled))
            pool.start(second)
            assertTrue("the second call answers meanwhile", second.awaitAnswer())
            assertEquals(replyOf(200, body = B_BODY), second.answer)
            assertNull("the first is still in connect", first.answer)
            release.countDown()
            assertTrue(first.awaitAnswer())
            assertEquals(replyOf(200, body = A_BODY), first.answer)
        }
    }

    /**
     * Shows the behaviour of the host's pool model at the plugin's concurrency, not the plugin's
     * own code: what stays true is that as many stalled lookups as the concurrency hold the next
     * call.
     */
    @Test
    fun concurrencyStallsHoldTheNextCall() {
        val stalling = Script(body = A_BODY)
        val plain = Script(body = B_BODY)
        val harness = Harness(scriptOf = byPath("/stall" to stalling, "/next" to plain))
        val n = harness.plugin.concurrency
        val inConnect = CountDownLatch(n)
        val release = CountDownLatch(1)
        stalling.onConnect = { park(inConnect, release) }
        CallPool(harness, release).use { pool ->
            val stalls = (1..n).map { harness.flight(TestRequest(path = "/stall"), it.toLong()) }
            stalls.forEach(pool::start)
            assertTrue("every thread stalls in connect", passes(inConnect))
            val next = harness.flight(TestRequest(path = "/next"), id = 100)
            pool.start(next)
            assertEquals("the next call waits for a thread", 1, pool.executor.queue.size)
            assertEquals("and has opened nothing", n, harness.opened.size)
            release.countDown()
            assertTrue(next.awaitAnswer())
            assertEquals(replyOf(200, body = B_BODY), next.answer)
            for (stall in stalls) assertTrue(stall.awaitAnswer())
        }
    }

    @Test
    fun aCancelLeavesTheOtherCallRunning() {
        val inRead = CountDownLatch(2)
        val release = CountDownLatch(1)
        val harness = Harness(
            scriptOf = byPath(
                "/a" to Script(body = A_BODY, onRead = { park(inRead, release) }),
                "/b" to Script(body = B_BODY, onRead = { park(inRead, release) }),
            ),
        )
        CallPool(harness, release).use { pool ->
            val a = harness.flight(TestRequest(path = "/a"), id = 1)
            val b = harness.flight(TestRequest(path = "/b"), id = 2)
            pool.start(a)
            pool.start(b)
            assertTrue("both calls reach their read", passes(inRead))
            a.cancel()
            assertEquals(1, harness.connectionTo("/a").disconnects)
            assertEquals("the other connection stays", 0, harness.connectionTo("/b").disconnects)
            release.countDown()
            assertTrue(a.awaitDone())
            assertTrue(b.awaitAnswer())
            assertNull("a cancelled call is not answered", a.answer)
            assertEquals(replyOf(200, body = B_BODY), b.answer)
            assertEquals("and is kept for reuse", 0, harness.connectionTo("/b").disconnects)
        }
    }

    @Test
    fun detachDisconnectsAStalledConnectAndARead() {
        val aInConnect = CountDownLatch(1)
        val bInRead = CountDownLatch(1)
        val release = CountDownLatch(1)
        val harness = Harness(
            scriptOf = byPath(
                "/a" to Script(body = A_BODY, onConnect = { park(aInConnect, release) }),
                "/b" to Script(body = B_BODY, onRead = { park(bInRead, release) }),
            ),
        )
        CallPool(harness, release).use { pool ->
            val a = harness.flight(TestRequest(path = "/a"), id = 1)
            val b = harness.flight(TestRequest(path = "/b"), id = 2)
            pool.start(a)
            assertTrue(passes(aInConnect))
            pool.start(b)
            assertTrue(passes(bInRead))
            harness.plugin.onDetach()
            assertEquals("the call in connect", 1, harness.connectionTo("/a").disconnects)
            assertEquals("the call in its read", 1, harness.connectionTo("/b").disconnects)
            release.countDown()
            assertTrue(a.awaitAnswer())
            assertTrue(b.awaitAnswer())
            assertEquals(errorOf(HttpsErrorCode.IO), a.answer)
            assertEquals(errorOf(HttpsErrorCode.IO), b.answer)
        }
    }

    @Test
    fun eachCallKeepsItsOwnWatchdog() {
        val aInConnect = CountDownLatch(1)
        val bInRead = CountDownLatch(1)
        val release = CountDownLatch(1)
        val harness = Harness(
            scriptOf = byPath(
                "/a" to Script(body = A_BODY, onConnect = { park(aInConnect, release) }),
                "/b" to Script(body = B_BODY, onRead = { park(bInRead, release) }),
            ),
        )
        CallPool(harness, release).use { pool ->
            val a = harness.flight(TestRequest(path = "/a", connectMs = 7_000), id = 1)
            val b = harness.flight(TestRequest(path = "/b", connectMs = 9_000), id = 2)
            pool.start(a)
            assertTrue(passes(aInConnect))
            pool.start(b)
            assertTrue(passes(bInRead))
            val waiting = harness.host.scheduledDelays
            assertEquals("b's watchdog ended at its connect", listOf(7_000L), waiting)
            assertEquals(1, harness.host.runScheduled())
            assertEquals("a's watchdog answers a", errorOf(HttpsErrorCode.TIMEOUT), a.answer)
            assertEquals(1, harness.connectionTo("/a").disconnects)
            assertEquals("and leaves b alone", 0, harness.connectionTo("/b").disconnects)
            assertNull(b.answer)
            release.countDown()
            assertTrue(b.awaitAnswer())
            assertEquals(replyOf(200, body = B_BODY), b.answer)
            assertTrue(a.awaitDone())
            assertEquals("answered once", errorOf(HttpsErrorCode.TIMEOUT), a.answer)
        }
    }

    @Test
    fun eachCallInFlightGetsItsOwnBodies() {
        val bothInRead = CountDownLatch(2)
        val met = AtomicInteger()
        val meet: () -> Unit = {
            bothInRead.countDown()
            if (bothInRead.await(PARK_GUARD_S, TimeUnit.SECONDS)) met.incrementAndGet()
        }
        val harness = Harness(
            scriptOf = byPath(
                "/a" to Script(201, mapOf("ETag" to "etag-a"), A_BODY, onRead = meet),
                "/b" to Script(202, mapOf("ETag" to "etag-b"), B_BODY, onRead = meet),
            ),
        )
        CallPool(harness, bothInRead).use { pool ->
            val a = harness.flight(posting("/a", "a"), id = 1)
            val b = harness.flight(posting("/b", "b"), id = 2)
            pool.start(a)
            pool.start(b)
            assertTrue("both calls answer, each reading at once", a.awaitAnswer())
            assertTrue(b.awaitAnswer())
            assertEquals("both calls were reading at once", 2, met.get())
            assertEquals(replyOf(201, listOf("etag-a"), A_BODY), a.answer)
            assertEquals(replyOf(202, listOf("etag-b"), B_BODY), b.answer)
            for (name in listOf("a", "b")) {
                val c = harness.connectionTo("/$name")
                assertArrayEquals("body-$name".toByteArray(), c.output.bytes.toByteArray())
                val auth = c.properties.filter { it.first == "Authorization" }
                assertEquals(listOf("Authorization" to "Bearer $name"), auth)
            }
        }
    }

    @Test
    fun aWipeLeavesAnotherCallsUnwrittenBody() {
        val bInWrite = CountDownLatch(1)
        val aDone = CountDownLatch(1)
        val harness = Harness(
            scriptOf = byPath(
                "/a" to Script(body = ByteArray(10) { 7 }),
                "/b" to Script(body = B_BODY, onWrite = { park(bInWrite, aDone) }),
            ),
        )
        CallPool(harness, aDone).use { pool ->
            val a = harness.flight(posting("/a", "a").copy(bodyCap = 8), id = 1)
            val b = harness.flight(posting("/b", "b"), id = 2)
            pool.start(b)
            assertTrue("b holds its body, unwritten", passes(bInWrite))
            pool.start(a)
            assertTrue(a.awaitDone())
            assertEquals(errorOf(HttpsErrorCode.TOO_LARGE), a.answer)
            assertTrue("a's payload", isZeroFilled(a.payload))
            assertTrue("a's body", harness.connectionTo("/a").output.arrays.all(::isZeroFilled))
            assertTrue("a's reply buffer", harness.everyBufferIsZero())
            aDone.countDown()
            assertTrue(b.awaitAnswer())
            // b keeps `ETag`, which its server does not send.
            assertEquals(replyOf(200, listOf(null), B_BODY), b.answer)
            assertArrayEquals(
                "body-b".toByteArray(),
                harness.connectionTo("/b").output.bytes.toByteArray(),
            )
        }
    }

    @Test
    fun aWipeLeavesAnotherCallsFullBuffer() {
        val bAtEnd = CountDownLatch(1)
        val aDone = CountDownLatch(1)
        val harness = Harness(
            scriptOf = byPath(
                "/a" to Script(body = ByteArray(10) { 7 }),
                "/b" to Script(body = B_BODY, onEnd = { park(bAtEnd, aDone) }),
            ),
        )
        CallPool(harness, aDone).use { pool ->
            val a = harness.flight(TestRequest(path = "/a", bodyCap = 4), id = 1)
            val b = harness.flight(TestRequest(path = "/b"), id = 2)
            pool.start(b)
            assertTrue("b's buffer holds its whole body", passes(bAtEnd))
            pool.start(a)
            assertTrue(a.awaitDone())
            assertEquals(errorOf(HttpsErrorCode.TOO_LARGE), a.answer)
            assertTrue("a's buffer", harness.connectionTo("/a").input.targets.all(::isZeroFilled))
            assertFalse("b's buffer", harness.connectionTo("/b").input.targets.all(::isZeroFilled))
            aDone.countDown()
            assertTrue(b.awaitAnswer())
            assertEquals(replyOf(200, body = B_BODY), b.answer)
            assertTrue(b.awaitDone())
            assertTrue(harness.everyBufferIsZero())
        }
    }

    @Test
    fun maximumSizeRepliesInFlightEachArriveWhole() {
        val n = affordableReplies()
        assertTrue("the test heap holds two of the largest replies", n >= 2)
        val inRead = CountDownLatch(n)
        val releases = List(n) { CountDownLatch(1) }
        val scripts = (0 until n).associate { i -> "/r$i" to largest(i, inRead, releases[i]) }
        val harness = Harness(concurrency = n, scriptOf = { scripts.getValue(it.path) })
        CallPool(harness, *releases.toTypedArray()).use { pool ->
            val flights = (0 until n).map { i ->
                val request = TestRequest(path = "/r$i", kept = KEPT_NAMES)
                harness.flight(request, i.toLong()) { isWholeLargest(it, i) }
            }
            flights.forEach(pool::start)
            assertTrue("every call holds its reply buffer at once", passes(inRead))
            val sizes = synchronized(harness.allocated) { harness.allocated.map { it.size } }
            assertEquals(List(n) { LARGEST_REPLY_BYTES }, sizes)
            // One at a time from here, so the test heap holds one copy of an answer at once.
            for (i in 0 until n) {
                releases[i].countDown()
                assertTrue(flights[i].awaitAnswer())
                assertEquals("reply $i arrives whole", true, flights[i].answer)
            }
            for (flight in flights) assertTrue(flight.awaitDone())
            assertTrue(harness.everyBufferIsZero())
        }
    }

    /**
     * Runs calls as the bridge's pool for [harness]'s plugin does: `concurrency` threads, made
     * as calls arrive, and a call past them waiting in arrival order. [close] opens every gate
     * of [gates] first, so a failed test leaves no thread parked.
     */
    private class CallPool(harness: Harness, private vararg val gates: CountDownLatch) :
        AutoCloseable {
        private val concurrency = harness.plugin.concurrency

        val executor = ThreadPoolExecutor(
            // Bounded as the bridge's queue is; no test queues more than one call.
            concurrency, concurrency, 0L, TimeUnit.MILLISECONDS,
            LinkedBlockingQueue(MAX_QUEUED_CALLS),
        ) { r -> Thread(r, "plugin-bg").apply { isDaemon = true } }

        fun start(flight: InFlight) = executor.execute { flight.run() }

        override fun close() {
            for (gate in gates) while (gate.count > 0) gate.countDown()
            executor.shutdown()
            executor.awaitTermination(HANG_GUARD_S, TimeUnit.SECONDS)
        }
    }

    private companion object {
        val A_BODY = "reply-a".toByteArray()
        val B_BODY = "reply-b".toByteArray()

        /** The most calls [CallPool] holds waiting. */
        const val MAX_QUEUED_CALLS = 8

        /** A parked hook's bound: three of the test's hang guards. */
        const val PARK_GUARD_S = 3 * HANG_GUARD_S

        /** The fixed message of a concurrency outside 1 to 8. */
        const val OUT_OF_BOUND = "the concurrency is not 1 to 8"

        /** The most response headers a request keeps, each named here. */
        val KEPT_NAMES = List(HttpsPlugin.MAX_KEPT_HEADERS) { "X-Kept-$it" }

        /**
         * The largest reply the plugin builds: a body of [HttpsPlugin.MAX_BODY_BYTES] and
         * [KEPT_NAMES] each with a value of [HttpsPlugin.MAX_KEPT_VALUE_BYTES], 8,245 bytes of
         * framing; under the channel's [HttpsPlugin.MAX_MESSAGE_BYTES].
         */
        const val LARGEST_REPLY_BYTES = 33_562_677

        /** Test heap kept free: an answer's copy, the copy before it, and the rest of the run. */
        const val HEAP_RESERVE_BYTES = 160L shl 20

        /** Test heap per reply buffer held at once: its array and room around it. */
        const val HEAP_PER_REPLY_BYTES = 40L shl 20

        /** How many largest replies the test heap holds at once, at most the bound. */
        fun affordableReplies(): Int {
            val spare = Runtime.getRuntime().maxMemory() - HEAP_RESERVE_BYTES
            return (spare / HEAP_PER_REPLY_BYTES).toInt().coerceAtMost(HttpsPlugin.MAX_CONCURRENCY)
        }

        /** Call [i]'s kept value of kept name [j]: 1,024 characters of its own. */
        fun keptValue(i: Int, j: Int): String =
            "${'a' + i}${'A' + j}".repeat(HttpsPlugin.MAX_KEPT_VALUE_BYTES / 2)

        fun fillOf(i: Int): Byte = (i + 1).toByte()

        /** The script of call [i]'s largest reply, which parks in its first read. */
        fun largest(i: Int, inRead: CountDownLatch, release: CountDownLatch) = Script(
            headers = KEPT_NAMES.withIndex().associate { (j, name) -> name to keptValue(i, j) },
            contentLength = HttpsPlugin.MAX_BODY_BYTES.toLong(),
            source = { FilledInput(HttpsPlugin.MAX_BODY_BYTES, fillOf(i)) },
            onRead = { park(inRead, release) },
        )

        /** Whether [answer] is call [i]'s largest reply, byte for byte; never throws. */
        fun isWholeLargest(answer: PluginAnswer, i: Int): Boolean {
            val bytes = (answer as? PluginAnswer.Reply)?.payload ?: return false
            val values = KEPT_NAMES.indices.map { j -> keptValue(i, j) }
            val head = expectedReply(200, values, ByteArray(0))
            val bodyStart = head.size
            if (bodyStart != LARGEST_REPLY_BYTES - HttpsPlugin.MAX_BODY_BYTES) return false
            if (bytes.size != LARGEST_REPLY_BYTES) return false
            // The head ends with the body's length, 0 here, written in place in the reply.
            val length = (0 until 4).sumOf { k ->
                (bytes[bodyStart - 4 + k].toInt() and 0xff) shl (8 * k)
            }
            if (length != HttpsPlugin.MAX_BODY_BYTES) return false
            if ((0 until bodyStart - 4).any { bytes[it] != head[it] }) return false
            val fill = fillOf(i)
            return (bodyStart until bytes.size).all { bytes[it] == fill }
        }

        /** Each URL path's own script. */
        fun byPath(vararg scripts: Pair<String, Script>): (URL) -> Script {
            val byPath = mapOf(*scripts)
            return { url -> byPath.getValue(url.path) }
        }

        /** A `POST` to [path] of `body-<name>` with the bearer `<name>`, keeping `ETag`. */
        fun posting(path: String, name: String) =
            TestRequest(
                path = path,
                headers = listOf("Authorization" to "Bearer $name"),
                kept = listOf("ETag"),
            ).posting("body-$name".toByteArray())

        /** Whether [latch] opened within the hang guard. */
        fun passes(latch: CountDownLatch): Boolean = latch.await(HANG_GUARD_S, TimeUnit.SECONDS)

        /**
         * A hook that says it has arrived, then waits for [release]: longer than the test waits
         * for anything, so a call that is not released never ends before the test's own wait.
         */
        fun park(arrived: CountDownLatch, release: CountDownLatch) {
            arrived.countDown()
            release.await(PARK_GUARD_S, TimeUnit.SECONDS)
        }
    }
}
