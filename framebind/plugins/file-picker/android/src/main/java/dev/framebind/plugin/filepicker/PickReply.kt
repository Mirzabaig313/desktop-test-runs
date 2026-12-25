package dev.framebind.plugin.filepicker

import dev.framebind.host.plugin.ReplyArray
import java.io.InputStream

/**
 * The reply to a PICK with a file, built in one array in the layout of
 * `plugins/file-picker/wire-vectors.txt`: the version, result 1, the name and the type are
 * written first, then the file's bytes are read from the stream straight into the same array,
 * and the size field and the bytes' length are written in place.
 *
 * The name is the display name cut at a code point boundary within
 * [FilePickerPlugin.MAX_FILE_NAME_BYTES] of UTF-8 (a lone surrogate written as U+FFFD), and
 * [type] passed [FileTypes.fileType], so each char is one byte. Both are written char by char
 * into the array, so no other array ever holds them.
 *
 * The array, its sizes, the cap and every wipe are `:host`'s [ReplyArray]: the first array is
 * at least [ReplyArray.MIN_BUFFER_BYTES], pre-sized from [statSize] up to [cap], grown by
 * doubling up to the prefix plus [cap], each outgrown array zero-filled. The cap is counted on
 * the bytes the stream gives, never on the reported size, which may lie or be -1. This class
 * writes the file picker's prefix, the size field and the bytes' length.
 *
 * Owns its array until [take] hands it on; on any other end the caller calls [wipe]. Each array
 * comes from [allocate], the tests' seam for checking that every one is zero-filled.
 */
internal class PickReply(
    name: String,
    type: String,
    statSize: Long,
    cap: Int,
    allocate: (Int) -> ByteArray,
) {
    /** How many chars of the name are kept, and their length in UTF-8. */
    private val nameChars: Int = keptChars(name, FilePickerPlugin.MAX_FILE_NAME_BYTES)
    private val nameBytes: Int = utf8Length(name, nameChars)

    /** The prefix; its last eight bytes are the size field and the bytes' length. */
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
            // The size field and the bytes' length, written by take once the file is read.
            reply.skip(2 * U32_BYTES)
        } catch (e: Throwable) {
            reply.wipe()
            throw e
        }
    }

    /**
     * Reads [stream] to its end into the array, checking [stopped] before each read. Leaves
     * the stream open: the caller closes it.
     */
    fun readData(stream: InputStream, stopped: () -> Boolean): ReplyArray.End =
        reply.readBody(stream, stopped)

    /**
     * The finished reply: writes the size field and the bytes' length in place, then hands the
     * array on, trimmed with one copy (the larger array zero-filled) when the array is larger
     * than the reply. The reply is spent: the caller hands the array to `PluginCall.reply`.
     */
    fun take(): ByteArray {
        val size = reply.bodyBytes.toLong()
        reply.putU32(reply.prefixBytes - 2 * U32_BYTES, size)
        reply.putU32(reply.prefixBytes - U32_BYTES, size)
        return reply.take()
    }

    /** Zero-fills the array: every end of a read but a reply handed on. */
    fun wipe() = reply.wipe()

    /** The first [nameChars] chars of [name] as UTF-8. */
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
        /** The `result` byte of a picked file; 0 is a closed picker. */
        private const val PICKED = 1
        private const val CLOSED = 0
        private const val U32_BYTES = 4

        /** The reply when the user closed the picker: the version and result 0. */
        fun closed(): ByteArray = byteArrayOf(RequestRead.VERSION.toByte(), CLOSED.toByte())

        /** The code point at [i], or U+FFFD for a lone surrogate, which UTF-8 cannot carry. */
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

        /** How many chars of [text] fit in [maxBytes] of UTF-8, whole code points only. */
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

        /** The UTF-8 length of the first [chars] chars of [text]. */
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
