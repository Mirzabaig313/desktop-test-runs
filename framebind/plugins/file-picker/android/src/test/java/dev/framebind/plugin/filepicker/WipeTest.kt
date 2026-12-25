package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every array that held the file's bytes, its name or its type is zero-filled once the pick is
 * done: the reply array the plugin hands on (zero-filled by the host once Rust copied it, the
 * channel being sensitive), each array a growth or the trim left behind, and every array of a
 * read that ended in a refusal, a failure or a cancel. The request payload is zero-filled too.
 * The name and the type are written straight into the reply array, so no other array holds them.
 */
class WipeTest {
    /** A small cap, so growth reaches it in a few steps. */
    private val cap = 64 * 1024

    private fun secret(size: Int) = ByteArray(size) { (it % 251 + 1).toByte() }

    /** Picks with [read] under [cap]; returns the harness once the read ended, and the answer. */
    private fun run(read: FakeRead): Pair<Harness, dev.framebind.host.plugin.PluginAnswer> {
        val h = Harness(FakeSource(FakeDocument(read = read)), cap)
        val pending = h.pick(listOf("text/plain"))
        h.picker().answer(Harness.RESULT_OK, Intent())
        h.awaitReadEnd()
        assertTrue("the payload", isZeroFilled(pending.call.payload))
        return h to pending.answer()
    }

    private fun assertWiped(case: String, h: Harness) {
        assertTrue("$case: something was allocated", h.allocated.isNotEmpty())
        for ((i, array) in h.allocated.withIndex()) {
            assertTrue("$case: array $i of ${h.allocated.size}", isZeroFilled(array))
        }
    }

    @Test
    fun everyArrayIsZeroFilled() {
        // The size known and right: one array, handed on.
        val exact = secret(20_000)
        val (one, answer) = run(FakeRead(exact, name = "Secret name.txt", type = "text/plain"))
        assertArrayEquals(exact, pickedOf(answer).data)
        assertEquals(1, one.allocated.size)
        assertWiped("exact", one)

        // A small file: the 16 KiB array, then the trim.
        val small = secret(10)
        val (trimmed, smallAnswer) = run(FakeRead(small))
        assertArrayEquals(small, pickedOf(smallAnswer).data)
        assertEquals(2, trimmed.allocated.size)
        assertWiped("trim", trimmed)

        // An unknown size: the arrays of each growth, then the trim.
        val grown = secret(40_000)
        val (growth, grownAnswer) = run(FakeRead(-1, ByteArrayInputStream(grown)))
        assertArrayEquals(grown, pickedOf(grownAnswer).data)
        assertTrue(growth.allocated.size >= 3)
        assertWiped("growth", growth)
    }

    @Test
    fun aRefusedReadIsZeroFilled() {
        val (h, answer) = run(FakeRead(-1, FilledStream(cap + 1L, 0x5a)))
        assertEquals(1, codeOf(answer))
        assertWiped("past the cap", h)
    }

    @Test
    fun aFailedReadIsZeroFilled() {
        val bytes = secret(30_000)
        val failing = object : InputStream() {
            var at = 0
            override fun read(): Int =
                if (at < bytes.size) bytes[at++].toInt() and 0xff else throw IOException("x")
        }
        val (h, answer) = run(FakeRead(-1, failing))
        assertEquals(2, codeOf(answer))
        assertWiped("failure", h)
    }

    @Test
    fun aCancelledReadIsZeroFilled() {
        val stream = HalfThenBlock(secret(20_000))
        val read = FakeRead(-1, stream)
        val h = Harness(FakeSource(FakeDocument(read = read)), cap)
        val pending = h.pick()
        h.picker().answer(Harness.RESULT_OK, Intent())
        assertTrue(stream.blocked.started.await(WAIT_S, TimeUnit.SECONDS))
        PluginTesting.cancelForTest(pending.call)
        h.plugin.onCancel(pending.call.id)
        h.awaitReadEnd()
        assertWiped("cancel", h)
    }

    /** Gives [first], then blocks until closed, as a provider that stalls part way does. */
    private class HalfThenBlock(first: ByteArray) : InputStream() {
        private val head = ByteArrayInputStream(first)
        val blocked = BlockingStream()

        override fun read(): Int = head.read().let { if (it >= 0) it else blocked.read() }

        override fun read(b: ByteArray, off: Int, len: Int): Int =
            head.read(b, off, len).let { if (it > 0) it else blocked.read(b, off, len) }

        override fun close() = blocked.close()
    }
}
