package dev.framebind.host.plugin

import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** What is owed is tried again, after growing waits, each try on a thread of its own. */
class RemovalRetryTest {
    private val timer = TestRetryTimer()
    private val started = ArrayList<() -> Unit>()
    private var isOwed = true
    private var noted = 1L
    private var tries = 0
    private var onTry: () -> Unit = {}

    private fun retry(start: (() -> Unit) -> Unit) = RemovalRetry(
        "a-test-removal", { isOwed }, { noted }, { tries++; onTry() }, timer, start,
    )

    @Test
    fun theWaitsDoubleUpToAMinute() {
        val retry = retry { it() }
        onTry = { throw SecurityException("no") }
        retry.follow()
        val waits = ArrayList<Long>()
        repeat(8) {
            waits += timer.delays.single()
            timer.runDue()
        }
        assertEquals(listOf(1L, 2, 4, 8, 16, 32, 60, 60).map { it * 1_000 }, waits)
        assertEquals(8, tries)
        isOwed = false
        retry.follow()
        assertTrue("nothing waits when nothing is owed", timer.delays.isEmpty())
        isOwed = true
        retry.follow()
        assertEquals("the waits start anew", listOf(1_000L), timer.delays)
    }

    @Test
    fun oneThatHoldsEndsTheWaits() {
        onTry = { isOwed = false }
        val retry = retry { it() }
        retry.follow()
        retry.follow()
        assertEquals("one wait", 1, timer.delays.size)
        timer.runDue()
        assertEquals(1, tries)
        assertTrue(timer.delays.isEmpty())
    }

    @Test
    fun atMostFourTriesHang() {
        val retry = retry { started += it }
        retry.follow()
        repeat(7) { timer.runDue() }
        assertEquals(4, started.size)
        assertEquals("it goes on waiting", 1, timer.delays.size)
        started[0]()
        timer.runDue()
        assertEquals("one that ended makes room", 5, started.size)
    }

    @Test
    fun aThreadThatDoesNotStartMakesRoom() {
        var asked = 0
        val retry = retry {
            asked++
            throw IllegalStateException("no thread")
        }
        retry.follow()
        repeat(6) {
            try {
                timer.runDue()
            } catch (e: java.util.concurrent.ExecutionException) {
                assertTrue(e.cause is IllegalStateException)
            }
        }
        assertEquals(6, asked)
    }

    @Test(timeout = 30_000)
    fun theProcessesTimerRunsANamedThread() {
        val ran = CountDownLatch(1)
        var name = ""
        val retry = RemovalRetry("a-test-removal", { isOwed }, { noted }, {
            name = Thread.currentThread().name
            isOwed = false
            ran.countDown()
        })
        retry.follow()
        assertTrue(ran.await(25, TimeUnit.SECONDS))
        assertEquals("a-test-removal", name)
    }

    @Test
    fun aNewDebtStartsTheWaitsAnew() {
        val retry = retry { it() }
        retry.follow()
        repeat(4) { timer.runDue() }
        assertEquals(listOf(16_000L), timer.delays)
        retry.follow()
        assertEquals("the same debt waits on", listOf(16_000L), timer.delays)
        noted++
        retry.follow()
        assertEquals(listOf(1_000L), timer.delays)
        timer.runDue()
        assertEquals(listOf(2_000L), timer.delays)
    }

    @Test
    fun manyNewDebtsDoNotPutTheTryOff() {
        val delays = ArrayList<Long>()
        val counting = RetryTimer { delayMs, block ->
            delays += delayMs
            timer.schedule(delayMs, block)
        }
        val retry = RemovalRetry("a-test-removal", { isOwed }, { noted }, {}, counting) { it() }
        repeat(5) {
            noted++
            retry.follow()
        }
        assertEquals("the first wait goes on", listOf(1_000L), delays)
    }

    @Test
    fun aTryThatHoldsDropsTheWaitSetBeforeIt() {
        val retry = retry { started += it }
        onTry = { isOwed = false }
        retry.follow()
        timer.runDue()
        assertEquals(1, timer.delays.size)
        started.single()()
        assertTrue(timer.delays.isEmpty())
    }

    @Test(timeout = 30_000)
    fun anErrorAtTheStartOfATryIsNotLost() {
        val seen = LinkedBlockingQueue<Throwable>()
        val before = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { _, e -> seen += e }
        try {
            ProcessTimer.schedule(0) { throw OutOfMemoryError("no thread") }
            assertTrue(seen.poll(25, TimeUnit.SECONDS) is OutOfMemoryError)
        } finally {
            Thread.setDefaultUncaughtExceptionHandler(before)
        }
    }
}
