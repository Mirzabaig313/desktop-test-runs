package dev.framebind.host.plugin

/** Why a plugin message could not be decoded. Carries no bytes of the message. */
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
        /** A list count larger than the bytes left could hold. */
        TooLong,
        /** Bytes are left after the last value. */
        Trailing,
    }
}

/**
 * Reads one plugin message field by field, the Kotlin twin of Rust's
 * `framebind_core::plugin::Reader` (the layout is in [MessageWriter]). Every read throws
 * [DecodeException] on a bad message and nothing else, and a failed read leaves the reader
 * where it was.
 *
 * Messages are hostile input: no length is trusted. A length is checked against the bytes left
 * before anything is copied, and a list count against the smallest size its items can have, so
 * a forged count cannot make the caller allocate.
 *
 * The reader keeps a reference to `bytes`, never a copy; [bytes] returns a copy, which the
 * caller wipes if it is secret.
 */
class MessageReader(private val bytes: ByteArray) {
    private var pos = 0

    /** 0..255. */
    fun u8(): Int {
        need(1)
        return bytes[pos++].toInt() and 0xff
    }

    /** 0..4294967295. */
    fun u32(): Long = le(4)

    /** A `u64` carried in a `Long` bit for bit: above 2^63 it reads as negative. */
    fun u64(): Long = le(8)

    fun i64(): Long = le(8)

    /** From the raw bits: a NaN keeps its payload. */
    fun f64(): Double = Double.fromBits(le(8))

    fun bool(): Boolean = tag(DecodeException.Kind.BadBool)

    /** A copy of the data. */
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
     * Strict UTF-8, as Rust's `str::from_utf8`: an overlong form, an encoded surrogate, a code
     * point above U+10FFFF or a cut sequence is [DecodeException.Kind.BadUtf8], never replaced.
     * Checked here rather than left to the runtime's decoder, whose strictness may differ
     * between the JVM and Android.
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
        // Valid UTF-8 decodes the same with any decoder.
        val text = String(bytes, pos, n.toInt(), Charsets.UTF_8)
        pos += n.toInt()
        return text
    }

    /**
     * A list's count, refused ([DecodeException.Kind.TooLong]) when `count * minItemBytes`
     * exceeds what is left. `minItemBytes` is the real smallest encoded size of one item, at
     * least 1 (a `u8`, `bool` or option tag is 1 byte; a `bytes` or `str` is 4): it is what
     * keeps a forged count from making the caller allocate.
     */
    fun listLen(minItemBytes: Int): Int {
        require(minItemBytes >= 1) { "minItemBytes must be at least 1" }
        val start = pos
        val count = u32()
        // At most 2^32 * 2^31: no overflow in a Long.
        if (count * minItemBytes > bytes.size - pos) {
            pos = start
            throw DecodeException(DecodeException.Kind.TooLong)
        }
        // Fits: at most the bytes left, which an array index holds.
        return count.toInt()
    }

    /** Whether a value follows. */
    fun option(): Boolean = tag(DecodeException.Kind.BadTag)

    /** Throws [DecodeException.Kind.Trailing] when bytes are left. */
    fun finish() {
        if (pos != bytes.size) throw DecodeException(DecodeException.Kind.Trailing)
    }

    /** Position and length only: a payload is never printed. */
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
         * Whether `b[from until to]` is well-formed UTF-8 (the Unicode Standard's Table 3-7): the
         * second byte's range depends on the lead byte, which rules out overlong forms (`C0`,
         * `C1`, `E0 80..9F`, `F0 80..8F`), surrogates (`ED A0..BF`) and code points above
         * U+10FFFF (`F4 90..BF`, and leads `F5`..`FF`).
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
