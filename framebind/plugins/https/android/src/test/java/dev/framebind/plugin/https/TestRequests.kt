package dev.framebind.plugin.https

import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import org.junit.Assert.assertEquals

internal val VECTOR_HOSTS = setOf("api.example.com", "api.example.com:8443")

internal val REFUSED = PluginAnswer.Error(6, "request refused")

internal val TAKEN = PluginAnswer.Reply(ByteArray(0))

/**
 * Written from the header of `wire-vectors.txt`, not from the code under test. [rawHost] replaces
 * the host's bytes, [trailing] follows the body.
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

    fun posting(bytes: ByteArray) = copy(
        method = 1,
        headers = headers + ("Content-Type" to "application/json"),
        body = bytes,
    )
}

internal class Outcome(val answer: PluginAnswer?, val connector: FakeConnector)

internal fun send(request: TestRequest, hosts: Set<String> = VECTOR_HOSTS): Outcome {
    val connector = FakeConnector()
    val answer = answerOf(HttpsPlugin(hosts, connector), request.encode())
    return Outcome(answer, connector)
}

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

/** Checked at the answer, before the bridge's own wipe. */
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

internal fun assertRefused(case: String, request: TestRequest, hosts: Set<String> = VECTOR_HOSTS) {
    val outcome = send(request, hosts)
    assertEquals(case, REFUSED, outcome.answer)
    assertEquals(case, 0, outcome.connector.asked)
}

internal fun assertTaken(case: String, request: TestRequest, hosts: Set<String> = VECTOR_HOSTS) {
    val outcome = send(request, hosts)
    assertEquals(case, TAKEN, outcome.answer)
    assertEquals(case, 1, outcome.connector.asked)
}
