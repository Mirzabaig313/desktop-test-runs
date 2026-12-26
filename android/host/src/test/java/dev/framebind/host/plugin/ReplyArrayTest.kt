package dev.framebind.host.plugin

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
 * The shared reply array alone: the prefix, the first array's size, the growth and its cap, the
 * one-byte probe at the cap, the trim, and every array it lets go of zero-filled, with no
 * reference kept past the hand-off.
 */
class ReplyArrayTest {
    private val allocated = ArrayList<ByteArray>()
    private val record: (Int) -> ByteArray = { size -> ByteArray(size).also { allocated += it } }

    /** A reply array with a [prefix]-byte prefix of 0x7f bytes already written. */
    private fun reply(prefix: Int = 5, hint: Long = -1, cap: Int = 1 shl 20): ReplyArray =
        ReplyArray(prefix, hint, cap, record).also { w -> repeat(prefix) { w.u8(0x7f) } }

    /** A stream of [bytes] that returns at most [chunk] bytes a read. */
    private class Chunked(bytes: ByteArray, private val chunk: Int) : InputStream() {
        private val source = ByteArrayInputStream(bytes)
        override fun read(): Int = source.read()
        override fun read(b: ByteArray, off: Int, len: Int): Int =
            source.read(b, off, minOf(len, chunk))
    }

    private fun body(size: Int) = ByteArray(size) { (it % 251 + 1).toByte() }

    private fun prefixed(prefix: Int, body: ByteArray) = ByteArray(prefix) { 0x7f } + body

    @Test
    fun theFirstArrayIsAtLeastTheFloor() {
        assertEquals(16_384, ReplyArray.MIN_BUFFER_BYTES)
        reply().wipe()
        reply(hint = 10).wipe()
        reply(hint = 1_000, cap = 1_024).wipe()
        reply(hint = 100_000, cap = 1_024).wipe()
        assertEquals(List(4) { ReplyArray.MIN_BUFFER_BYTES }, allocated.map { it.size })
    }

    @Test
    fun aHintPresizesUpToTheCap() {
        reply(prefix = 13, hint = 40_000).wipe()
        reply(prefix = 13, hint = 1L shl 40, cap = 40_000).wipe()
        assertEquals(listOf(13 + 40_000, 13 + 40_000), allocated.map { it.size })
    }

    @Test
    fun growthDoublesUpToTheCap() {
        val bytes = body(100_000)
        val w = reply(prefix = 10, cap = 100_000)
        assertEquals(ReplyArray.End.DONE, w.readBody(Chunked(bytes, chunk = 3_000)))
        val reply = w.take()
        assertEquals(listOf(16_384, 32_768, 65_536, 100_010), allocated.map { it.size })
        assertSame("a full last array is handed on with no copy", allocated.last(), reply)
        assertArrayEquals(prefixed(10, bytes), reply)
    }

    @Test
    fun everyOutgrownArrayIsZeroFilled() {
        val w = reply(hint = 20_000)
        assertEquals(ReplyArray.End.DONE, w.readBody(Chunked(body(200_000), chunk = 4_096)))
        val reply = w.take()
        assertTrue(allocated.size >= 4)
        for ((i, array) in allocated.withIndex()) {
            if (array !== reply) assertTrue("array $i of ${allocated.size}", isZeroFilled(array))
        }
    }

    @Test
    fun exactlyTheCapIsAReply() {
        for (hint in listOf(-1L, 0L, 500L, 1_024L, 9_999L)) {
            val w = reply(hint = hint, cap = 1_024)
            assertEquals("hint $hint", ReplyArray.End.DONE, w.readBody(Chunked(body(1_024), 100)))
            assertEquals(1_024, w.bodyBytes)
            assertArrayEquals(prefixed(5, body(1_024)), w.take())
        }
        val big = body(40_000)
        val w = reply(hint = 40_000, cap = 40_000)
        assertEquals(ReplyArray.End.DONE, w.readBody(ByteArrayInputStream(big)))
        assertArrayEquals(prefixed(5, big), w.take())
    }

    @Test
    fun oneByteOverTheCapIsTooLarge() {
        for (hint in listOf(-1L, 0L, 500L, 1_024L, 9_999L)) {
            allocated.clear()
            val w = reply(hint = hint, cap = 1_024)
            assertEquals(ReplyArray.End.TOO_LARGE, w.readBody(Chunked(body(1_025), 100)))
            assertEquals("hint $hint: no growth past the cap", 1, allocated.size)
            w.wipe()
            assertTrue(allocated.all(::isZeroFilled))
        }
        allocated.clear()
        val w = reply(hint = 40_000, cap = 40_000)
        assertEquals(ReplyArray.End.TOO_LARGE, w.readBody(ByteArrayInputStream(body(40_001))))
        assertEquals("past an exact array", 1, allocated.size)
        w.wipe()
        assertTrue(allocated.all(::isZeroFilled))
    }

    @Test
    fun aGrownReplyPastTheCapIsWiped() {
        val w = reply(cap = 50_000)
        assertEquals(ReplyArray.End.TOO_LARGE, w.readBody(Chunked(body(60_000), 7_000)))
        assertEquals(listOf(16_384, 32_768, 50_005), allocated.map { it.size })
        w.wipe()
        assertTrue(allocated.all(::isZeroFilled))
    }

    @Test
    fun aShortReplyIsTrimmedWithOneCopy() {
        val bytes = body(100)
        val w = reply()
        assertEquals(ReplyArray.End.DONE, w.readBody(ByteArrayInputStream(bytes)))
        val reply = w.take()
        assertEquals(listOf(16_384, 105), allocated.map { it.size })
        assertSame(allocated[1], reply)
        assertArrayEquals(prefixed(5, bytes), reply)
        assertTrue("the larger array is zero-filled", isZeroFilled(allocated[0]))
    }

    @Test
    fun theHandOffKeepsNoReference() {
        for (size in listOf(100, 40_000)) {
            allocated.clear()
            val w = reply(hint = if (size == 40_000) 40_000L else -1L)
            assertEquals(ReplyArray.End.DONE, w.readBody(ByteArrayInputStream(body(size))))
            val reply = w.take()
            val copy = reply.copyOf()
            // A reply array that still held the reply would zero-fill it here.
            w.wipe()
            assertArrayEquals("size $size", copy, reply)
            for (array in allocated) if (array !== reply) assertTrue(isZeroFilled(array))
            assertThrows(IllegalStateException::class.java) { w.take() }
            assertThrows(IllegalStateException::class.java) { w.u8(1) }
            assertThrows(IllegalStateException::class.java) {
                w.readBody(ByteArrayInputStream(ByteArray(1)))
            }
        }
    }

    @Test
    fun wipeZeroFillsAndSpendsTheArray() {
        val w = reply()
        assertEquals(ReplyArray.End.DONE, w.readBody(ByteArrayInputStream(body(50))))
        w.wipe()
        assertTrue(isZeroFilled(allocated.single()))
        w.wipe()
        assertThrows(IllegalStateException::class.java) { w.take() }
    }

    @Test
    fun aFailedGrowthLeavesTheArrayForWipe() {
        var calls = 0
        val failing: (Int) -> ByteArray = { size ->
            if (++calls > 1) throw OutOfMemoryError("test")
            ByteArray(size).also { allocated += it }
        }
        val w = ReplyArray(5, -1, 1 shl 20, failing).also { w -> repeat(5) { w.u8(0x7f) } }
        assertThrows(OutOfMemoryError::class.java) {
            w.readBody(ByteArrayInputStream(body(20_000)))
        }
        assertFalse(isZeroFilled(allocated.single()))
        w.wipe()
        assertTrue(isZeroFilled(allocated.single()))
    }

    @Test
    fun aFailedTrimLeavesTheArrayForWipe() {
        var calls = 0
        val failing: (Int) -> ByteArray = { size ->
            if (++calls > 1) throw OutOfMemoryError("test")
            ByteArray(size).also { allocated += it }
        }
        val w = ReplyArray(5, -1, 1 shl 20, failing).also { w -> repeat(5) { w.u8(0x7f) } }
        assertEquals(ReplyArray.End.DONE, w.readBody(ByteArrayInputStream(body(100))))
        assertThrows(OutOfMemoryError::class.java) { w.take() }
        w.wipe()
        assertTrue(isZeroFilled(allocated.single()))
    }

    @Test
    fun aStoppedReadEndsBeforeTheNextRead() {
        var reads = 0
        val w = reply()
        val end = w.readBody(Chunked(body(10_000), 1_000)) { reads++ >= 3 }
        assertEquals(ReplyArray.End.STOPPED, end)
        assertEquals(3_000, w.bodyBytes)
        w.wipe()
        assertTrue(isZeroFilled(allocated.single()))
    }

    @Test
    fun thePrefixIsLittleEndian() {
        val w = ReplyArray(1 + 4 + 4, -1, 16, record)
        w.u8(2).u32(0x0403_0201L).skip(4)
        assertEquals(ReplyArray.End.DONE, w.readBody(ByteArrayInputStream(byteArrayOf(9, 8))))
        w.putU32(5, w.bodyBytes.toLong())
        val expected = byteArrayOf(2, 1, 2, 3, 4, 2, 0, 0, 0, 9, 8)
        assertArrayEquals(expected, w.take())
    }

    @Test
    fun thePrefixHoldsExactlyItsLength() {
        val w = ReplyArray(2, -1, 16, record)
        assertThrows(IllegalStateException::class.java) {
            w.readBody(ByteArrayInputStream(ByteArray(0)))
        }
        assertThrows(IllegalStateException::class.java) { w.take() }
        w.u8(1)
        assertThrows(IllegalStateException::class.java) { w.u32(1) }
        assertThrows(IllegalStateException::class.java) { w.skip(2) }
        w.u8(1)
        assertThrows(IllegalStateException::class.java) { w.u8(1) }
        assertThrows(IllegalArgumentException::class.java) { w.putU32(0, 1) }
        w.wipe()
    }

    @Test
    fun outOfRangeValuesAreRefused() {
        val w = ReplyArray(8, -1, 16, record)
        assertThrows(IllegalArgumentException::class.java) { w.u8(256) }
        assertThrows(IllegalArgumentException::class.java) { w.u8(-1) }
        assertThrows(IllegalArgumentException::class.java) { w.u32(-1) }
        assertThrows(IllegalArgumentException::class.java) { w.u32(1L shl 32) }
        assertThrows(IllegalArgumentException::class.java) { w.skip(-1) }
        assertThrows(IllegalArgumentException::class.java) { w.putU32(-1, 0) }
        assertThrows(IllegalArgumentException::class.java) { w.putU32(5, 0) }
        w.wipe()
    }

    @Test
    fun impossibleBoundsAreRefusedBeforeAllocating() {
        val max = ReplyArray.MAX_REPLY_BYTES
        assertEquals(Int.MAX_VALUE - 8, max)
        for ((prefix, cap) in listOf(-1 to 16, 0 to -1, 1 to max, max to 1, max to Int.MAX_VALUE)) {
            val e = assertThrows(IllegalArgumentException::class.java) {
                ReplyArray(prefix, -1, cap, record)
            }
            assertTrue("$prefix, $cap", e.message!!.isNotEmpty())
        }
        assertTrue(allocated.isEmpty())
        val sized: (Int) -> ByteArray = { size -> ByteArray(size + 1) }
        assertThrows(IllegalStateException::class.java) { ReplyArray(1, -1, 16, sized) }
    }

    @Test
    fun toStringShowsLengthsOnly() {
        val w = reply(prefix = 3)
        assertEquals(ReplyArray.End.DONE, w.readBody(ByteArrayInputStream("secret".toByteArray())))
        assertEquals("ReplyArray(prefix=3, body=6)", w.toString())
        w.wipe()
    }
}
