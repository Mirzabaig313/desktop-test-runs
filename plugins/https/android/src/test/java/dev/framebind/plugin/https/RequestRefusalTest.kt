package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginAnswer
import java.net.CacheRequest
import java.net.CacheResponse
import java.net.CookieHandler
import java.net.CookieManager
import java.net.ResponseCache
import java.net.URI
import java.net.URLConnection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every refusal of a SEND request, each the twin of a check of the Rust half
 * (`plugins/https/rust/src/request.rs`): each is answered code 6, or 7 for the platform's
 * stores, and never reaches the connector. Each refusal has an accepted twin beside it, so a
 * test fails when the check refuses too much as well as too little.
 */
class RequestRefusalTest {
    private val base = TestRequest()

    @Test
    fun theBaseRequestReachesTheConnector() {
        assertTaken("the base request", base)
        assertTaken("a POST with a Content-Type", base.posting("{}".toByteArray()))
    }

    @Test
    fun aVersionOtherThanOneIsRefused() {
        for (version in listOf(0, 2, 255)) assertRefused("version $version", base.copy(version))
    }

    @Test
    fun aMethodByteAboveFourIsRefused() {
        for (method in listOf(5, 6, 255)) {
            assertRefused("method $method", base.copy(method = method))
        }
        for (method in 0..4) assertTaken("method $method", base.copy(method = method))
    }

    @Test
    fun trailingBytesAreRefused() {
        assertRefused("one byte", base.copy(trailing = byteArrayOf(0)))
        assertRefused("a second body", base.copy(trailing = byteArrayOf(1, 0, 0, 0, 0)))
    }

    @Test
    fun aTruncatedRequestIsRefused() {
        val whole = base.copy(headers = listOf("Accept" to "a"), kept = listOf("ETag"))
            .posting("{}".toByteArray()).encode()
        for (length in whole.indices) {
            val outcome = run {
                val connector = FakeConnector()
                val answer = answerOf(HttpsPlugin(VECTOR_HOSTS, connector), whole.copyOf(length))
                Outcome(answer, connector)
            }
            assertEquals("cut at $length", REFUSED, outcome.answer)
            assertEquals("cut at $length", 0, outcome.connector.asked)
        }
    }

    @Test
    fun aHostThatIsNotUtf8IsRefused() {
        assertRefused("0xff", base.copy(rawHost = byteArrayOf(0xff.toByte())))
        val cut = "api.example.co".toByteArray() + 0xc3.toByte()
        assertRefused("a cut sequence", base.copy(rawHost = cut))
    }

    @Test
    fun aHostOutsideTheAllowedListIsRefused() {
        val hosts = listOf(
            "other.example.com", "sub.api.example.com", "example.com", "api.example.com.",
            "api.example.co", "", "127.0.0.1", "[::1]", "0x7f.0.0.1", "2130706433",
            "api_example.com", "api example.com", "user@api.example.com", "api.example.com:443",
        )
        for (host in hosts) assertRefused("host '$host'", base.copy(host = host))
    }

    @Test
    fun aHostMatchesItsEntryInAnyCase() {
        for (host in listOf("API.EXAMPLE.COM", "Api.Example.Com")) {
            assertTaken(host, base.copy(host = host))
        }
        assertTaken("port 8443", base.copy(host = "Api.Example.Com", port = 8443))
    }

    @Test
    fun aHostIsLowerCasedInAsciiOnly() {
        // The Kelvin sign lower-cases to `k` outside ASCII; read as `k` it would match.
        val kelvin = base.copy(host = "\u212Aapple.example")
        assertRefused("Kelvin sign", kelvin, setOf("kapple.example"))
        assertRefused("dotted I", base.copy(host = "İ.example"), setOf("i.example"))
        assertTaken("plain K", base.copy(host = "Kapple.example"), setOf("kapple.example"))
    }

    @Test
    fun anUnlistedPortIsRefused() {
        for (port in listOf(8080L, 444L, 80L)) assertRefused("port $port", base.copy(port = port))
        val portOnly = setOf("api.example.com:8443")
        assertRefused("port 443", base, portOnly)
        assertTaken("the named port", base.copy(port = 8443), portOnly)
    }

    @Test
    fun aPortOutsideItsRangeIsRefused() {
        for (port in listOf(0L, 65_536L, 443L + 65_536L, 0xffff_ffffL)) {
            assertRefused("port $port", base.copy(port = port))
        }
    }

    @Test
    fun aPathWithoutOneLeadingSlashIsRefused() {
        for (path in listOf("", "a", "?x=1", "//", "//evil.example/a", "\\a")) {
            assertRefused("path '$path'", base.copy(path = path))
        }
    }

    @Test
    fun aPathWithAForbiddenCharacterIsRefused() {
        val paths = listOf(
            "/a b", "/a\tb", "/a\nb", "/a\rb", "/a\u0000b", "/a\u0001b", "/a\u007fb", "/a\\b",
            "/café", "/a b", "/?q= ", "/a#b", "/#", "/a?b#c",
        )
        for (path in paths) assertRefused("path ${path.length}", base.copy(path = path))
    }

    @Test
    fun aPathOfPrintableAsciiIsAccepted() {
        val paths = listOf(
            "/", "/?", "/a/b?c=d&e=%20f", "/~!$&'()*+,;=:@-._?/[]{}|^`\"<>", "/a//b",
        )
        for (path in paths) assertTaken(path, base.copy(path = path))
    }

    @Test
    fun aDotSegmentInThePathIsRefused() {
        val paths = listOf(
            "/.", "/..", "/a/..", "/a/../b", "/a/./b", "/a/.?x=1", "/..?x=1", "/%2e/b", "/%2E/b",
            "/%2e%2e/b", "/%2E%2E/b", "/%2e%2E/b", "/.%2e/b", "/.%2E/b", "/%2e./b", "/%2E./b",
            "/a/%2e",
        )
        for (path in paths) assertRefused(path, base.copy(path = path))
        assertRefused("with a port", base.copy(port = 8443, path = "/a/../b"))
    }

    @Test
    fun dotsInsideASegmentOrQueryAreAccepted() {
        val paths = listOf(
            "/.well-known/a", "/a..b/", "/.../a", "/a./.b/..c/c../", "/%2e%2e%2e/a", "/.%2e./a",
            "/%2ea/a%2e", "/%2f../a", "/a?next=/../b", "/?..",
        )
        for (path in paths) assertTaken(path, base.copy(path = path))
    }

    @Test
    fun aUrlOverTheCapIsRefused() {
        val prefix = "https://api.example.com".length
        val atCap = "/" + "a".repeat(HttpsPlugin.MAX_URL_BYTES - prefix - 1)
        assertTaken("a URL at the cap", base.copy(path = atCap))
        assertRefused("a byte over", base.copy(path = atCap + "a"))
        val withPort = atCap.dropLast(":8443".length)
        assertTaken("at the cap with a port", base.copy(port = 8443, path = withPort))
        assertRefused("over with a port", base.copy(port = 8443, path = withPort + "a"))
    }

    @Test
    fun aHeaderNameNotATokenIsRefused() {
        val names = listOf("", "Bad Name", "Bad:Name", "Bad\tName", "Bád", "a\n", "(x)", "a/b")
        for (name in names) assertRefused("name '$name'", base.copy(headers = listOf(name to "v")))
        val tokens = "!#$%&'*+-.^_`|~09AZaz"
        assertTaken("every tchar", base.copy(headers = listOf(tokens to "v")))
    }

    @Test
    fun aHeaderValueOutsidePrintableAsciiIsRefused() {
        val values = listOf("a\r\nb", "a\nb", "a\rb", "\u0000", "\u007f", "café", "a\u001f")
        for (value in values) {
            assertRefused("value ${value.length}", base.copy(headers = listOf("X-Value" to value)))
        }
        val printable = (0x20..0x7e).map { it.toChar() }.joinToString("")
        for (value in listOf(printable, "a\tb", "")) {
            assertTaken("value '$value'", base.copy(headers = listOf("X-Value" to value)))
        }
    }

    @Test
    fun aDuplicateHeaderNameIsRefused() {
        val headers = listOf("Accept" to "a", "x-other" to "b", "ACCEPT" to "c")
        assertRefused("Accept twice", base.copy(headers = headers))
        assertTaken("no repeat", base.copy(headers = headers.dropLast(1)))
    }

    @Test
    fun theFramingHeadersAreRefused() {
        val names = listOf("Host", "content-length", "Transfer-Encoding", "CONNECTION", "eXpect")
        for (name in names) {
            assertRefused(name, base.copy(headers = listOf(name to "x")))
        }
    }

    @Test
    fun moreHeadersThanTheCapAreRefused() {
        val headers = (0..HttpsPlugin.MAX_HEADERS).map { "X-H$it" to "v" }
        assertTaken("the cap", base.copy(headers = headers.take(HttpsPlugin.MAX_HEADERS)))
        assertRefused("one over", base.copy(headers = headers))
    }

    @Test
    fun headerBytesOverTheCapAreRefused() {
        val cap = HttpsPlugin.MAX_HEADER_BYTES
        val first = "a".repeat(cap / 2 - "X-A".length)
        val second = "b".repeat(cap - cap / 2 - "X-B".length)
        assertTaken("at the cap", base.copy(headers = listOf("X-A" to first, "X-B" to second)))
        val over = listOf("X-A" to first, "X-B" to second + "b")
        assertRefused("a byte over", base.copy(headers = over))
    }

    @Test
    fun aKeptNameNotATokenIsRefused() {
        for (name in listOf("", "Retry After", "Retry:After", "Rétry", "a\r\n")) {
            assertRefused("kept '$name'", base.copy(kept = listOf(name)))
        }
        assertTaken("a token", base.copy(kept = listOf("Retry-After")))
    }

    @Test
    fun aKeptNameOver64BytesIsRefused() {
        assertTaken("at the cap", base.copy(kept = listOf("k".repeat(64))))
        assertRefused("one over", base.copy(kept = listOf("k".repeat(65))))
    }

    @Test
    fun moreKeptNamesThanTheCapAreRefused() {
        val names = (0..HttpsPlugin.MAX_KEPT_HEADERS).map { "X-K$it" }
        assertTaken("the cap", base.copy(kept = names.take(HttpsPlugin.MAX_KEPT_HEADERS)))
        assertRefused("one over", base.copy(kept = names))
    }

    @Test
    fun aDuplicateKeptNameIsRefused() {
        assertRefused("ETag twice", base.copy(kept = listOf("ETag", "Retry-After", "etag")))
    }

    @Test
    fun aConnectBoundOutsideItsRangeIsRefused() {
        val cap = HttpsPlugin.MAX_CONNECT_TIMEOUT_MS.toLong()
        for (ms in listOf(0L, cap + 1, 0xffff_ffffL)) {
            assertRefused("$ms", base.copy(connectMs = ms))
        }
        for (ms in listOf(1L, cap)) assertTaken("$ms", base.copy(connectMs = ms))
    }

    @Test
    fun aDeadlineOutsideItsRangeIsRefused() {
        val cap = HttpsPlugin.MAX_DEADLINE_MS.toLong()
        for (ms in listOf(0L, cap + 1, 0xffff_ffffL)) {
            assertRefused("$ms", base.copy(deadlineMs = ms))
        }
        for (ms in listOf(1L, cap)) assertTaken("$ms", base.copy(deadlineMs = ms))
    }

    @Test
    fun aBodyCapOutsideItsRangeIsRefused() {
        val cap = HttpsPlugin.MAX_BODY_BYTES.toLong()
        for (bytes in listOf(0L, cap + 1, 0xffff_ffffL)) {
            assertRefused("$bytes", base.copy(bodyCap = bytes))
        }
        for (bytes in listOf(1L, cap)) assertTaken("$bytes", base.copy(bodyCap = bytes))
    }

    @Test
    fun aBodyOverTheRequestsCapIsRefused() {
        val capped = base.copy(bodyCap = 16)
        assertTaken("a body at the cap", capped.posting(ByteArray(16) { 7 }))
        assertRefused("a byte over", capped.posting(ByteArray(17) { 7 }))
    }

    @Test
    fun aBodyOnAGetIsRefused() {
        for (body in listOf(ByteArray(0), "x".toByteArray())) {
            val get = base.posting(body).copy(method = 0)
            assertRefused("a GET with ${body.size} bytes", get)
        }
    }

    @Test
    fun aBodyWithoutAContentTypeIsRefused() {
        for (body in listOf(ByteArray(0), "{}".toByteArray())) {
            assertRefused("no Content-Type", base.copy(method = 1, body = body))
            val typed = base.copy(
                method = 2,
                headers = listOf("content-TYPE" to "text/plain"),
                body = body,
            )
            assertTaken("a Content-Type in any case", typed)
        }
        assertTaken("no body needs no Content-Type", base.copy(method = 4))
    }

    @Test
    fun aMethodOtherThanSendIsUnknown() {
        val connector = FakeConnector()
        val plugin = HttpsPlugin(VECTOR_HOSTS, connector)
        for (method in listOf(1, 2, -1)) {
            assertEquals(PluginAnswer.UnknownMethod, answerOf(plugin, base.encode(), method))
        }
        assertEquals(0, connector.asked)
    }

    @Test
    fun theCookieHandlerTestRestoresTheDefault() {
        val before = CookieHandler.getDefault()
        try {
            CookieHandler.setDefault(CookieManager())
            val outcome = send(base)
            assertEquals(PluginAnswer.Error(7, STORES_MESSAGE), outcome.answer)
            assertEquals(0, outcome.connector.asked)
        } finally {
            CookieHandler.setDefault(before)
        }
        assertSame(before, CookieHandler.getDefault())
        assertTaken("after the restore", base)
    }

    @Test
    fun aResponseCacheIsAnsweredCodeSeven() {
        val before = ResponseCache.getDefault()
        try {
            ResponseCache.setDefault(NoResponseCache())
            val outcome = send(base)
            assertEquals(PluginAnswer.Error(7, STORES_MESSAGE), outcome.answer)
            assertEquals(0, outcome.connector.asked)
        } finally {
            ResponseCache.setDefault(before)
        }
        assertSame(before, ResponseCache.getDefault())
        assertTaken("after the restore", base)
    }

    @Test
    fun theRequestIsWipedAfterTheConnectorReturns() {
        val secret = base.copy(headers = listOf("Authorization" to "Bearer SecretToken"))
        val outcome = send(secret.posting("SecretBody".toByteArray()))
        assertEquals(TAKEN, outcome.answer)
        assertEquals("SecretBody".toByteArray().toList(), outcome.connector.seen?.body)
        val body = outcome.connector.lastBody
        assertTrue("the body is zero-filled", body != null && body.all { it == 0.toByte() })
        val values = outcome.connector.lastValues
        assertEquals(2, values.size)
        assertTrue("the values are zero-filled", values.all { v -> v.all { it == 0.toByte() } })
        assertTrue("the values were read", values.all { it.isNotEmpty() })
    }

    @Test
    fun thePayloadIsWipedBeforeEveryAnswer() {
        val connector = FakeConnector()
        val plugin = HttpsPlugin(VECTOR_HOSTS, connector)
        assertTrue("refused", payloadWipedAtAnswer(plugin, base.copy(version = 2).encode()))
        assertTrue("unknown method", payloadWipedAtAnswer(plugin, base.encode(), method = 1))
        assertTrue("taken", payloadWipedAtAnswer(plugin, base.encode()))
        assertEquals(true, connector.payloadWipedAtSend)
        val before = CookieHandler.getDefault()
        try {
            CookieHandler.setDefault(CookieManager())
            assertTrue("code 7", payloadWipedAtAnswer(plugin, base.encode()))
        } finally {
            CookieHandler.setDefault(before)
        }
        assertEquals(1, connector.asked)
    }

    @Test
    fun theErrorCodesAreThoseOfTheWire() {
        val codes = HttpsErrorCode.entries.associate { it.name to it.code }
        assertEquals(
            mapOf(
                "CONNECT" to 1, "TIMEOUT" to 2, "TLS" to 3, "IO" to 4, "TOO_LARGE" to 5,
                "REFUSED" to 6, "PLATFORM_STORES" to 7,
            ),
            codes,
        )
        val messages = HttpsErrorCode.entries.map { it.message }
        assertEquals(messages.size, messages.toSet().size)
        assertNull(messages.firstOrNull { it.isEmpty() })
    }

    /** A response cache that stores nothing: only its presence counts. */
    private class NoResponseCache : ResponseCache() {
        override fun get(
            uri: URI,
            method: String,
            headers: Map<String, List<String>>,
        ): CacheResponse? = null

        override fun put(uri: URI, connection: URLConnection): CacheRequest? = null
    }

    private companion object {
        const val STORES_MESSAGE = "the platform stores cookies or responses"
    }
}
