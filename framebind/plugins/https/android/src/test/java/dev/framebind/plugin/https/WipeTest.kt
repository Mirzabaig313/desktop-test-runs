package dev.framebind.plugin.https

import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost
import dev.framebind.host.plugin.PluginTesting.isZeroFilled
import dev.framebind.host.plugin.TestPluginHost
import java.io.IOException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every array that held a request or a reply is zero-filled once the call is done, on success,
 * on an error, on a cancel and on a refused executor: the payload, the body the connection was
 * given, and every array the reply buffer allocated. The reply array itself is zero-filled by
 * the host once Rust copied it (the channel is sensitive), and is checked here with the rest.
 * On a refused executor the request's own copies are the arrays the path holds.
 */
class WipeTest {
    private val secret = TestRequest(headers = listOf("Authorization" to "Bearer SecretToken"))
        .posting("SecretBody".toByteArray())

    /** Asserts that every array [harness] saw for its last call is zero-filled. */
    private fun assertWiped(case: String, harness: Harness) {
        assertTrue("$case: the payload", isZeroFilled(harness.payload))
        assertTrue("$case: the reply buffers", harness.everyBufferIsZero())
        for (c in harness.opened) {
            assertTrue("$case: the written body", c.output.arrays.all(::isZeroFilled))
        }
    }

    @Test
    fun everyBufferIsZeroFilledOnSuccess() {
        val harness = Harness(Script(body = "SecretReply".toByteArray(), contentLength = 11))
        val answer = harness.run(secret)
        assertEquals(
            replyOf(200, body = "SecretReply".toByteArray()),
            answer,
        )
        assertEquals("the body array itself is written", 1, harness.connection.output.arrays.size)
        assertEquals(2, harness.allocated.size)
        assertWiped("success", harness)
    }

    @Test
    fun theBodyIsZeroFilledOnceWritten() {
        lateinit var harness: Harness
        var wipedAtRead: Boolean? = null
        harness = Harness(
            Script(
                body = ByteArray(10),
                onRead = { wipedAtRead = harness.connection.output.arrays.all(::isZeroFilled) },
            ),
        )
        harness.run(secret)
        assertEquals(1, harness.connection.output.arrays.size)
        assertEquals("before the response is read", true, wipedAtRead)
    }

    @Test
    fun everyBufferIsZeroFilledAfterGrowth() {
        val body = ByteArray(70_000) { 1 }
        val harness = Harness(Script(body = body, chunk = 5_000))
        assertEquals(replyOf(200, body = body), harness.run(secret))
        assertTrue(harness.allocated.size >= 3)
        assertWiped("growth", harness)
    }

    @Test
    fun everyBufferIsZeroFilledOnAnError() {
        val script = Script(body = ByteArray(30_000) { 1 }, readError = 20_000 to IOException())
        val harness = Harness(script)
        assertEquals(errorOf(HttpsErrorCode.IO), harness.run(secret))
        assertFalse(harness.allocated.isEmpty())
        assertWiped("error", harness)
        val large = Harness(Script(body = ByteArray(2_000) { 1 }))
        assertEquals(errorOf(HttpsErrorCode.TOO_LARGE), large.run(secret.copy(bodyCap = 1_000)))
        assertWiped("too large", large)
    }

    @Test
    fun everyBufferIsZeroFilledOnACancel() {
        lateinit var harness: Harness
        val script = Script(body = ByteArray(30_000) { 1 }, chunk = 1_000)
        script.onRead = { harness.cancel() }
        harness = Harness(script)
        assertNull(harness.run(secret))
        assertFalse(harness.allocated.isEmpty())
        assertWiped("cancel", harness)
    }

    @Test
    fun theRequestIsWipedOnARefusedExecutor() {
        // The arrays this path holds are the request's copies of the body and header values,
        // read from the payload; nothing is connected and no reply buffer is allocated.
        val connector = HttpsConnector(open = { FakeHttpsConnection(it, Script()) })
        val recording = RecordingConnector(connector)
        val plugin = HttpsPlugin(VECTOR_HOSTS, recording)
        plugin.onAttach(TestPluginHost(sensitive = true, scheduleLimit = 0))
        val payload = secret.encode()
        assertEquals(errorOf(HttpsErrorCode.IO), answerOf(plugin, payload))
        assertTrue("the payload", isZeroFilled(payload))
        val copies = recording.arrays
        assertEquals("the body and two header values", 3, copies.size)
        assertTrue("the copies were read", copies.all { it.isNotEmpty() })
        assertTrue("the copies are zero-filled", copies.all(::isZeroFilled))
    }

    /** A connector that keeps the request's own arrays, then hands the call to [inner]. */
    private class RecordingConnector(private val inner: HttpsConnector) : Connector {
        val arrays = ArrayList<ByteArray>()

        override fun send(request: HttpsRequest, call: PluginCall) {
            request.body?.let { arrays += it }
            arrays += request.headers.map { it.value }
            inner.send(request, call)
        }

        override fun attach(host: PluginHost) = inner.attach(host)
    }

    @Test
    fun aCancelAfterReadingWipesTheReply() {
        lateinit var harness: Harness
        harness = Harness(Script(body = ByteArray(100) { 1 }, onEnd = { harness.cancel() }))
        assertNull(harness.run(secret))
        assertEquals(1, harness.allocated.size)
        assertWiped("cancel at the end", harness)
    }
}
