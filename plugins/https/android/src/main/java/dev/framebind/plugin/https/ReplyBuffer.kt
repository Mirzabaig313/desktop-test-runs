package dev.framebind.plugin.https

import dev.framebind.host.plugin.ReplyArray
import java.io.InputStream

/**
 * One reply to a SEND, built in one array in the layout of `plugins/https/wire-vectors.txt`:
 * the version, [status] and the [kept] values are written first, then the body is read from
 * the response stream straight into the same array, and its length is written in place. The
 * Kotlin twin of the Rust `framebind_plugin_https::platform::ReplyWriter`, which a platform half
 * written in Rust uses.
 *
 * The array, its sizes, the cap and every wipe are `:host`'s [ReplyArray]: the first array is
 * at least [MIN_BUFFER_BYTES], pre-sized from [contentLength] up to [cap], grown by doubling up
 * to the prefix plus [cap], each outgrown array zero-filled. The cap is counted on the bytes the
 * stream gives, which the platform has already decompressed, never on `Content-Length`, which
 * may lie or be absent. This class writes the HTTPS prefix and the body's length.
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
    cap: Int,
    allocate: (Int) -> ByteArray,
) {
    private val reply = ReplyArray(prefixBytes(kept), contentLength, cap, allocate)

    init {
        try {
            reply.u8(RequestReader.VERSION).u32(status.toLong()).u32(kept.size.toLong())
            for (value in kept) {
                if (value == null) {
                    reply.u8(0)
                } else {
                    reply.u8(1).u32(value.length.toLong())
                    for (char in value) reply.u8(char.code)
                }
            }
            // The body's length, written by take once the body is read.
            reply.skip(U32_BYTES)
        } catch (e: Throwable) {
            reply.wipe()
            throw e
        }
    }

    /**
     * Reads [stream] to its end into the array; false when the body is over the cap, the
     * stream's next byte past it. Leaves the stream open: the caller closes it.
     */
    fun readBody(stream: InputStream): Boolean = reply.readBody(stream) == ReplyArray.End.DONE

    /**
     * The finished reply: writes the body's length in place, then hands the array on, trimmed
     * with one copy (the larger array zero-filled) when the array is larger than the reply.
     * The buffer is spent: the caller hands the array to `PluginCall.reply`.
     */
    fun take(): ByteArray {
        reply.putU32(reply.prefixBytes - U32_BYTES, reply.bodyBytes.toLong())
        return reply.take()
    }

    /** Zero-fills the array: every end of a call but a reply handed on. */
    fun wipe() = reply.wipe()

    companion object {
        /** The smallest array a reply is built in: [ReplyArray.MIN_BUFFER_BYTES]. */
        const val MIN_BUFFER_BYTES = ReplyArray.MIN_BUFFER_BYTES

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
    }
}
