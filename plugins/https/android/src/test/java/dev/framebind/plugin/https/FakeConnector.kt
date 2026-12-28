package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginCall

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

/** Opens nothing. Copies the request inside the call and keeps its arrays to check the wipe. */
internal class FakeConnector : Connector {
    @Volatile var asked = 0
        private set

    @Volatile var seen: SeenRequest? = null
        private set

    @Volatile var lastBody: ByteArray? = null
        private set

    @Volatile var lastValues: List<ByteArray> = emptyList()
        private set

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
