package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import java.io.ByteArrayInputStream
import java.io.InputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The reply buffer alone: the prefix, the body read into the same array, the cap counted on the
 * bytes read, the growth and the trim, and every array it outgrows zero-filled.
 */
class ReplyBufferTest {
    private val allocated = ArrayList<ByteArray>()
    private val record: (Int) -> ByteArray = { size -> ByteArray(size).also { allocated += it } }

    private fun buffer(
        contentLength: Long = -1,
        cap: Int = HttpsPlugin.MAX_BODY_BYTES,
        status: Int = 200,
        kept: List<String?> = emptyList(),
    ) = ReplyBuffer(status, kept, contentLength, cap, record)

    /** A stream of [bytes] that returns at most [chunk] bytes a read. */
    private class Chunked(bytes: ByteArray, private val chunk: Int) : InputStream() {
        private val source = ByteArrayInputStream(bytes)
        val targets = ArrayList<ByteArray>()
        override fun read(): Int = source.read()
        override fun read(b: ByteArray, off: Int, len: Int): Int {
            if (targets.none { it === b }) targets += b
            return source.read(b, off, minOf(len, chunk))
        }
    }

    private fun body(size: Int) = ByteArray(size) { (it % 251).toByte() }

    @Test
    fun theReplyBufferStartsAt16Kib() {
        buffer(contentLength = 10).wipe()
        buffer().wipe()
        buffer(contentLength = 1_000, cap = 1_024).wipe()
        buffer(contentLength = 100_000, cap = 1_024).wipe()
        assertEquals(List(4) { ReplyBuffer.MIN_BUFFER_BYTES }, allocated.map { it.size })
        assertEquals(16_384, ReplyBuffer.MIN_BUFFER_BYTES)
    }

    @Test
    fun aContentLengthPresizesTheArray() {
        buffer(contentLength = 40_000).wipe()
        // Version, status, an empty kept list and the body's length come before the body.
        assertEquals(13 + 40_000, allocated.single().size)
        buffer(contentLength = 1L shl 40, cap = 40_000).wipe()
        assertEquals("at most the cap", 13 + 40_000, allocated[1].size)
    }

    @Test
    fun theReplyIsBuiltInOneArray() {
        val bytes = body(40_000)
        val stream = Chunked(bytes, chunk = 4_096)
        val reply = buffer(contentLength = 40_000, kept = listOf("v", null)).run {
            assertTrue(readBody(stream))
            take()
        }
        assertSame("no copy with an exact length", allocated.single(), reply)
        assertSame("the stream fills the reply's own array", reply, stream.targets.single())
        assertArrayEquals(expectedReply(200, listOf("v", null), bytes), reply)
    }

    @Test
    fun aShortBodyIsTrimmedWithOneCopy() {
        val bytes = body(100)
        val reply = buffer(kept = listOf("120")).run {
            assertTrue(readBody(ByteArrayInputStream(bytes)))
            take()
        }
        assertEquals(2, allocated.size)
        assertSame(allocated[1], reply)
        assertArrayEquals(expectedReply(200, listOf("120"), bytes), reply)
        assertTrue("the outgrown array is zero-filled", allocated[0].all { it == 0.toByte() })
    }

    @Test
    fun growthZeroFillsEveryOutgrownArray() {
        val bytes = body(100_000)
        val reply = buffer(contentLength = 20_000).run {
            assertTrue(readBody(Chunked(bytes, chunk = 3_000)))
            take()
        }
        assertArrayEquals(expectedReply(200, emptyList(), bytes), reply)
        assertSame(allocated.last(), reply)
        for (outgrown in allocated.dropLast(1)) assertTrue(outgrown.all { it == 0.toByte() })
        assertTrue(allocated.size >= 3)
    }

    @Test
    fun exactlyTheCapIsAReply() {
        for (length in listOf(-1L, 0L, 500L, 1_024L, 9_999L)) {
            allocated.clear()
            val bytes = body(1_024)
            val b = buffer(contentLength = length, cap = 1_024)
            assertTrue("Content-Length $length", b.readBody(Chunked(bytes, 100)))
            assertArrayEquals(expectedReply(200, emptyList(), bytes), b.take())
        }
        val big = body(40_000)
        val b = buffer(contentLength = 40_000, cap = 40_000)
        assertTrue("at the cap with an exact length", b.readBody(ByteArrayInputStream(big)))
        assertArrayEquals(expectedReply(200, emptyList(), big), b.take())
    }

    @Test
    fun oneByteMoreIsCodeFive() {
        for (length in listOf(-1L, 0L, 500L, 1_024L, 9_999L)) {
            allocated.clear()
            val b = buffer(contentLength = length, cap = 1_024)
            assertFalse("Content-Length $length", b.readBody(Chunked(body(1_025), 100)))
            b.wipe()
            assertTrue(allocated.all { a -> a.all { it == 0.toByte() } })
        }
        val b = buffer(contentLength = 40_000, cap = 40_000)
        assertFalse("past an exact array", b.readBody(ByteArrayInputStream(body(40_001))))
        b.wipe()
    }

    @Test
    fun theCapCountsBytesAfterGzip() {
        val plain = body(2_000)
        val gzip = java.io.ByteArrayOutputStream().also { out ->
            java.util.zip.GZIPOutputStream(out).use { it.write(plain) }
        }.toByteArray()
        val within = buffer(contentLength = gzip.size.toLong(), cap = 2_000)
        assertTrue(within.readBody(java.util.zip.GZIPInputStream(ByteArrayInputStream(gzip))))
        assertArrayEquals(expectedReply(200, emptyList(), plain), within.take())
        val over = buffer(contentLength = gzip.size.toLong(), cap = 1_999)
        assertFalse(over.readBody(java.util.zip.GZIPInputStream(ByteArrayInputStream(gzip))))
        over.wipe()
    }

    @Test
    fun wipeZeroFillsTheWorkingArray() {
        val b = buffer(status = 201, kept = listOf("x"))
        assertTrue(b.readBody(ByteArrayInputStream(body(50))))
        b.wipe()
        assertTrue(allocated.single().all { it == 0.toByte() })
    }

    @Test
    fun keptValuesArePrintableAsciiWithinTheCap() {
        assertTrue(ReplyBuffer.isKeptValue(""))
        assertTrue(ReplyBuffer.isKeptValue("a\tb ~"))
        assertTrue(ReplyBuffer.isKeptValue("a".repeat(HttpsPlugin.MAX_KEPT_VALUE_BYTES)))
        assertFalse(ReplyBuffer.isKeptValue("a".repeat(HttpsPlugin.MAX_KEPT_VALUE_BYTES + 1)))
        for (bad in listOf("\r", "\n", "\u0000", "\u001f", "\u007f", "\u0080", "ÿ", "é")) {
            assertFalse("0x%x".format(bad[0].code), ReplyBuffer.isKeptValue("a${bad}b"))
        }
    }

    @Test
    fun aFailedPrefixWriteLeavesTheArrayZeroFilled() {
        // A kept value of chars above one byte never passes isKeptValue; written anyway, the
        // prefix write throws after the version and status are in the array.
        assertThrows(IllegalArgumentException::class.java) {
            buffer(status = 200, kept = listOf("a\u0100"))
        }
        assertTrue(isZeroFilled(allocated.single()))
    }
}
