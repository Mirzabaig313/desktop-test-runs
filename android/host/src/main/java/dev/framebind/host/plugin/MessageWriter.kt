package dev.framebind.host.plugin

/**
 * Builds one plugin message, the Kotlin twin of Rust's `framebind_core::plugin::Writer`.
 * Little-endian throughout: `u8`, `u32`, `u64`, `i64` and `f64` (IEEE 754 bits) are fixed
 * width; `bool` is one byte; `bytes` and `str` (UTF-8) are a `u32` length, then the data; a
 * list is a `u32` count, then its items; an option is a tag byte, 0 ([none]) or 1 ([some],
 * the value follows). The message carries no types: the reader reads fields in the order
 * they were written. `plugins/codec-vectors.txt` keeps both codecs identical.
 *
 * Each method returns this writer, so calls chain: `MessageWriter().u32(1).str("a").finish()`.
 *
 * The buffer is zero-filled whenever it is replaced and once [finish] has copied it out, so a
 * secret written with [bytes] leaves no copy behind but the array [finish] returns, which the
 * caller wipes. Use [bytes], never [str], for a secret: a `String` cannot be wiped.
 */
class MessageWriter {
    private var buf = ByteArray(64)
    private var len = 0

    /** `v` in 0..255. */
    fun u8(v: Int): MessageWriter {
        require(v in 0..0xff) { "u8 out of range" }
        reserve(1)
        buf[len++] = v.toByte()
        return this
    }

    /** `v` in 0..4294967295. */
    fun u32(v: Long): MessageWriter {
        require(v in 0..0xffff_ffffL) { "u32 out of range" }
        putLe(v, 4)
        return this
    }

    /**
     * A `u64` carried in a `Long`: its bit pattern is written, so a negative `Long` is above
     * 2^63.
     */
    fun u64(v: Long): MessageWriter {
        putLe(v, 8)
        return this
    }

    fun i64(v: Long): MessageWriter {
        putLe(v, 8)
        return this
    }

    /** The raw bits: a NaN keeps its payload, -0.0 its sign. */
    fun f64(v: Double): MessageWriter {
        putLe(v.toRawBits(), 8)
        return this
    }

    fun bool(v: Boolean): MessageWriter = u8(if (v) 1 else 0)

    /** The length, then the data, copied: the caller still owns (and wipes) `v`. */
    fun bytes(v: ByteArray): MessageWriter {
        // One regrowth for the length and the data.
        reserve(4 + v.size)
        u32(v.size.toLong())
        System.arraycopy(v, 0, buf, len, v.size)
        len += v.size
        return this
    }

    /** UTF-8. Not for secrets (see the class doc). A lone surrogate is written as `?`. */
    fun str(v: String): MessageWriter = bytes(v.toByteArray(Charsets.UTF_8))

    /** A list's count; the caller writes the `n` items after it. */
    fun listLen(n: Int): MessageWriter {
        require(n >= 0) { "negative list count" }
        return u32(n.toLong())
    }

    /** An absent option. */
    fun none(): MessageWriter = u8(0)

    /** A present option; the caller writes the value after it. */
    fun some(): MessageWriter = u8(1)

    /** The message, exactly its length. The writer is empty afterwards and may be reused. */
    fun finish(): ByteArray {
        val out = buf.copyOf(len)
        buf.fill(0)
        len = 0
        return out
    }

    /** Length only: a payload is never printed. */
    override fun toString(): String = "MessageWriter(len=$len)"

    private fun putLe(v: Long, width: Int) {
        reserve(width)
        for (i in 0 until width) buf[len + i] = (v ushr (8 * i)).toByte()
        len += width
    }

    /** Room for `more` bytes; the old buffer is wiped once copied. */
    private fun reserve(more: Int) {
        if (buf.size - len >= more) return
        val need = len.toLong() + more
        // An array cannot be longer than Int.MAX_VALUE - 8 on most VMs; nor can a message.
        check(need <= Int.MAX_VALUE - 8) { "plugin message over 2 GiB" }
        val grown = ByteArray(maxOf(need, minOf(buf.size.toLong() * 2, Int.MAX_VALUE - 8L)).toInt())
        System.arraycopy(buf, 0, grown, 0, len)
        buf.fill(0)
        buf = grown
    }
}
