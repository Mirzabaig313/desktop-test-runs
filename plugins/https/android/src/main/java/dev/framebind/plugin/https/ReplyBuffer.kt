package dev.framebind.plugin.https

import dev.framebind.host.plugin.ReplyArray
import java.io.InputStream

/**
 * The reply to a SEND, built in one array with the body read straight into it. The cap counts the
 * decompressed bytes read, never `Content-Length`.
 *
 * The array is owned here until [take] hands it on; otherwise the caller must call [wipe].
 * [allocate] lets tests watch every array.
 *
 * @param kept one value per kept name of the request, null if the server sent none. Each passes
 * [isKeptValue], so each char is one byte.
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
            // Filled in by [take].
            reply.skip(U32_BYTES)
        } catch (e: Throwable) {
            reply.wipe()
            throw e
        }
    }

    /** False if the body is over the cap. Leaves the stream open. */
    fun readBody(stream: InputStream): Boolean = reply.readBody(stream) == ReplyArray.End.DONE

    /**
     * Writes the body's length and hands the array on, trimmed with one copy if it is too large
     * (the old one is zero-filled).
     */
    fun take(): ByteArray {
        reply.putU32(reply.prefixBytes - U32_BYTES, reply.bodyBytes.toLong())
        return reply.take()
    }

    fun wipe() = reply.wipe()

    companion object {
        const val MIN_BUFFER_BYTES = ReplyArray.MIN_BUFFER_BYTES

        private const val U32_BYTES = 4

        /**
         * Printable ASCII and tab, up to the cap. The Rust half refuses a whole reply with any
         * other value.
         */
        fun isKeptValue(value: String): Boolean =
            value.length <= HttpsPlugin.MAX_KEPT_VALUE_BYTES &&
                value.all { it == '\t' || it in ' '..'~' }

        private fun prefixBytes(kept: List<String?>): Int =
            1 + U32_BYTES + U32_BYTES +
                kept.sumOf { if (it == null) 1 else 1 + U32_BYTES + it.length } +
                U32_BYTES
    }
}
