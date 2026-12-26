package dev.framebind.host

import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The clipboard's content-URI reader, through the seams the JVM can run (it has no `ClipData`):
 * how a paste ends from the read's future, the read task's end, and the `clip-reader` executor.
 * Nothing here loads the `Clipboard` object, which needs the main looper.
 */
class ClipboardReaderTest {
    private fun failed(cause: Throwable) =
        CompletableFuture<Clipboard.Paste>().apply { completeExceptionally(cause) }

    @Test
    fun aVirtualMachineErrorFromTheReadIsRethrown() {
        for (error in listOf(StackOverflowError(), OutOfMemoryError())) {
            val thrown = assertThrows(VirtualMachineError::class.java) {
                awaitPaste(failed(error), 1) { error("no timeout") }
            }
            assertSame(error, thrown)
        }
    }

    @Test
    fun anyOtherFailureOfTheReadRefusesThePaste() {
        for (cause in listOf(IllegalStateException(), AssertionError(), Exception())) {
            val paste = awaitPaste(failed(cause), 1) { error("no timeout") }
            assertSame(Clipboard.Paste.Refused, paste)
        }
    }

    @Test
    fun aReadThatEndsInTimeIsThePaste() {
        val text = Clipboard.Paste.Text("x")
        assertSame(text, awaitPaste(CompletableFuture.completedFuture(text), 1) {})
    }

    @Test
    fun aReadPastTheTimeoutIsCutOffAndRefused() {
        var cutOff = false
        val paste = awaitPaste(CompletableFuture(), 0) { cutOff = true }
        assertSame(Clipboard.Paste.Refused, paste)
        assertTrue(cutOff)
    }

    @Test
    fun aVirtualMachineErrorThatEndsTheReadAsItIsCutOffIsRethrown() {
        val error = OutOfMemoryError()
        val read = CompletableFuture<Clipboard.Paste>()
        val thrown = assertThrows(OutOfMemoryError::class.java) {
            // The read fails after the wait timed out and before the cut-off cancels it.
            awaitPaste(read, 0) { read.completeExceptionally(error) }
        }
        assertSame(error, thrown)
    }

    /** Runs [task] on a thread of its own; returns what reached that thread's handler. */
    private fun runOnThread(task: () -> Unit): Throwable? {
        val seen = LinkedBlockingQueue<Throwable>()
        val thread = Thread {
            try {
                task()
            } catch (e: VirtualMachineError) {
                // The future's copy: nobody reads it after a timeout.
            }
        }
        thread.setUncaughtExceptionHandler { _, e -> seen += e }
        thread.isDaemon = true
        thread.start()
        thread.join(TimeUnit.SECONDS.toMillis(5))
        assertFalse("the read task never ended", thread.isAlive)
        return seen.poll()
    }

    @Test
    fun aVirtualMachineErrorAfterTheUiThreadGaveUpReachesTheThreadsHandler() {
        val error = StackOverflowError()
        val reading = AtomicBoolean(true)
        val task = readTask(AtomicBoolean(false), reading) { throw error }
        assertSame(error, runOnThread { task.call() })
        assertFalse("the read is over", reading.get())
    }

    @Test
    fun aVirtualMachineErrorWhileTheUiThreadWaitsGoesToTheFutureAndTheThreadsHandler() {
        // Whether the UI thread still waits is not looked at: its timeout can cancel the future
        // after the catch and before the future takes the error, so the handler always hears.
        val error = StackOverflowError()
        fun task() = readTask(AtomicBoolean(false), AtomicBoolean(true)) { throw error }
        val seen = LinkedBlockingQueue<Throwable>()
        val current = Thread.currentThread()
        val before = current.uncaughtExceptionHandler
        current.setUncaughtExceptionHandler { _, e -> seen += e }
        try {
            val thrown = assertThrows(StackOverflowError::class.java) { task().call() }
            assertSame("the future gets it", error, thrown)
        } finally {
            current.uncaughtExceptionHandler = before
        }
        assertSame("the handler gets it", error, seen.poll())
        assertSame(error, runOnThread { task().call() })
    }

    @Test
    fun anInterruptedWaitCutsTheReadOffAndRefusesThePaste() {
        var cutOff = false
        Thread.currentThread().interrupt()
        val paste = try {
            awaitPaste(CompletableFuture(), 5) { cutOff = true }
        } finally {
            assertTrue("the interrupt is kept for the caller", Thread.interrupted())
        }
        assertSame(Clipboard.Paste.Refused, paste)
        assertTrue(cutOff)
    }

    @Test
    fun aReadTaskThatStartsAfterTheTimeoutReadsNothing() {
        val reading = AtomicBoolean(true)
        var read = false
        val task = readTask(AtomicBoolean(true), reading) {
            read = true
            Clipboard.Paste.Empty
        }
        assertSame(Clipboard.Paste.Refused, task.call())
        assertFalse(read)
        assertTrue("the timeout cleared it; a later paste may hold it now", reading.get())
    }

    @Test
    fun theReaderHasAtMostOneThreadThatEndsWhenIdle() {
        val reader = newClipReader()
        try {
            assertEquals(0, reader.corePoolSize)
            assertEquals(1, reader.maximumPoolSize)
            assertEquals(
                READER_KEEP_ALIVE_MS,
                reader.getKeepAliveTime(TimeUnit.MILLISECONDS),
            )
            assertEquals(MAX_QUEUED_READS, reader.queue.remainingCapacity())
            val thread = reader.submit<Thread> { Thread.currentThread() }
                .get(5, TimeUnit.SECONDS)
            assertNotNull(thread)
            assertEquals("clip-reader", thread.name)
            assertTrue(thread.isDaemon)
        } finally {
            reader.shutdownNow()
        }
    }
}
