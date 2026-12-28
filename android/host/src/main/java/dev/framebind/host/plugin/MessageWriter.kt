package dev.framebind.host.plugin

/**
 * Builds a plugin message. The twin of Rust's `framebind_core::plugin::Writer`. The calls chain:
 * `MessageWriter().u32(1).str("a").finish()`.
 *
 * Numbers are little-endian. `bool` is one byte. `bytes` and `str` are a `u32` length and the data.
 * A list is a `u32` count and its items. An option is a byte, 0 ([none]) or 1 ([some]), and the
 * value. The message holds no types, so the reader has to read the same fields in the same order.
 *
 * The buffer is overwritten with zeros when it grows and after [finish]. Write a secret with
 * [bytes] and not with [str], since a `String` cannot be wiped, and wipe the array from [finish].
 */
class MessageWriter {
    private var buf = ByteArray(64)
    private var len = 0

    /** [v] is 0 to 255. */
    fun u8(v: Int): MessageWriter {
        require(v in 0..0xff) { "u8 out of range" }
        reserve(1)
        buf[len++] = v.toByte()
        return this
    }

    /** [v] is 0 to 4294967295. */
    fun u32(v: Long): MessageWriter {
        require(v in 0..0xffff_ffffL) { "u32 out of range" }
        putLe(v, 4)
        return this
    }

    /** Writes the bits of [v], so a negative `Long` stands for a value from 2^63 on. */
    fun u64(v: Long): MessageWriter {
        putLe(v, 8)
        return this
    }

    fun i64(v: Long): MessageWriter {
        putLe(v, 8)
        return this
    }

    /** Keeps the bits of a NaN and the sign of -0.0. */
    fun f64(v: Double): MessageWriter {
        putLe(v.toRawBits(), 8)
        return this
    }

    fun bool(v: Boolean): MessageWriter = u8(if (v) 1 else 0)

    /** Copies [v], which stays the caller's to wipe. */
    fun bytes(v: ByteArray): MessageWriter {
        // One growth for both the length and the data.
        reserve(4 + v.size)
        u32(v.size.toLong())
        System.arraycopy(v, 0, buf, len, v.size)
        len += v.size
        return this
    }

    /** UTF-8, not for secrets. A lone surrogate is written as `?`. */
    fun str(v: String): MessageWriter = bytes(v.toByteArray(Charsets.UTF_8))

    /** The count of a list. Write its [n] items next. */
    fun listLen(n: Int): MessageWriter {
        require(n >= 0) { "negative list count" }
        return u32(n.toLong())
    }

    /** An absent option. */
    fun none(): MessageWriter = u8(0)

    /** A present option. Write its value next. */
    fun some(): MessageWriter = u8(1)

    /** The finished message. The writer is empty afterwards and can be used again. */
    fun finish(): ByteArray {
        val out = buf.copyOf(len)
        buf.fill(0)
        len = 0
        return out
    }

    /** Never the bytes. */
    override fun toString(): String = "MessageWriter(len=$len)"

    private fun putLe(v: Long, width: Int) {
        reserve(width)
        for (i in 0 until width) buf[len + i] = (v ushr (8 * i)).toByte()
        len += width
    }

    private fun reserve(more: Int) {
        if (buf.size - len >= more) return
        val need = len.toLong() + more
        // The longest array that most VMs allocate.
        check(need <= Int.MAX_VALUE - 8) { "plugin message over 2 GiB" }
        val grown = ByteArray(maxOf(need, minOf(buf.size.toLong() * 2, Int.MAX_VALUE - 8L)).toInt())
        System.arraycopy(buf, 0, grown, 0, len)
        buf.fill(0)
        buf = grown
    }
}
