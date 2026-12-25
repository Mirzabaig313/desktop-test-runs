package dev.framebind.plugin.https

import dev.framebind.host.plugin.WireVectors
import dev.framebind.host.plugin.WireVectors.hexBytes
import dev.framebind.host.plugin.WireVectors.hexText
import java.io.ByteArrayInputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every line of `plugins/https/wire-vectors.txt`, the file the Rust half's tests read too (read
 * through `:host`'s [WireVectors], from the path `android/gradle/wire-vectors.gradle.kts`
 * gives). Each request the line's comment states is written by the reference [TestRequest] and
 * must give the line's hex, which anchors the encoder the refusal tests use; then the plugin
 * reads the line's bytes, accepts them under the line's configuration, and hands the connector
 * those fields. Each `reply-` line's reply, as its comment states it, is written by this half's
 * [ReplyBuffer] and must give the line's bytes. Each `unsent-` line's request is written by
 * [TestRequest] and must give the line's hex; the plugin reads the line's bytes and answers code
 * 6 before any connection. The `refused-` lines are replies a reader refuses; this half never
 * reads a reply, so they are counted here and skipped.
 */
class WireVectorsTest {
    private val all: List<Pair<String, String>> by lazy {
        WireVectors.text().lines()
            .filter { it.isNotEmpty() && !it.startsWith("#") }
            .map {
                val parts = it.split(" => ")
                require(parts.size == 2) { "bad vector line" }
                parts[0] to parts[1]
            }
    }

    private val lines: List<Pair<String, String>> by lazy {
        all.filter { it.first.startsWith(REQUEST_PREFIX) }
    }

    private val replies: List<Pair<String, String>> by lazy {
        all.filter { it.first.startsWith(REPLY_PREFIX) }
    }

    private val unsent: List<Pair<String, String>> by lazy {
        all.filter { it.first.startsWith(UNSENT_PREFIX) }
    }

    @Test
    fun everyRequestLineIsOneThisTestStates() {
        val names = lines.map { it.first }
        assertEquals(EXPECTED.keys, names.toSet())
        assertEquals(names.size, names.toSet().size)
    }

    @Test
    fun theOtherLinesAreRefusedReplies() {
        val kinds = listOf(REQUEST_PREFIX, REPLY_PREFIX, UNSENT_PREFIX)
        val others = all.map { it.first }.filter { name -> kinds.none { name.startsWith(it) } }
        assertTrue(others.all { it.startsWith("refused-") })
        assertEquals(all.size, lines.size + replies.size + unsent.size + others.size)
    }

    @Test
    fun everyUnsentLineIsOneThisTestStates() {
        val names = unsent.map { it.first }
        assertEquals(UNSENT.keys, names.toSet())
        assertEquals(names.size, names.toSet().size)
    }

    @Test
    fun everyUnsentVectorIsRefusedBeforeAnyConnection() {
        for ((name, hex) in unsent) {
            assertEquals(name, hex, hexText(UNSENT.getValue(name).encode()))
            val connector = FakeConnector()
            val plugin = HttpsPlugin(VECTOR_HOSTS, connector)
            assertEquals(name, REFUSED, answerOf(plugin, hexBytes(hex)))
            assertEquals(name, 0, connector.asked)
        }
    }

    @Test
    fun everyReplyLineIsOneThisTestStates() {
        val names = replies.map { it.first }
        assertEquals(REPLIES.keys, names.toSet())
        assertEquals(names.size, names.toSet().size)
    }

    @Test
    fun eachReplyVectorEncodesToItsHex() {
        for ((name, hex) in replies) {
            val reply = REPLIES.getValue(name)
            val buffer = ReplyBuffer(
                reply.status, reply.kept, reply.body.size.toLong(), reply.cap, ::ByteArray,
            )
            check(buffer.readBody(ByteArrayInputStream(reply.body)))
            val expected = if (name.endsWith(FILLED_SUFFIX)) {
                hexBytes(hex) + ByteArray(reply.body.size) { FILL }
            } else {
                hexBytes(hex)
            }
            assertEquals(name, hexText(expected), hexText(buffer.take()))
        }
    }

    @Test
    fun theReferenceEncoderGivesEveryLinesHex() {
        for ((name, hex) in lines) {
            val vector = EXPECTED.getValue(name)
            assertEquals(name, hex, hexText(vector.request.encode()))
        }
    }

    @Test
    fun everyRequestVectorDecodesToItsFields() {
        for ((name, hex) in lines) {
            val vector = EXPECTED.getValue(name)
            val outcome = send(vector.request, vector.hosts)
            assertEquals(name, 1, outcome.connector.asked)
            assertEquals(name, vector.fields, outcome.connector.seen)
            // The same bytes from the file, not from the encoder.
            val connector = FakeConnector()
            val plugin = HttpsPlugin(vector.hosts, connector)
            assertEquals(name, TAKEN, answerOf(plugin, hexBytes(hex)))
            assertEquals(name, vector.fields, connector.seen)
        }
    }

    @Test
    fun theMethodBytesAreThoseOfTheHeader() {
        assertEquals(0, HttpsPlugin.SEND)
        assertEquals(
            listOf(0, 1, 2, 3, 4),
            listOf(
                HttpsMethod.GET, HttpsMethod.POST, HttpsMethod.PUT, HttpsMethod.PATCH,
                HttpsMethod.DELETE,
            ).map { it.wire },
        )
    }

    /** One line: the request its comment states, its configuration, and the fields read. */
    private class Vector(val request: TestRequest, val hosts: Set<String>, val fields: SeenRequest)

    /** One reply line: the reply its comment states, under its request's body cap. */
    private class Reply(
        val status: Int,
        val kept: List<String?> = emptyList(),
        val body: ByteArray = ByteArray(0),
        val cap: Int = 33_554_432,
    )

    private companion object {
        const val REQUEST_PREFIX = "request-"
        const val REPLY_PREFIX = "reply-"
        const val UNSENT_PREFIX = "unsent-"

        /** Every `unsent-` line's request: a GET under the default configuration. */
        val UNSENT: Map<String, TestRequest> = mapOf(
            "unsent-dot-dot" to TestRequest(path = "/v1/../admin"),
            "unsent-dot" to TestRequest(path = "/v1/./items"),
            "unsent-encoded-dot-dot" to TestRequest(path = "/v1/%2e%2e/admin"),
            "unsent-mixed-case-dot-dot" to TestRequest(path = "/v1/.%2E/admin"),
            "unsent-encoded-dot-last" to TestRequest(path = "/v1/%2E"),
            "unsent-dot-dot-before-query" to TestRequest(path = "/v1/..?x=1"),
            "unsent-expect" to
                TestRequest(path = "/a", headers = listOf("Expect" to "100-continue")),
        )

        /** A `-filled` line's hex stops after the body's length; the body is this byte. */
        const val FILLED_SUFFIX = "-filled"
        const val FILL = 0x61.toByte()

        /** Every `reply-` line, as its comment states it. */
        val REPLIES: Map<String, Reply> = mapOf(
            "reply-ok-json" to Reply(200, body = "{\"ok\":true}".toByteArray()),
            "reply-kept-headers" to Reply(429, listOf("120", null)),
            "reply-kept-empty-value" to Reply(304, listOf("")),
            "reply-kept-value-at-cap" to Reply(200, listOf("a".repeat(1_024))),
            "reply-status-100" to Reply(100),
            "reply-status-599" to Reply(599),
            "reply-body-at-cap-filled" to
                Reply(200, body = ByteArray(1_024) { FILL }, cap = 1_024),
            "reply-kept-value-with-tab" to Reply(200, listOf("a\tb ~")),
        )

        fun seen(
            method: HttpsMethod,
            path: String,
            port: Long = 443,
            headers: List<Pair<String, String>> = emptyList(),
            kept: List<String> = emptyList(),
            limits: Triple<Long, Long, Long> = Triple(10_000, 30_000, 33_554_432),
            body: ByteArray? = null,
        ) = SeenRequest(
            "api.example.com", port, method, path, headers, kept,
            limits.first, limits.second, limits.third, body?.toList(),
        )

        fun vector(request: TestRequest, fields: SeenRequest, hosts: Set<String> = VECTOR_HOSTS) =
            Vector(request, hosts, fields)

        val JSON_HEADERS = listOf(
            "Authorization" to "Bearer abc123",
            "Content-Type" to "application/json",
        )
        val TEXT_HEADER = listOf("Content-Type" to "text/plain")
        val JSON_BODY = "{\"a\":1}".toByteArray()
        const val DOTS_INSIDE_NAMES = "/.well-known/a..b/...?next=/../"

        val EXPECTED: Map<String, Vector> = mapOf(
            "request-get-no-body" to vector(
                TestRequest(path = "/v1/items?limit=10"),
                seen(HttpsMethod.GET, "/v1/items?limit=10"),
            ),
            "request-post-json-bearer" to vector(
                TestRequest(
                    method = 1, path = "/v1/items", headers = JSON_HEADERS, body = JSON_BODY,
                ),
                seen(HttpsMethod.POST, "/v1/items", headers = JSON_HEADERS, body = JSON_BODY),
            ),
            "request-put" to vector(
                TestRequest(method = 2, path = "/v1/items/7"),
                seen(HttpsMethod.PUT, "/v1/items/7"),
            ),
            "request-patch" to vector(
                TestRequest(method = 3, path = "/v1/items/7"),
                seen(HttpsMethod.PATCH, "/v1/items/7"),
            ),
            "request-delete" to vector(
                TestRequest(method = 4, path = "/v1/items/7"),
                seen(HttpsMethod.DELETE, "/v1/items/7"),
            ),
            "request-port" to vector(
                TestRequest(port = 8443, path = "/health"),
                seen(HttpsMethod.GET, "/health", port = 8443),
            ),
            "request-kept-names" to vector(
                TestRequest(path = "/v1/sync", kept = listOf("Retry-After", "ETag")),
                seen(HttpsMethod.GET, "/v1/sync", kept = listOf("Retry-After", "ETag")),
            ),
            "request-empty-body" to vector(
                TestRequest(
                    method = 1, path = "/v1/ping", headers = TEXT_HEADER, body = ByteArray(0),
                ),
                seen(HttpsMethod.POST, "/v1/ping", headers = TEXT_HEADER, body = ByteArray(0)),
            ),
            // The Rust half writes the host in lower case; the line holds it so.
            "request-upper-case-host" to vector(
                TestRequest(path = "/a"),
                seen(HttpsMethod.GET, "/a"),
            ),
            "request-deadline" to vector(
                TestRequest(path = "/a", deadlineMs = 2_500),
                seen(HttpsMethod.GET, "/a", limits = Triple(10_000, 2_500, 33_554_432)),
            ),
            "request-configured-limits" to vector(
                TestRequest(path = "/a", connectMs = 5_000, deadlineMs = 20_000, bodyCap = 1_024),
                seen(HttpsMethod.GET, "/a", limits = Triple(5_000, 20_000, 1_024)),
                hosts = setOf("api.example.com"),
            ),
            "request-dots-inside-names" to vector(
                TestRequest(path = DOTS_INSIDE_NAMES),
                seen(HttpsMethod.GET, DOTS_INSIDE_NAMES),
            ),
        )
    }
}
