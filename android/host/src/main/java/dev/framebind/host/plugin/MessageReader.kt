package dev.framebind.host.plugin

/** Why a plugin message could not be decoded. Holds no bytes of the message. */
class DecodeException(val kind: Kind) : Exception(kind.name) {
    enum class Kind {
        /** The message ends inside a value. */
        Truncated,
        /** A `bool` byte other than 0 or 1. */
        BadBool,
        /** An option tag other than 0 or 1. */
        BadTag,
        /** A `str` that is not valid UTF-8. */
        BadUtf8,
        /** A list count larger than the remaining bytes could hold. */
        TooLong,
        /** Bytes are left after the last value. */
        Trailing,
    }
}

/**
 * Reads a plugin message field by field. The twin of Rust's `framebind_core::plugin::Reader`. See
 * [MessageWriter] for the layout.
 *
 * No length in the message is trusted. A bad one throws [DecodeException] before anything is
 * copied, and leaves the position where it was. The reader keeps [bytes] itself and makes no copy.
 */
class MessageReader(private val bytes: ByteArray) {
    private var pos = 0

    /** 0 to 255. */
    fun u8(): Int {
        need(1)
        return bytes[pos++].toInt() and 0xff
    }

    /** 0 to 4294967295. */
    fun u32(): Long = le(4)

    /** The bits of a `u64`. From 2^63 on the `Long` is negative. */
    fun u64(): Long = le(8)

    fun i64(): Long = le(8)

    /** Keeps the bits of a NaN. */
    fun f64(): Double = Double.fromBits(le(8))

    fun bool(): Boolean = tag(DecodeException.Kind.BadBool)

    /** A copy, which the caller wipes if it is secret. */
    fun bytes(): ByteArray {
        val start = pos
        val n = u32()
        if (n > bytes.size - pos) {
            pos = start
            throw DecodeException(DecodeException.Kind.Truncated)
        }
        val out = bytes.copyOfRange(pos, pos + n.toInt())
        pos += n.toInt()
        return out
    }

    /**
     * Strict UTF-8, as in Rust. Bad bytes throw [DecodeException.Kind.BadUtf8] and are never
     * replaced.
     */
    fun str(): String {
        val start = pos
        val n = u32()
        if (n > bytes.size - pos) {
            pos = start
            throw DecodeException(DecodeException.Kind.Truncated)
        }
        if (!isUtf8(bytes, pos, pos + n.toInt())) {
            pos = start
            throw DecodeException(DecodeException.Kind.BadUtf8)
        }
        val text = String(bytes, pos, n.toInt(), Charsets.UTF_8)
        pos += n.toInt()
        return text
    }

    /**
     * The count of a list. Throws [DecodeException.Kind.TooLong] when `count * minItemBytes` is
     * more than what is left, so a forged count cannot make the caller allocate. [minItemBytes] is
     * the smallest encoded size of an item: 1 for a `u8`, a `bool` or an option, 4 for `bytes` or a
     * `str`.
     */
    fun listLen(minItemBytes: Int): Int {
        require(minItemBytes >= 1) { "minItemBytes must be at least 1" }
        val start = pos
        val count = u32()
        // At most 2^32 * 2^31, which a Long holds.
        if (count * minItemBytes > bytes.size - pos) {
            pos = start
            throw DecodeException(DecodeException.Kind.TooLong)
        }
        return count.toInt()
    }

    /** True when a value follows. */
    fun option(): Boolean = tag(DecodeException.Kind.BadTag)

    /** Throws [DecodeException.Kind.Trailing] when bytes are left. */
    fun finish() {
        if (pos != bytes.size) throw DecodeException(DecodeException.Kind.Trailing)
    }

    /** Never the bytes. */
    override fun toString(): String = "MessageReader(pos=$pos, len=${bytes.size})"

    private fun tag(bad: DecodeException.Kind): Boolean {
        need(1)
        return when (bytes[pos].toInt()) {
            0 -> {
                pos++
                false
            }
            1 -> {
                pos++
                true
            }
            else -> throw DecodeException(bad)
        }
    }

    private fun le(width: Int): Long {
        need(width)
        var v = 0L
        for (i in 0 until width) v = v or ((bytes[pos + i].toLong() and 0xff) shl (8 * i))
        pos += width
        return v
    }

    private fun need(n: Int) {
        if (n > bytes.size - pos) throw DecodeException(DecodeException.Kind.Truncated)
    }

    private companion object {
        /**
         * Checks against Table 3-7 of the Unicode Standard. The range of the second byte depends on
         * the first, which rules out overlong forms, surrogates and code points above U+10FFFF.
         */
        fun isUtf8(b: ByteArray, from: Int, to: Int): Boolean {
            var i = from
            while (i < to) {
                val lead = b[i].toInt() and 0xff
                if (lead < 0x80) {
                    i++
                    continue
                }
                val len = when (lead) {
                    in 0xc2..0xdf -> 2
                    in 0xe0..0xef -> 3
                    in 0xf0..0xf4 -> 4
                    else -> return false
                }
                if (len > to - i) return false
                val second = b[i + 1].toInt() and 0xff
                val secondOk = when (lead) {
                    0xe0 -> second in 0xa0..0xbf
                    0xed -> second in 0x80..0x9f
                    0xf0 -> second in 0x90..0xbf
                    0xf4 -> second in 0x80..0x8f
                    else -> second in 0x80..0xbf
                }
                if (!secondOk) return false
                for (k in 2 until len) {
                    if ((b[i + k].toInt() and 0xff) !in 0x80..0xbf) return false
                }
                i += len
            }
            return true
        }
    }
}
