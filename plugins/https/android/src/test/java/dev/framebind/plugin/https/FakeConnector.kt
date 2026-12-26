package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginCall

/** A request as [FakeConnector] saw it: copies of its fields, taken inside the call. */
internal data class SeenRequest(
    val host: String,
    val port: Long,
    val method: HttpsMethod,
    val path: String,
    val headers: List<Pair<String, String>>,
    val kept: List<String>,
    val connectMs: Long,
    val deadlineMs: Long,
    val bodyCap: Long,
    val body: List<Byte>?,
)

/**
 * A [Connector] that opens nothing: it counts the requests it is asked to send, copies the last
 * one's fields, records whether the call's payload was already zero-filled, keeps the last
 * header value and body arrays to check their wipe, and answers with an empty reply.
 */
internal class FakeConnector : Connector {
    @Volatile var asked = 0
        private set

    @Volatile var seen: SeenRequest? = null
        private set

    /** The last request's own body array, which the plugin zero-fills after [send] returns. */
    @Volatile var lastBody: ByteArray? = null
        private set

    /** The last request's own header value arrays, which the plugin zero-fills too. */
    @Volatile var lastValues: List<ByteArray> = emptyList()
        private set

    /** Whether the last call's payload was all zero when [send] ran. */
    @Volatile var payloadWipedAtSend: Boolean? = null
        private set

    override fun send(request: HttpsRequest, call: PluginCall) {
        asked++
        seen = SeenRequest(
            host = request.host,
            port = request.port,
            method = request.method,
            path = request.path,
            headers = request.headers.map { it.name to String(it.value, Charsets.UTF_8) },
            kept = request.kept.toList(),
            connectMs = request.connectTimeoutMs,
            deadlineMs = request.deadlineMs,
            bodyCap = request.maxBodyBytes,
            body = request.body?.toList(),
        )
        lastBody = request.body
        lastValues = request.headers.map { it.value }
        payloadWipedAtSend = call.payload.all { it == 0.toByte() }
        call.reply()
    }
}
