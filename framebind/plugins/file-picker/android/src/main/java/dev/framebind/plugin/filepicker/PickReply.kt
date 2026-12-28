package dev.framebind.plugin.filepicker

import dev.framebind.host.plugin.ReplyArray
import java.io.InputStream

/**
 * The reply for a picked file, built in one array with the bytes read straight into it. The cap
 * counts the bytes read, never the reported size. [type] has passed [FileTypes.fileType], so each
 * char is one byte. Name and type are written char by char, so no other array holds them.
 *
 * The array is owned here until [take] hands it on; otherwise the caller must call [wipe].
 * [allocate] lets tests watch every array.
 */
internal class PickReply(
    name: String,
    type: String,
    statSize: Long,
    cap: Int,
    allocate: (Int) -> ByteArray,
) {
    private val nameChars: Int = keptChars(name, FilePickerPlugin.MAX_FILE_NAME_BYTES)
    private val nameBytes: Int = utf8Length(name, nameChars)

    private val reply = ReplyArray(
        1 + 1 + U32_BYTES + nameBytes + U32_BYTES + type.length + U32_BYTES + U32_BYTES,
        statSize,
        cap,
        allocate,
    )

    init {
        try {
            reply.u8(RequestRead.VERSION).u8(PICKED).u32(nameBytes.toLong())
            writeName(name)
            reply.u32(type.length.toLong())
            for (char in type) reply.u8(char.code)
            // The size and length fields, filled in by [take].
            reply.skip(2 * U32_BYTES)
        } catch (e: Throwable) {
            reply.wipe()
            throw e
        }
    }

    /** Leaves the stream open. */
    fun readData(stream: InputStream, stopped: () -> Boolean): ReplyArray.End =
        reply.readBody(stream, stopped)

    /**
     * Fills in the size fields and hands the array on, trimmed with one copy if it is too large
     * (the old one is zero-filled).
     */
    fun take(): ByteArray {
        val size = reply.bodyBytes.toLong()
        reply.putU32(reply.prefixBytes - 2 * U32_BYTES, size)
        reply.putU32(reply.prefixBytes - U32_BYTES, size)
        return reply.take()
    }

    fun wipe() = reply.wipe()

    private fun writeName(name: String) {
        var i = 0
        while (i < nameChars) {
            val point = codePointAt(name, i)
            writeCodePoint(point)
            i += Character.charCount(point)
        }
    }

    private fun writeCodePoint(point: Int) {
        when {
            point < 0x80 -> reply.u8(point)
            point < 0x800 -> {
                reply.u8(0xc0 or (point shr 6))
                reply.u8(0x80 or (point and 0x3f))
            }
            point < 0x10000 -> {
                reply.u8(0xe0 or (point shr 12))
                reply.u8(0x80 or ((point shr 6) and 0x3f))
                reply.u8(0x80 or (point and 0x3f))
            }
            else -> {
                reply.u8(0xf0 or (point shr 18))
                reply.u8(0x80 or ((point shr 12) and 0x3f))
                reply.u8(0x80 or ((point shr 6) and 0x3f))
                reply.u8(0x80 or (point and 0x3f))
            }
        }
    }

    companion object {
        private const val PICKED = 1
        private const val CLOSED = 0
        private const val U32_BYTES = 4

        fun closed(): ByteArray = byteArrayOf(RequestRead.VERSION.toByte(), CLOSED.toByte())

        /** A lone surrogate becomes U+FFFD. */
        private fun codePointAt(text: String, i: Int): Int {
            val point = Character.codePointAt(text, i)
            return if (point in 0xd800..0xdfff) REPLACEMENT else point
        }

        private const val REPLACEMENT = 0xfffd

        private fun utf8Bytes(point: Int): Int = when {
            point < 0x80 -> 1
            point < 0x800 -> 2
            point < 0x10000 -> 3
            else -> 4
        }

        /** Counts whole code points only. */
        fun keptChars(text: String, maxBytes: Int): Int {
            var bytes = 0
            var i = 0
            while (i < text.length) {
                val point = codePointAt(text, i)
                val n = utf8Bytes(point)
                if (bytes + n > maxBytes) break
                bytes += n
                i += Character.charCount(point)
            }
            return i
        }

        private fun utf8Length(text: String, chars: Int): Int {
            var bytes = 0
            var i = 0
            while (i < chars) {
                val point = codePointAt(text, i)
                bytes += utf8Bytes(point)
                i += Character.charCount(point)
            }
            return bytes
        }
    }
}
