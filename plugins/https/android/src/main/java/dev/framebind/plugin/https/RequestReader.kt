package dev.framebind.plugin.https

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader

/** An HTTP method the plugin sends, with its byte on the wire; the Rust twin is `Method`. */
internal enum class HttpsMethod(val wire: Int) {
    GET(0),
    POST(1),
    PUT(2),
    PATCH(3),
    DELETE(4),
    ;

    companion object {
        /** The method of wire byte [byte], or null for a byte above 4. */
        fun ofWire(byte: Int): HttpsMethod? = entries.firstOrNull { it.wire == byte }
    }
}

/** One request header: the name as the app gave it and the value's bytes, wiped by its request. */
internal class RequestHeader(val name: String, val value: ByteArray) {
    /** The value's length only. */
    override fun toString(): String = "RequestHeader(len=${value.size})"
}

/**
 * One SEND request as read from the wire, the fields of `wire-vectors.txt`'s header. The `u32`
 * fields stay `Long`s, so a value over `Int.MAX_VALUE` cannot wrap before [RequestCheck] reads
 * it. The host is lower-cased in ASCII as it is read. Each call owns its request; no field of the
 * plugin holds one, and [wipe] zero-fills its header values and body.
 */
internal class HttpsRequest(
    val host: String,
    val port: Long,
    val method: HttpsMethod,
    val path: String,
    val headers: List<RequestHeader>,
    val kept: List<String>,
    val connectTimeoutMs: Long,
    val deadlineMs: Long,
    val maxBodyBytes: Long,
    val body: ByteArray?,
) {
    /** Zero-fills the header values and the body; the `String`s cannot be wiped. */
    fun wipe() = wipeParts(headers, body)

    /** The method, the host's and path's lengths, the counts and the body's length only. */
    override fun toString(): String =
        "HttpsRequest(method=$method, hostLen=${host.length}, pathLen=${path.length}, " +
            "headers=${headers.size}, kept=${kept.size}, bodyLen=${body?.size})"
}

/** Zero-fills [headers]' values and [body]. */
private fun wipeParts(headers: List<RequestHeader>, body: ByteArray?) {
    for (header in headers) header.value.fill(0)
    body?.fill(0)
}

/**
 * A request this half refuses before any I/O: the plugin answers it [HttpsErrorCode.REFUSED].
 * Carries no byte of the request and no stack trace.
 */
internal class RequestRefusal : Exception("request refused", null, false, false)

/**
 * Reads a SEND request in the layout of `plugins/https/wire-vectors.txt`, the twin of the Rust
 * half's encoder (`wire.rs`, `encode`). The payload is hostile input: a version other than
 * [VERSION], a method byte above 4, a message that ends early, holds bad UTF-8 or a forged count,
 * or has bytes after the body, is a [RequestRefusal]. A header list over
 * [HttpsPlugin.MAX_HEADERS] or a kept list over [HttpsPlugin.MAX_KEPT_HEADERS] is refused from its
 * count, before an item is read. Every other check is [RequestCheck]'s.
 */
internal object RequestReader {
    /** The version byte that starts every message of the wire. */
    const val VERSION = 1

    /** The smallest encoded header: an empty name and an empty value, two lengths. */
    private const val MIN_HEADER_BYTES = 8

    /** The smallest encoded kept name: an empty `str`, one length. */
    private const val MIN_KEPT_BYTES = 4

    /**
     * The request in [payload], or a [RequestRefusal]. The header values and the body are
     * copies, which are zero-filled before anything thrown leaves; [payload] itself is the
     * caller's to wipe.
     */
    fun read(payload: ByteArray): HttpsRequest {
        val r = MessageReader(payload)
        val headers = ArrayList<RequestHeader>()
        var body: ByteArray? = null
        var read = false
        try {
            if (r.u8() != VERSION) throw RequestRefusal()
            val host = HostGrammar.lowerAscii(r.str())
            val port = r.u32()
            val method = HttpsMethod.ofWire(r.u8()) ?: throw RequestRefusal()
            val path = r.str()
            readHeaders(r, headers)
            val kept = readKept(r)
            val connectTimeoutMs = r.u32()
            val deadlineMs = r.u32()
            val maxBodyBytes = r.u32()
            if (r.option()) body = r.bytes()
            r.finish()
            val request = HttpsRequest(
                host, port, method, path, headers, kept,
                connectTimeoutMs, deadlineMs, maxBodyBytes, body,
            )
            read = true
            return request
        } catch (e: DecodeException) {
            throw RequestRefusal()
        } finally {
            // Every path but a read request wipes the copies, whatever was thrown; a throwable
            // other than a DecodeException, a VirtualMachineError included, leaves unchanged.
            if (!read) wipeParts(headers, body)
        }
    }

    private fun readHeaders(r: MessageReader, into: MutableList<RequestHeader>) {
        val count = r.listLen(MIN_HEADER_BYTES)
        if (count > HttpsPlugin.MAX_HEADERS) throw RequestRefusal()
        repeat(count) { into += RequestHeader(r.str(), r.bytes()) }
    }

    private fun readKept(r: MessageReader): List<String> {
        val count = r.listLen(MIN_KEPT_BYTES)
        if (count > HttpsPlugin.MAX_KEPT_HEADERS) throw RequestRefusal()
        return List(count) { r.str() }
    }
}
