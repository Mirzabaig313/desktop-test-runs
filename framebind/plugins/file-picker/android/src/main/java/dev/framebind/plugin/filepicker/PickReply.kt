package dev.framebind.plugin.filepicker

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
 * The array starts at [MIN_BUFFER_BYTES] or, when the provider reports a [statSize], at the
 * prefix plus that size, whichever is larger. A file longer than the array grows it by copy,
 * and the old array is zero-filled at once. The cap is counted on the bytes the stream gives,
 * never on the reported size, which may lie or be -1. [take] trims the array with one copy only
 * when it is larger than the reply, since the Rust half refuses a byte after the file.
 *
 * Owns its array until [take] hands it on; on any other end the caller calls [wipe]. Each array
 * comes from [allocate], the tests' seam for checking that every one is zero-filled.
 */
internal class PickReply(
    name: String,
    private val type: String,
    statSize: Long,
    private val cap: Int,
    private val allocate: (Int) -> ByteArray,
) {
    /** How many chars of the name are kept, and their length in UTF-8. */
    private val nameChars: Int = keptChars(name, FilePickerPlugin.MAX_FILE_NAME_BYTES)
    private val nameBytes: Int = utf8Length(name, nameChars)

    /** Where the file's bytes start; the eight bytes before it are the two lengths. */
    private val dataStart: Int = 1 + 1 + U32_BYTES + nameBytes + U32_BYTES + type.length +
        U32_BYTES + U32_BYTES

    private var array: ByteArray = allocate(initialSize(dataStart, statSize, cap))

    /** The bytes written so far: the prefix, then the file's bytes read. */
    private var length: Int = 0

    init {
        writeU8(RequestRead.VERSION)
        writeU8(PICKED)
        writeU32(nameBytes)
        writeName(name)
        writeU32(type.length)
        for (char in type) writeU8(char.code)
        // The size field and the bytes' length, written by take once the file is read.
        length += 2 * U32_BYTES
    }

    /** How a read of the file ended. */
    enum class End {
        /** The stream ended within the cap. */
        DONE,

        /** The stream had a byte past the cap. */
        TOO_LARGE,

        /** [readData]'s `stopped` read true: the call was cancelled. */
        STOPPED,
    }

    /**
     * Reads [stream] to its end into the array, checking [stopped] before each read. Leaves
     * the stream open: the caller closes it.
     */
    fun readData(stream: InputStream, stopped: () -> Boolean): End {
        val limit = dataStart + cap
        while (true) {
            if (stopped()) return End.STOPPED
            val room = minOf(array.size, limit) - length
            if (room > 0) {
                val read = stream.read(array, length, room)
                if (read < 0) return End.DONE
                length += read
                continue
            }
            // Full: one byte tells the end of the file from more of it, before any growth.
            val next = stream.read()
            if (next < 0) return End.DONE
            if (length == limit) return End.TOO_LARGE
            grow(limit)
            array[length++] = next.toByte()
        }
    }

    /**
     * The finished reply: writes the size field and the bytes' length in place, then hands the
     * array on, trimmed with one copy (the larger array zero-filled) when the array is larger
     * than the reply. The reply is spent: the caller hands the array to `PluginCall.reply`.
     */
    fun take(): ByteArray {
        val size = length - dataStart
        putU32(dataStart - 2 * U32_BYTES, size)
        putU32(dataStart - U32_BYTES, size)
        if (array.size == length) return array
        val reply = allocate(length)
        System.arraycopy(array, 0, reply, 0, length)
        array.fill(0)
        array = reply
        return reply
    }

    /** Zero-fills the array: every end of a read but a reply handed on. */
    fun wipe() = array.fill(0)

    /** A larger array, the old one copied in and zero-filled. */
    private fun grow(limit: Int) {
        val size = minOf(maxOf(array.size.toLong() * 2, length + 1L), limit.toLong()).toInt()
        val larger = allocate(size)
        System.arraycopy(array, 0, larger, 0, length)
        array.fill(0)
        array = larger
    }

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
            point < 0x80 -> writeU8(point)
            point < 0x800 -> {
                writeU8(0xc0 or (point shr 6))
                writeU8(0x80 or (point and 0x3f))
            }
            point < 0x10000 -> {
                writeU8(0xe0 or (point shr 12))
                writeU8(0x80 or ((point shr 6) and 0x3f))
                writeU8(0x80 or (point and 0x3f))
            }
            else -> {
                writeU8(0xf0 or (point shr 18))
                writeU8(0x80 or ((point shr 12) and 0x3f))
                writeU8(0x80 or ((point shr 6) and 0x3f))
                writeU8(0x80 or (point and 0x3f))
            }
        }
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
         * The smallest array a reply is built in, 16 KiB. ART puts an array of three pages or
         * more in its large-object space, which it never moves, so the collector leaves no copy
         * of the file behind while it is read. That holds on 4 KiB-page devices (three pages are
         * 12 KiB); on 16 KiB-page devices three pages are 48 KiB, and an array under that may
         * move (not checked here). [take] trims a smaller reply into an exact array, which the
         * collector can move before the host zero-fills it.
         */
        const val MIN_BUFFER_BYTES = 16_384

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

        private fun initialSize(prefix: Int, statSize: Long, cap: Int): Int {
            val expected = if (statSize < 0) 0 else minOf(statSize, cap.toLong()).toInt()
            return maxOf(MIN_BUFFER_BYTES, prefix + expected)
        }
    }
}
