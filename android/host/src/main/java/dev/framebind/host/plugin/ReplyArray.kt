package dev.framebind.host.plugin

import java.io.InputStream

/**
 * Builds one large reply in a single array, for a plugin that reads the bytes from a stream and may
 * handle secrets. Write the prefix with [u8], [u32] and [skip], then call [readBody], fill the
 * skipped fields with [putU32] and get the reply from [take].
 *
 * The array starts at [sizeHint] or [MIN_BUFFER_BYTES] and doubles as needed, never past the prefix
 * plus [cap]. The cap counts the bytes that the stream gives, so a wrong hint costs copies and
 * nothing else.
 *
 * Every array that is replaced is overwritten with zeros first, and so is the current one at
 * [wipe]. Call [wipe] whenever you do not call [take], also after an `OutOfMemoryError`. The array
 * from [take] is yours to wipe. `PluginCall.reply` does it for a sensitive call. Out of reach are
 * the stream's own buffers, a `String` made from the same bytes, and copies that the garbage
 * collector leaves when it moves an array.
 *
 * Not thread-safe. After [take] or [wipe] every function that uses the array throws
 * `IllegalStateException`.
 *
 * @param prefixBytes the exact length of the prefix. [readBody] and [take] need all of it written.
 * @param sizeHint the length of the body if the source names one, else -1.
 * @param cap the largest body, in bytes.
 * @param allocate makes a zero-filled array of the given size. Replaced by tests.
 * @throws IllegalArgumentException when [prefixBytes] or [cap] is negative, or together they are
 *     over [MAX_REPLY_BYTES].
 */
class ReplyArray @JvmOverloads constructor(
    val prefixBytes: Int,
    sizeHint: Long,
    val cap: Int,
    private val allocate: (Int) -> ByteArray = { ByteArray(it) },
) {
    /** Null after [take] or [wipe]. */
    private var array: ByteArray? = null

    /** The bytes written: the prefix, then the body. */
    private var length = 0

    init {
        require(prefixBytes >= 0) { "negative prefix length" }
        require(cap >= 0) { "negative cap" }
        require(prefixBytes.toLong() + cap <= MAX_REPLY_BYTES) {
            "the prefix and the cap pass MAX_REPLY_BYTES"
        }
        array = fresh(initialSize(sizeHint))
    }

    /** The bytes of the body read so far. */
    val bodyBytes: Int get() = maxOf(0, length - prefixBytes)

    /** How [readBody] ended. */
    enum class End {
        /** The stream ended within the cap. */
        DONE,

        /** The stream holds more than the cap. */
        TOO_LARGE,

        /** `stopped` returned true. */
        STOPPED,
    }

    /** Writes one byte of the prefix. [value] is 0 to 255. */
    fun u8(value: Int): ReplyArray {
        require(value in 0..0xff) { "u8 out of range" }
        val a = held()
        check(length < prefixBytes) { "the prefix is full" }
        a[length++] = value.toByte()
        return this
    }

    /** Writes a little-endian `u32` of the prefix. [value] is 0 to 4294967295. */
    fun u32(value: Long): ReplyArray {
        require(value in 0..0xffff_ffffL) { "u32 out of range" }
        held()
        check(length + U32_BYTES <= prefixBytes) { "the prefix is full" }
        putLe(length, value)
        length += U32_BYTES
        return this
    }

    /** Leaves [bytes] of the prefix for a later [putU32]. */
    fun skip(bytes: Int): ReplyArray {
        require(bytes >= 0) { "negative skip" }
        held()
        check(length.toLong() + bytes <= prefixBytes) { "the prefix is full" }
        length += bytes
        return this
    }

    /** Writes a little-endian `u32` at [at], inside the prefix. */
    fun putU32(at: Int, value: Long) {
        require(at >= 0 && at.toLong() + U32_BYTES <= prefixBytes) { "field outside the prefix" }
        require(value in 0..0xffff_ffffL) { "u32 out of range" }
        held()
        putLe(at, value)
    }

    /**
     * Reads [stream] to its end, and asks [stopped] before each read. Does not close the stream.
     * Call [wipe] unless it returns [End.DONE].
     */
    @JvmOverloads
    fun readBody(stream: InputStream, stopped: () -> Boolean = { false }): End {
        held()
        check(length >= prefixBytes) { "the prefix is not written" }
        val limit = prefixBytes + cap
        while (true) {
            if (stopped()) return End.STOPPED
            val a = held()
            val room = minOf(a.size, limit) - length
            if (room > 0) {
                val read = stream.read(a, length, room)
                if (read < 0) return End.DONE
                length += read
                continue
            }
            // Full. One more byte tells whether the body goes on, before the array grows for
            // nothing.
            val next = stream.read()
            if (next < 0) return End.DONE
            if (length == limit) return End.TOO_LARGE
            grow(limit)
            held()[length++] = next.toByte()
        }
    }

    /**
     * The finished reply, exactly as long as what was written. Trims with one copy when the array
     * is larger.
     */
    fun take(): ByteArray {
        val a = held()
        check(length >= prefixBytes) { "the prefix is not written" }
        if (a.size == length) {
            array = null
            return a
        }
        val reply = fresh(length)
        System.arraycopy(a, 0, reply, 0, length)
        a.fill(0)
        array = null
        return reply
    }

    /** Overwrites the array with zeros and lets it go. */
    fun wipe() {
        array?.fill(0)
        array = null
    }

    /** Lengths only, never the bytes. */
    override fun toString(): String = "ReplyArray(prefix=$prefixBytes, body=$bodyBytes)"

    private fun held(): ByteArray = checkNotNull(array) { "the reply array is spent" }

    /** The old array is still held when [allocate] throws, so that [wipe] finds it. */
    private fun grow(limit: Int) {
        val old = held()
        val larger = fresh(minOf(old.size * 2L, limit.toLong()).toInt())
        System.arraycopy(old, 0, larger, 0, length)
        old.fill(0)
        array = larger
    }

    private fun fresh(size: Int): ByteArray {
        val a = allocate(size)
        check(a.size == size) { "allocate returned an array of another size" }
        return a
    }

    private fun putLe(at: Int, value: Long) {
        val a = held()
        for (i in 0 until U32_BYTES) a[at + i] = (value ushr (8 * i)).toByte()
    }

    private fun initialSize(sizeHint: Long): Int {
        val expected = if (sizeHint < 0) 0 else minOf(sizeHint, cap.toLong()).toInt()
        return maxOf(MIN_BUFFER_BYTES, prefixBytes + expected)
    }

    companion object {
        /**
         * 16 KiB. Android's garbage collector does not move arrays above a threshold, so they leave
         * no stray copies. It is 12 KiB, but can be 48 KiB on Android 14 with 16 KiB pages. A
         * smaller array may still be copied there. Not checked on a phone.
         */
        const val MIN_BUFFER_BYTES = 16_384

        /** `Int.MAX_VALUE - 8`, the longest array that most VMs allocate. */
        const val MAX_REPLY_BYTES = 2_147_483_639

        private const val U32_BYTES = 4
    }
}
