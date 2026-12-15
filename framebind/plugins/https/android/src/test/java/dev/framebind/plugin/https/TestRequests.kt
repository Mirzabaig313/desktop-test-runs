package dev.framebind.plugin.https

import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import org.junit.Assert.assertEquals

/** The allowed hosts of the vectors' default configuration. */
internal val VECTOR_HOSTS = setOf("api.example.com", "api.example.com:8443")

/** The answer of a refused request: code 6 and its fixed message. */
internal val REFUSED = PluginAnswer.Error(6, "request refused")

/** The answer of a request the fake connector took: an empty reply. */
internal val TAKEN = PluginAnswer.Reply(ByteArray(0))

/**
 * A SEND request as the test states it, written by [encode] from the header of
 * `wire-vectors.txt`, not from the code under test. The defaults are a GET of
 * `https://api.example.com/` with the vectors' default limits, which the plugin accepts; a
 * refusal test changes one field. [rawHost] replaces the host's UTF-8 bytes, and [trailing] is
 * written after the body.
 */
internal data class TestRequest(
    val version: Int = 1,
    val host: String = "api.example.com",
    val rawHost: ByteArray? = null,
    val port: Long = 443,
    val method: Int = 0,
    val path: String = "/",
    val headers: List<Pair<String, String>> = emptyList(),
    val kept: List<String> = emptyList(),
    val connectMs: Long = 10_000,
    val deadlineMs: Long = 30_000,
    val bodyCap: Long = 33_554_432,
    val body: ByteArray? = null,
    val trailing: ByteArray = ByteArray(0),
) {
    /** The request's bytes on the wire. */
    fun encode(): ByteArray {
        val w = MessageWriter().u8(version)
        w.bytes(rawHost ?: host.toByteArray(Charsets.UTF_8))
        w.u32(port).u8(method).str(path)
        w.listLen(headers.size)
        for ((name, value) in headers) w.str(name).bytes(value.toByteArray(Charsets.UTF_8))
        w.listLen(kept.size)
        for (name in kept) w.str(name)
        w.u32(connectMs).u32(deadlineMs).u32(bodyCap)
        if (body == null) w.none() else w.some().bytes(body)
        return w.finish() + trailing
    }

    /** A POST of [bytes] with a `Content-Type`, which the plugin accepts. */
    fun posting(bytes: ByteArray) = copy(
        method = 1,
        headers = headers + ("Content-Type" to "application/json"),
        body = bytes,
    )
}

/** What one call did: its answer and the connector it had. */
internal class Outcome(val answer: PluginAnswer?, val connector: FakeConnector)

/** Sends [request] to a plugin allowing [hosts], with a fake connector. */
internal fun send(request: TestRequest, hosts: Set<String> = VECTOR_HOSTS): Outcome {
    val connector = FakeConnector()
    val answer = answerOf(HttpsPlugin(hosts, connector), request.encode())
    return Outcome(answer, connector)
}

/** Runs one call of [method] with [payload] on [plugin], as the bridge does; its answer. */
internal fun answerOf(
    plugin: HttpsPlugin,
    payload: ByteArray,
    method: Int = HttpsPlugin.SEND,
): PluginAnswer? {
    var answer: PluginAnswer? = null
    val call = PluginTesting.forTest(plugin, 1, method, payload) { answer = it }
    PluginTesting.runOnCall(plugin, call)
    return answer
}

/**
 * Runs one call of [method] with [payload] on [plugin]; whether the payload was all zero when the
 * call was answered, which comes before the bridge's own wipe of it.
 */
internal fun payloadWipedAtAnswer(
    plugin: HttpsPlugin,
    payload: ByteArray,
    method: Int = HttpsPlugin.SEND,
): Boolean {
    var wiped: Boolean? = null
    val call = PluginTesting.forTest(plugin, 1, method, payload) {
        wiped = payload.all { it == 0.toByte() }
    }
    PluginTesting.runOnCall(plugin, call)
    return wiped ?: error("the call was not answered")
}

/** Asserts that [request] is answered code 6 and never reaches the connector. */
internal fun assertRefused(case: String, request: TestRequest, hosts: Set<String> = VECTOR_HOSTS) {
    val outcome = send(request, hosts)
    assertEquals(case, REFUSED, outcome.answer)
    assertEquals(case, 0, outcome.connector.asked)
}

/** Asserts that [request] reaches the connector once. */
internal fun assertTaken(case: String, request: TestRequest, hosts: Set<String> = VECTOR_HOSTS) {
    val outcome = send(request, hosts)
    assertEquals(case, TAKEN, outcome.answer)
    assertEquals(case, 1, outcome.connector.asked)
}

/** Hex text to bytes. */
internal fun hexBytes(hex: String): ByteArray {
    require(hex.length % 2 == 0) { "odd hex" }
    return ByteArray(hex.length / 2) { hex.substring(it * 2, it * 2 + 2).toInt(16).toByte() }
}

/** Bytes to lowercase hex. */
internal fun hexText(bytes: ByteArray): String =
    bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }
