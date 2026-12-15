package dev.framebind.plugin.https

import java.io.InputStream

/**
 * One reply to a SEND, built in one array in the layout of `plugins/https/wire-vectors.txt`:
 * the version, [status] and the [kept] values are written first, then the body is read from
 * the response stream straight into the same array, and its length is written in place.
 *
 * The array starts at [MIN_BUFFER_BYTES] or, when the response names a [contentLength], at the
 * prefix plus that length clamped to [cap], whichever is larger. A body longer than the array
 * grows it by copy, and the old array is zero-filled at once. The cap is counted on the bytes
 * the stream gives, which the platform has already decompressed, never on `Content-Length`,
 * which may lie or be absent. [take] trims the array with one copy only when it is larger than
 * the reply, since the Rust half refuses a byte after the body.
 *
 * Owns its array until [take] hands it on; on any other end the caller calls [wipe]. Each array
 * comes from [allocate], the tests' seam for checking that every one is zero-filled.
 *
 * @param kept one value per kept name of the request, in its order, null when the server sent
 * none; each passes [isKeptValue], so each char is one byte.
 */
internal class ReplyBuffer(
    status: Int,
    kept: List<String?>,
    contentLength: Long,
    private val cap: Int,
    private val allocate: (Int) -> ByteArray,
) {
    /** Where the body starts: the prefix's length, its last four bytes the body's length. */
    private val bodyStart: Int = prefixBytes(kept)

    private var array: ByteArray = allocate(initialSize(bodyStart, contentLength, cap))

    /** The bytes written so far: the prefix, then the body read. */
    private var length: Int = 0

    init {
        writeU8(RequestReader.VERSION)
        writeU32(status)
        writeU32(kept.size)
        for (value in kept) {
            if (value == null) {
                writeU8(0)
            } else {
                writeU8(1)
                writeU32(value.length)
                for (char in value) writeU8(char.code)
            }
        }
        // The body's length, written by take once the body is read.
        length += U32_BYTES
    }

    /**
     * Reads [stream] to its end into the array; false when the body is over [cap], the
     * stream's next byte past it. Leaves the stream open: the caller closes it.
     */
    fun readBody(stream: InputStream): Boolean {
        val limit = bodyStart + cap
        while (true) {
            val room = minOf(array.size, limit) - length
            if (room > 0) {
                val read = stream.read(array, length, room)
                if (read < 0) return true
                length += read
                continue
            }
            // Full: one byte tells the end of the body from more of it, before any growth.
            val next = stream.read()
            if (next < 0) return true
            if (length == limit) return false
            grow(limit)
            array[length++] = next.toByte()
        }
    }

    /**
     * The finished reply: writes the body's length in place, then hands the array on, trimmed
     * with one copy (the larger array zero-filled) when the array is larger than the reply.
     * The buffer is spent: the caller hands the array to `PluginCall.reply`.
     */
    fun take(): ByteArray {
        putU32(bodyStart - U32_BYTES, length - bodyStart)
        if (array.size == length) return array
        val reply = allocate(length)
        System.arraycopy(array, 0, reply, 0, length)
        array.fill(0)
        array = reply
        return reply
    }

    /** Zero-fills the array: every end of a call but a reply handed on. */
    fun wipe() = array.fill(0)

    /** A larger array, the old one copied in and zero-filled. */
    private fun grow(limit: Int) {
        val size = minOf(array.size.toLong() * 2, limit.toLong()).toInt()
        val larger = allocate(size)
        System.arraycopy(array, 0, larger, 0, length)
        array.fill(0)
        array = larger
    }

    private fun writeU8(value: Int) {
        array[length++] = value.toByte()
    }

    private fun writeU32(value: Int) {
        putU32(length, value)
        length += U32_BYTES
    }

    /** Little-endian, as the codec writes a `u32`. */
    private fun putU32(at: Int, value: Int) {
        for (i in 0 until U32_BYTES) array[at + i] = (value ushr (8 * i)).toByte()
    }

    companion object {
        /**
         * The smallest array the buffer builds a reply in, 16 KiB: ART never moves an array of
         * 12 KiB or more (its large-object space), so the collector leaves no copy of a reply
         * behind while it is built. [take] trims a smaller reply into an exact array: a reply
         * under 12 KiB is then an array the collector can move before the host zero-fills it,
         * and the old copy lasts until the end of that collection.
         */
        const val MIN_BUFFER_BYTES = 16_384

        private const val U32_BYTES = 4

        /**
         * A kept value the reply may carry: printable ASCII (0x20 to 0x7E) and tab only, at
         * most [HttpsPlugin.MAX_KEPT_VALUE_BYTES]. The Rust half refuses a whole reply with any
         * other value, so the plugin answers code 4 instead of sending one.
         */
        fun isKeptValue(value: String): Boolean =
            value.length <= HttpsPlugin.MAX_KEPT_VALUE_BYTES &&
                value.all { it == '\t' || it in ' '..'~' }

        /** Version, status, the kept list and the body's length; each value is ASCII. */
        private fun prefixBytes(kept: List<String?>): Int =
            1 + U32_BYTES + U32_BYTES +
                kept.sumOf { if (it == null) 1 else 1 + U32_BYTES + it.length } +
                U32_BYTES

        private fun initialSize(prefix: Int, contentLength: Long, cap: Int): Int {
            val expected = if (contentLength < 0) 0 else minOf(contentLength, cap.toLong()).toInt()
            return maxOf(MIN_BUFFER_BYTES, prefix + expected)
        }
    }
}
