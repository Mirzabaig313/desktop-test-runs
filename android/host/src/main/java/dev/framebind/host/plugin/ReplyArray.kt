package dev.framebind.host.plugin

import java.io.InputStream

/**
 * One large reply built in one array, for a plugin that reads a reply's bytes from a stream (a
 * response body, a file) and may hand on secret bytes. The caller writes a fixed-length prefix
 * with [u8], [u32] and [skip], then [readBody] reads the stream straight into the same array
 * after it, [putU32] fills a field the prefix left for later, and [take] hands the array on.
 * It knows no wire format: the HTTPS and file picker plugins write their own prefixes through
 * it (the HTTPS plugin's `ReplyBuffer`, the Kotlin twin of the Rust
 * `framebind_plugin_https::platform::ReplyWriter`).
 *
 * **Sizes.** The first array is [MIN_BUFFER_BYTES] or, when [sizeHint] is not negative, the
 * prefix plus the hint held to [cap], whichever is larger. A body longer than the array doubles
 * it, held to the prefix plus [cap]: a hint that lies, or none, costs at most one copy for each
 * doubling and never an array past the cap. When the array is full, one more byte is read before
 * any growth, so a body that ends exactly at the array's size is not copied, and a byte past the
 * cap ends the read with [End.TOO_LARGE] and no growth. The cap is counted on the bytes the
 * stream gives, never on a length the source names. [take] trims with one copy only when the
 * array is larger than the reply, since a reply decoder refuses a byte after its fields.
 *
 * **What it wipes.** Every array it lets go of is zero-filled first: the old array at each
 * growth, the larger array at the trim, and the array it holds at [wipe]. After [take] it keeps
 * no reference: the array it returns is the caller's, to hand to `PluginCall.reply` (which
 * zero-fills a sensitive call's reply once Rust has copied it) or to zero-fill itself. When
 * [allocate] throws (an `OutOfMemoryError`), it still holds its current array, and the
 * caller's [wipe] zero-fills it. It never logs, and [toString] shows lengths only.
 *
 * **What it cannot wipe.** The stream's own buffers (the platform's network and TLS buffers, a
 * content provider's pipe), any `String` the caller made from the same bytes, and the copies
 * the runtime's moving collector leaves: ART moves an array under its large-object threshold,
 * and the old copy lasts until the end of that collection. [MIN_BUFFER_BYTES] keeps the arrays
 * of the build out of reach where that threshold is 12 KiB (see its doc); a trimmed reply under
 * the threshold can still move before its receiver zero-fills it.
 *
 * Every array comes from [allocate], which must return a zero-filled array of the size asked
 * for; it is the tests' seam for checking that every array is zero-filled. It is not
 * thread-safe: one call's thread builds the reply. After [take] or [wipe] it is spent: [u8],
 * [u32], [skip], [putU32], [readBody] and [take] then throw `IllegalStateException`.
 * [End] is a public enum that callers may match exhaustively, so a new case is a breaking
 * change with a CHANGELOG entry.
 *
 * @param prefixBytes the prefix's exact length; [readBody] and [take] need all of it written.
 * @param sizeHint the body's length if the source names one (`Content-Length`, a file's size),
 *   else -1; only the first array's size depends on it.
 * @param cap the largest body, in bytes.
 * @throws IllegalArgumentException when [prefixBytes] or [cap] is negative, or together they
 *   pass [MAX_REPLY_BYTES].
 */
class ReplyArray @JvmOverloads constructor(
    val prefixBytes: Int,
    sizeHint: Long,
    val cap: Int,
    private val allocate: (Int) -> ByteArray = { ByteArray(it) },
) {
    /** The array being built; null once this reply array is spent. */
    private var array: ByteArray? = null

    /** The bytes written so far: the prefix, then the body read. */
    private var length = 0

    init {
        require(prefixBytes >= 0) { "negative prefix length" }
        require(cap >= 0) { "negative cap" }
        require(prefixBytes.toLong() + cap <= MAX_REPLY_BYTES) {
            "the prefix and the cap pass MAX_REPLY_BYTES"
        }
        array = fresh(initialSize(sizeHint))
    }

    /** The body's length so far: the bytes [readBody] has read. */
    val bodyBytes: Int get() = maxOf(0, length - prefixBytes)

    /** How a read of the body ended. */
    enum class End {
        /** The stream ended within the cap. */
        DONE,

        /** The stream had a byte past the cap. */
        TOO_LARGE,

        /** `stopped` read true before a read. */
        STOPPED,
    }

    /** One byte of the prefix, `value` in 0..255. */
    fun u8(value: Int): ReplyArray {
        require(value in 0..0xff) { "u8 out of range" }
        val a = held()
        check(length < prefixBytes) { "the prefix is full" }
        a[length++] = value.toByte()
        return this
    }

    /** A little-endian `u32` of the prefix, `value` in 0..4294967295, as the codec writes it. */
    fun u32(value: Long): ReplyArray {
        require(value in 0..0xffff_ffffL) { "u32 out of range" }
        held()
        check(length + U32_BYTES <= prefixBytes) { "the prefix is full" }
        putLe(length, value)
        length += U32_BYTES
        return this
    }

    /** Leaves `bytes` of the prefix for fields [putU32] writes once the body is read. */
    fun skip(bytes: Int): ReplyArray {
        require(bytes >= 0) { "negative skip" }
        held()
        check(length.toLong() + bytes <= prefixBytes) { "the prefix is full" }
        length += bytes
        return this
    }

    /** Writes a little-endian `u32` in place at `at`, inside the prefix. */
    fun putU32(at: Int, value: Long) {
        require(at >= 0 && at.toLong() + U32_BYTES <= prefixBytes) { "field outside the prefix" }
        require(value in 0..0xffff_ffffL) { "u32 out of range" }
        held()
        putLe(at, value)
    }

    /**
     * Reads [stream] to its end into the array after the prefix, checking [stopped] before each
     * read. Leaves the stream open: the caller closes it. On [End.TOO_LARGE] and [End.STOPPED]
     * the caller calls [wipe].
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
            // Full: one byte tells the end of the body from more of it, before any growth.
            val next = stream.read()
            if (next < 0) return End.DONE
            if (length == limit) return End.TOO_LARGE
            grow(limit)
            held()[length++] = next.toByte()
        }
    }

    /**
     * The finished reply, exactly its length: the array itself when it is full, else a trimmed
     * copy, with the larger array zero-filled. It keeps no reference to it and is spent.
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

    /** Zero-fills the array and lets it go: every end but a reply taken. It is spent then. */
    fun wipe() {
        array?.fill(0)
        array = null
    }

    /** Lengths only: a reply is never printed. */
    override fun toString(): String = "ReplyArray(prefix=$prefixBytes, body=$bodyBytes)"

    private fun held(): ByteArray = checkNotNull(array) { "the reply array is spent" }

    /**
     * A larger array, the old one copied in and then zero-filled. It runs only on a full array
     * below the limit, so doubling always makes room for the next byte. The order (allocate,
     * copy, fill, swap) leaves the old array held when [allocate] throws.
     */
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
         * The smallest array a reply is built in, 16 KiB. ART puts a primitive array of at
         * least its large-object threshold in its large-object space, which
         * the collector never moves, so a reply in such an array leaves no moved copy behind
         * while it is built. In ART's sources (read 2026-12-20) the threshold is 12 KiB on AOSP
         * main (`kMinLargeObjectThreshold = 12 * KB`), and three pages on `android14-release`:
         * 12 KiB with 4 KiB pages, 48 KiB with 16 KiB pages. So the floor holds on a device
         * with 4 KiB pages, and on one with 16 KiB pages whose ART has the 12 KiB threshold;
         * where the threshold is 48 KiB, an array under that may move. Which ART a phone runs
         * (ART updates as a Mainline module) was not checked on a phone.
         */
        const val MIN_BUFFER_BYTES = 16_384

        /**
         * The largest prefix plus cap, 2,147,483,639 bytes (`Int.MAX_VALUE - 8`): most VMs
         * allocate no longer array. A larger pair is refused at construction.
         */
        const val MAX_REPLY_BYTES = 2_147_483_639

        private const val U32_BYTES = 4
    }
}
