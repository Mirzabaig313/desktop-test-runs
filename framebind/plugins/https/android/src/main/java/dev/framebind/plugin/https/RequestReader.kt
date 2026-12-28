package dev.framebind.plugin.https

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader

internal enum class HttpsMethod(val wire: Int) {
    GET(0),
    POST(1),
    PUT(2),
    PATCH(3),
    DELETE(4),
    ;

    companion object {
        fun ofWire(byte: Int): HttpsMethod? = entries.firstOrNull { it.wire == byte }
    }
}

internal class RequestHeader(val name: String, val value: ByteArray) {
    override fun toString(): String = "RequestHeader(len=${value.size})"
}

/**
 * A SEND request. The `u32` fields are `Long`s, so a large value cannot wrap before it is checked.
 * [wipe] zero-fills the header values and body.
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
    /** The `String`s cannot be wiped. */
    fun wipe() = wipeParts(headers, body)

    override fun toString(): String =
        "HttpsRequest(method=$method, hostLen=${host.length}, pathLen=${path.length}, " +
            "headers=${headers.size}, kept=${kept.size}, bodyLen=${body?.size})"
}

private fun wipeParts(headers: List<RequestHeader>, body: ByteArray?) {
    for (header in headers) header.value.fill(0)
    body?.fill(0)
}

/** Carries nothing of the request and no stack trace. */
internal class RequestRefusal : Exception("request refused", null, false, false)

/**
 * Reads a SEND request. The payload is hostile input. A header or kept list over its limit is
 * refused from its count, before an item is read. All other checks are [RequestCheck]'s.
 */
internal object RequestReader {
    const val VERSION = 1

    private const val MIN_HEADER_BYTES = 8

    private const val MIN_KEPT_BYTES = 4

    /**
     * Header values and body are copies, zero-filled if anything is thrown. [payload] is the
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
