package dev.framebind.composetwin

import java.io.IOException
import java.net.ConnectException
import java.net.SocketTimeoutException
import javax.net.ssl.SSLHandshakeException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The HTTPS page's plain parts: the URLs it asks for, and lines that match the gallery's HTTPS
 * lab screen word for word, read from its sources.
 */
class HttpsModelTest {
    private val card = FrameworkSource.read("crates/framebind-gallery/src/plugins/https/mod.rs")
    private val lab = FrameworkSource.read("crates/framebind-gallery/src/plugins/https/lab.rs")

    @Test
    fun theUrlIsTheMeasureServersReply() {
        assertEquals(
            "https://localhost:8443/1mib",
            HttpsModel.url("localhost:8443", HttpsModel.Size.SMALL),
        )
        assertEquals(
            "https://localhost:8443/32mib",
            HttpsModel.url("localhost:8443", HttpsModel.Size.LARGE),
        )
    }

    @Test
    fun theSizesAreTheGallerys() {
        for (size in HttpsModel.Size.entries) {
            assertTrue(size.path, card.contains("=> \"${size.path}\""))
            assertTrue(size.word, card.contains("=> \"${size.word}\""))
            assertTrue(size.button, card.contains("=> \"${size.button}\""))
        }
    }

    @Test
    fun aDoneLineTakesTheLowerMiddleAsMedian() {
        val times = listOf(20_000L, 2_000L, 18_000L, 4_000L, 16_000L, 6_000L, 14_000L, 8_000L,
            12_000L, 10_000L)
        assertEquals(
            "https size=1mib requests=10 body_bytes=1048576 median_us=10000 min_us=2000 " +
                "max_us=20000",
            HttpsModel.done(HttpsModel.Size.SMALL, 1_048_576, times),
        )
    }

    @Test
    fun theLinesAreTheGallerys() {
        assertTrue(lab.contains("pub(crate) const REQUESTS: usize = ${HttpsModel.REQUESTS};"))
        assertTrue(lab.contains("\"https size={} requests={REQUESTS} body_bytes={} median_us={} " +
            "min_us={} max_us={}\""))
        assertTrue(lab.contains("format!(\"https size={} not run\""))
        assertTrue(lab.contains("format!(\"https size={} running\""))
        assertTrue(lab.contains("format!(\"https size={} failed={word}\""))
        assertTrue(card.contains("\"Status {}, {} bytes\""))
        assertTrue(card.contains("NOT_SENT: &str = \"${HttpsModel.NOT_SENT}\""))
        assertEquals("https size=32mib failed=tls", HttpsModel.failed(HttpsModel.Size.LARGE, "tls"))
        assertEquals("Status 200, 5 bytes", HttpsModel.status(200, 5))
    }

    @Test
    fun failuresUseTheGallerysWordsAndLines() {
        assertEquals("tls", HttpsModel.failureWord(SSLHandshakeException("x")))
        assertEquals("timeout", HttpsModel.failureWord(SocketTimeoutException()))
        assertEquals("connect", HttpsModel.failureWord(ConnectException()))
        assertEquals("other", HttpsModel.failureWord(IOException()))
        for (word in listOf("connect", "timeout", "tls", "other")) {
            assertTrue(word, card.contains("=> \"$word\""))
            val line = HttpsModel.errorLine(word)
            assertTrue(line, card.contains(": &str = \"$line\";"))
        }
    }

    @Test
    fun onlyTheNewestCallIsShown() {
        val calls = NewestCall()
        val first = calls.start()
        assertTrue(calls.isNewest(first))
        val second = calls.start()
        assertFalse("a replaced call is stale", calls.isNewest(first))
        assertTrue(calls.isNewest(second))
    }

    @Test
    fun theStartWaitIsTheGallerys() {
        val gallery = Regex("""pub\(crate\) const START_WAIT_MS: u32 = ([\d_]+);""").find(lab)!!
        assertEquals(gallery.groupValues[1].replace("_", "").toLong(), HttpsModel.START_WAIT_MS)
        assertEquals(1_500L, HttpsModel.START_WAIT_MS)
    }

    @Test
    fun aRunWaitsBeforeItsFirstClockRead() {
        for (size in HttpsModel.Size.entries) {
            val steps = mutableListOf<String>()
            var now = 0L
            val line = HttpsModel.run(
                size,
                wait = { ms -> steps += "wait $ms" },
                isOpen = { true },
                clockNs = {
                    steps += "clock"
                    now.also { now += 5_000_000 }
                },
                fetch = {
                    steps += "fetch"
                    12
                },
            )
            val request = listOf("clock", "fetch", "clock")
            val requests = List(HttpsModel.REQUESTS) { request }.flatten()
            assertEquals(listOf("wait 1500") + requests, steps)
            assertEquals(HttpsModel.done(size, 12, List(HttpsModel.REQUESTS) { 5_000L }), line)
        }
    }

    @Test
    fun leavingDuringTheWaitSendsNothing() {
        var open = true
        val line = HttpsModel.run(
            HttpsModel.Size.SMALL,
            wait = { open = false },
            isOpen = { open },
            clockNs = { 0L },
            fetch = { throw AssertionError("a request after the page closed") },
        )
        assertNull(line)
    }

    @Test
    fun aRunStopsAtTheFirstError() {
        var sent = 0
        val line = HttpsModel.run(
            HttpsModel.Size.LARGE,
            wait = {},
            isOpen = { true },
            clockNs = { 0L },
            fetch = {
                sent += 1
                throw ConnectException()
            },
        )
        assertEquals("https size=32mib failed=connect", line)
        assertEquals(1, sent)
    }

    @Test
    fun bothBuildsShareTheLabTaskAndHost() {
        val gallery = FrameworkSource.read("android/gallery/build.gradle.kts")
        val twin = FrameworkSource.read("benchmarks/android-compose/app/build.gradle.kts")
        assertEquals(labTask(gallery), labTask(twin))
        val lib = FrameworkSource.read("crates/framebind-gallery/src/lib.rs")
        val host = Regex("""pub const MEASURE_HOST: &str = "([^"]+)";""").find(lib)!!
            .groupValues[1]
        assertEquals(host, labHost(gallery))
        assertEquals(host, labHost(twin))
        val template =
            FrameworkSource.read("android/gallery/lab-https/network_security_config_lab.xml")
        assertTrue(template.contains("""<certificates src="@raw/lab_https_ca"/>"""))
        val domain = host.substringBefore(":")
        assertTrue(template.contains("""<domain includeSubdomains="false">$domain</domain>"""))
    }

    /** The `LabHttpsCaResources` class of a build file, from its declaration to its last brace. */
    private fun labTask(build: String): String {
        val start = build.indexOf("abstract class LabHttpsCaResources")
        assertTrue("no LabHttpsCaResources", start >= 0)
        return build.substring(start, build.indexOf("\n}\n", start))
    }

    /** The measure host a build file allows in a measure build. */
    private fun labHost(build: String): String =
        Regex("""val labHttpsHost = "([^"]+)"""").find(build)!!.groupValues[1]
}
