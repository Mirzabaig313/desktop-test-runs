package dev.framebind.plugin.https

import dev.framebind.host.plugin.MainSources
import dev.framebind.host.plugin.PluginAnswer
import java.io.IOException
import java.net.ConnectException
import java.net.CookieHandler
import java.net.CookieManager
import java.net.NoRouteToHostException
import java.net.ProtocolException
import java.net.SocketTimeoutException
import java.net.URL
import java.net.UnknownHostException
import javax.net.ssl.SSLException
import javax.net.ssl.SSLHandshakeException
import javax.net.ssl.SSLPeerUnverifiedException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * An accepted request through the real connector over a fake `HttpsURLConnection`: the settings
 * it makes, the reply it builds from the response, and the codes it answers for each failure.
 */
class ConnectionTest {
    private val base = TestRequest()

    /** The base request with a body cap of 1,024 bytes. */
    private val capped = base.copy(bodyCap = 1_024)

    @Test
    fun aGetHasTheHardenedSettings() {
        val harness = Harness(Script(body = "{}".toByteArray()))
        val request = base.copy(
            path = "/v1/items?limit=10",
            headers = listOf("Authorization" to "Bearer abc", "Accept" to "a/b"),
            connectMs = 5_000,
            deadlineMs = 20_000,
        )
        assertEquals(replyOf(200, body = "{}".toByteArray()), harness.run(request))
        val c = harness.connection
        assertEquals(listOf("https://api.example.com/v1/items?limit=10"), harness.urls)
        assertEquals("GET", c.methodSet)
        assertFalse(c.instanceFollowRedirects)
        assertFalse(c.useCaches)
        assertEquals(5_000, c.connectTimeout)
        assertEquals(20_000, c.readTimeout)
        assertEquals(listOf("Authorization" to "Bearer abc", "Accept" to "a/b"), c.properties)
        assertEquals("a GET never sets doOutput", 0, c.doOutputCalls)
        assertNull(c.fixedLength)
        assertFalse(c.outputOpened)
        assertEquals(1, c.connects)
    }

    @Test
    fun aPostStreamsItsBodyAtFixedLength() {
        val harness = Harness()
        val body = "{\"a\":1}".toByteArray()
        harness.run(base.copy(port = 8443).posting(body))
        val c = harness.connection
        assertEquals(listOf("https://api.example.com:8443/"), harness.urls)
        assertEquals("POST", c.methodSet)
        assertTrue(c.doOutput)
        assertEquals(body.size.toLong(), c.fixedLength)
        assertEquals(body.toList(), c.output.bytes.toByteArray().toList())
        assertTrue(c.output.closed)
        assertEquals(listOf("Content-Type" to "application/json"), c.properties)
    }

    @Test
    fun everyNonGetUsesAFixedLength() {
        for ((method, name) in listOf(1 to "POST", 2 to "PUT", 3 to "PATCH", 4 to "DELETE")) {
            val harness = Harness()
            assertEquals(name, replyOf(200), harness.run(base.copy(method = method)))
            val c = harness.connection
            assertEquals(name, name, c.methodSet)
            assertTrue(name, c.doOutput)
            assertEquals(name, 0L, c.fixedLength)
            assertTrue(name, c.outputOpened)
            assertTrue(name, c.output.closed)
            assertEquals(name, 0, c.output.bytes.size())
        }
    }

    @Test
    fun thePlatformTrustIsLeftAlone() {
        val harness = Harness()
        harness.run(base)
        harness.run(base.posting("{}".toByteArray()), id = 2)
        assertTrue(harness.opened.all { it.trustCalls == 0 })
        val forbidden = listOf(
            Regex("(?i)sslsocketfactory"),
            Regex("(?i)hostnameverifier"),
            Regex("(?i)trustmanager"),
            Regex("\\bsetDefault"),
            Regex("\\.default[A-Z]\\w*\\s*="),
        )
        val found = MainSources.files().flatMap { file ->
            val code = MainSources.stripComments(file.readText())
            forbidden.filter { it.containsMatchIn(code) }.map { "${file.name}: ${it.pattern}" }
        }
        assertEquals(emptyList<String>(), found)
        // The check sees a call in code, so it can fail.
        val probe = MainSources.stripComments("c.sslSocketFactory = f // HostnameVerifier")
        assertTrue(forbidden[0].containsMatchIn(probe))
        assertFalse(forbidden[1].containsMatchIn(probe))
    }

    @Test
    fun a302ComesBackAsAStatus() {
        val script = Script(status = 302, headers = mapOf("Location" to "https://x.example/"))
        val harness = Harness(script)
        val answer = harness.run(base.copy(kept = listOf("Location")))
        assertEquals(
            replyOf(302, listOf("https://x.example/")),
            answer,
        )
        assertFalse(harness.connection.instanceFollowRedirects)
        assertEquals(1, harness.opened.size)
    }

    @Test
    fun anErrorStatusReadsTheErrorStream() {
        val harness = Harness(Script(status = 404, body = "missing".toByteArray()))
        val answer = harness.run(base)
        assertEquals(replyOf(404, body = "missing".toByteArray()), answer)
        assertTrue(harness.connection.errorOpened)
        assertFalse("never the input stream from 400 up", harness.connection.inputOpened)
        assertTrue(harness.connection.input.closed)
    }

    @Test
    fun aMissingErrorStreamIsAnEmptyBody() {
        val script = Script(status = 500, body = "x".toByteArray(), hasErrorStream = false)
        val harness = Harness(script)
        assertEquals(replyOf(500), harness.run(base))
        assertFalse(harness.connection.inputOpened)
    }

    @Test
    fun theInputStreamIsClosedOnEveryPath() {
        val ok = Harness(Script(body = ByteArray(10)))
        ok.run(base)
        assertTrue("success", ok.connection.input.closed)
        val failing = Harness(Script(body = ByteArray(10), readError = 4 to IOException()))
        assertEquals(errorOf(HttpsErrorCode.IO), failing.run(base))
        assertTrue("a read failure", failing.connection.input.closed)
        val large = Harness(Script(body = ByteArray(11)))
        assertEquals(errorOf(HttpsErrorCode.TOO_LARGE), large.run(base.copy(bodyCap = 10)))
        assertTrue("too large", large.connection.input.closed)
    }

    @Test
    fun eachKeptHeaderIsTheValueOrNone() {
        val script = Script(headers = mapOf("retry-after" to "120", "ETag" to ""))
        val answer = Harness(script).run(base.copy(kept = listOf("Retry-After", "X-None", "ETag")))
        assertEquals(replyOf(200, listOf("120", null, "")), answer)
    }

    @Test
    fun aKeptValueAtItsCapIsSent() {
        val value = "a".repeat(HttpsPlugin.MAX_KEPT_VALUE_BYTES)
        val etag = base.copy(kept = listOf("ETag"))
        val answer = Harness(Script(headers = mapOf("ETag" to value))).run(etag)
        assertEquals(replyOf(200, listOf(value)), answer)
        val tab = "a\tb ~"
        val tabbed = Harness(Script(headers = mapOf("ETag" to tab))).run(etag)
        assertEquals(replyOf(200, listOf(tab)), tabbed)
    }

    @Test
    fun aLongKeptValueIsCodeFour() {
        val value = "a".repeat(HttpsPlugin.MAX_KEPT_VALUE_BYTES + 1)
        val harness = Harness(Script(headers = mapOf("ETag" to value), body = ByteArray(3)))
        assertEquals(errorOf(HttpsErrorCode.IO), harness.run(base.copy(kept = listOf("ETag"))))
        assertTrue(harness.allocated.isEmpty())
        assertEquals(1, harness.connection.disconnects)
    }

    @Test
    fun aNonAsciiKeptValueIsCodeFour() {
        for (bad in listOf("a\rb", "a\nb", "a\u0000b", "a\u007fb", "é", "\u0080", " ")) {
            val harness = Harness(Script(headers = mapOf("ETag" to bad)))
            val answer = harness.run(base.copy(kept = listOf("ETag")))
            assertEquals(bad, errorOf(HttpsErrorCode.IO), answer)
        }
    }

    @Test
    fun aStatusOutOfRangeIsCodeFour() {
        for (status in listOf(-1, 0, 99, 600)) {
            val answer = Harness(Script(status = status)).run(base)
            assertEquals("$status", errorOf(HttpsErrorCode.IO), answer)
        }
        for (status in listOf(100, 599)) {
            val answer = Harness(Script(status = status)).run(base)
            assertEquals(replyOf(status), answer)
        }
    }

    @Test
    fun exactlyTheCapIsAReply() {
        val body = ByteArray(1_024) { 'a'.code.toByte() }
        for (length in listOf(-1L, 1_024L, 10L, 5_000L)) {
            val answer = Harness(Script(body = body, contentLength = length)).run(capped)
            assertEquals("Content-Length $length", replyOf(200, body = body), answer)
        }
        val gzip = Harness(Script(body = body, gzip = true, contentLength = 30)).run(capped)
        assertEquals("gzip", replyOf(200, body = body), gzip)
    }

    @Test
    fun oneByteMoreIsCodeFive() {
        val body = ByteArray(1_025) { 'a'.code.toByte() }
        for (length in listOf(-1L, 1_024L, 10L, 5_000L)) {
            val harness = Harness(Script(body = body, contentLength = length, chunk = 100))
            val answer = harness.run(capped)
            assertEquals("Content-Length $length", errorOf(HttpsErrorCode.TOO_LARGE), answer)
        }
        val gzip = Harness(Script(body = body, gzip = true, contentLength = 30))
        assertEquals("gzip", errorOf(HttpsErrorCode.TOO_LARGE), gzip.run(capped))
    }

    @Test
    fun eachExceptionClassHasItsCode() {
        val cases = listOf(
            UnknownHostException("api.example.com") to HttpsErrorCode.CONNECT,
            ConnectException("refused") to HttpsErrorCode.CONNECT,
            NoRouteToHostException("route") to HttpsErrorCode.CONNECT,
            SocketTimeoutException("slow") to HttpsErrorCode.TIMEOUT,
            SSLException("tls") to HttpsErrorCode.TLS,
            SSLHandshakeException("handshake") to HttpsErrorCode.TLS,
            SSLPeerUnverifiedException("peer") to HttpsErrorCode.TLS,
            ProtocolException("protocol") to HttpsErrorCode.IO,
            IOException("https://api.example.com/secret") to HttpsErrorCode.IO,
        )
        for ((exception, code) in cases) {
            val name = exception.javaClass.simpleName
            assertEquals(name, code, errorCodeOf(exception))
            val connect = Harness(Script(connectError = exception))
            assertEquals("$name at connect", errorOf(code), connect.run(base))
            val read = Harness(Script(body = ByteArray(8), readError = 2 to exception))
            assertEquals("$name mid-read", errorOf(code), read.run(base))
            val write = Harness(Script(writeError = exception))
            val posted = write.run(base.posting("{}".toByteArray()))
            assertEquals("$name mid-write", errorOf(code), posted)
            val status = Harness(Script(responseError = exception))
            assertEquals("$name at the status", errorOf(code), status.run(base))
        }
    }

    @Test
    fun onlyASuccessKeepsTheConnection() {
        val ok = Harness(Script(body = ByteArray(5)))
        ok.run(base)
        assertEquals("kept for reuse", 0, ok.connection.disconnects)
        val failed = Harness(Script(connectError = ConnectException()))
        failed.run(base)
        assertEquals(1, failed.connection.disconnects)
        val large = Harness(Script(body = ByteArray(6)))
        large.run(base.copy(bodyCap = 5))
        assertEquals(1, large.connection.disconnects)
    }

    @Test
    fun aFailedCloseAfterTheReplyOnlyDisconnects() {
        val harness = Harness(Script(body = "ok".toByteArray(), closeError = IOException()))
        assertEquals(replyOf(200, body = "ok".toByteArray()), harness.run(base))
        assertTrue(harness.connection.input.closed)
        assertEquals("not kept for reuse", 1, harness.connection.disconnects)
        assertTrue(harness.everyBufferIsZero())
    }

    @Test
    fun aHandlerSetDuringOpenIsRefused() {
        val before = CookieHandler.getDefault()
        try {
            val harness = Harness(Script(onOpen = { CookieHandler.setDefault(CookieManager()) }))
            val answer = harness.run(base.posting("{}".toByteArray()))
            assertEquals(PluginAnswer.Error(7, "the platform stores cookies or responses"), answer)
            val c = harness.connection
            assertEquals("never connected", 0, c.connects)
            assertFalse(c.outputOpened)
            assertEquals(1, c.disconnects)
        } finally {
            CookieHandler.setDefault(before)
        }
        assertSame(before, CookieHandler.getDefault())
    }

    @Test
    fun aCallBeforeAttachOpensNothing() {
        val harness = Harness(attach = false)
        assertEquals(errorOf(HttpsErrorCode.IO), harness.run(base))
        assertTrue(harness.opened.isEmpty())
    }

    @Test
    fun theUrlIsCheckedAgainstTheRequest() {
        val request = RequestReader.read(base.copy(port = 8443, path = "/a?b").encode())
        assertTrue(urlMatches(URL("https://api.example.com:8443/a?b"), request))
        val wrong = listOf(
            "https://other.example:8443/a?b",
            "https://api.example.com/a?b",
            "https://api.example.com:443/a?b",
            "http://api.example.com:8443/a?b",
            "https://u@api.example.com:8443/a?b",
            "https://api.example.com:8443/a?c",
            "https://api.example.com:8443/a?b#f",
        )
        for (url in wrong) assertFalse(url, urlMatches(URL(url), request))
        val plain = RequestReader.read(base.encode())
        assertTrue(urlMatches(URL("https://api.example.com/"), plain))
        assertTrue("443 named or not", urlMatches(URL("https://api.example.com:443/"), plain))
    }
}
