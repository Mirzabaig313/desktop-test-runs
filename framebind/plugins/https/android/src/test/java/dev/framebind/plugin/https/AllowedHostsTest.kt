package dev.framebind.plugin.https

import dev.framebind.host.plugin.TestPluginHost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The allowed-host grammar and both constructors. The cases are those of the Rust half's
 * configuration tests (`plugins/https/rust/src/tests/config.rs`), so the two halves accept and
 * refuse the same entries.
 */
class AllowedHostsTest {
    private fun label(n: Int) = "a".repeat(n)

    /** A host of exactly [bytes] bytes, made of valid labels of at most 63 bytes. */
    private fun hostOf(bytes: Int): String {
        val host = StringBuilder()
        while (bytes - host.length > 64) host.append(label(63)).append('.')
        host.append(label(bytes - host.length))
        assertEquals(bytes, host.length)
        return host.toString()
    }

    @Test
    fun wellFormedHostsAreAccepted() {
        val entries = listOf(
            "api.example.com", "localhost", "localhost:8443", "a-b.example", "a1.example",
            "1a.example", "123.example", "a.0xg", "a.example:1", "a.example:65535",
            "${label(63)}.example", hostOf(253),
        )
        for (entry in entries) assertNotNull(entry, AllowedHosts.parse(listOf(entry)))
    }

    @Test
    fun malformedHostsAreRefused() {
        assertRefused(
            "", "${label(64)}.example", hostOf(254), "-a.example", "a-.example", "a..example",
            ".example", "example.", ".", "API.example.com", "a_b.example", "a.example/",
            "a.example/path", " a.example", "a.example ", "bücher.example",
            "a.exаmple", "https://a.example", "user@a.example", "*.example",
            "Kpple.example",
        )
    }

    @Test
    fun ipLiteralsAreRefused() {
        assertRefused(
            "10.0.0.1", "1.2.3.4", "0x7f.0.0.1", "a.0x", "a.0x1f", "12345", "example.123",
            "[::1]", "::1", "[::1]:443", "a.١٢",
        )
    }

    @Test
    fun malformedPortsAreRefused() {
        assertRefused(
            "a.example:0", "a.example:65536", "a.example:99999", "a.example:123456",
            "a.example:0443", "a.example:", "a.example:44a", "a.example:+443", "a.example:-1",
            "a.example: 443", "a.example:443:1", ":443", "a.example:٤٤٣",
        )
    }

    @Test
    fun duplicateHostsAreRefused() {
        val cases = listOf(
            listOf("a.example", "a.example:443"),
            listOf("b.example", "a.example:8443", "a.example:8443"),
        )
        for (hosts in cases) assertNull(hosts.toString(), AllowedHosts.parse(hosts))
        assertNotNull(AllowedHosts.parse(listOf("a.example", "a.example:8443")))
    }

    @Test
    fun aBadEntryAmongGoodOnesIsRefused() {
        assertNull(AllowedHosts.parse(listOf("a.example", "10.0.0.1", "b.example")))
    }

    @Test
    fun aPortIsKeptOnlyWhenNamed() {
        val hosts = AllowedHosts.parse(listOf("a.example", "b.example:8443", "c.example:443"))
            ?: return fail("accepted")
        assertTrue(hosts.allows("a.example", 443))
        assertFalse(hosts.allows("a.example", 8443))
        assertTrue(hosts.allows("b.example", 8443))
        assertFalse(hosts.allows("b.example", 443))
        assertTrue(hosts.allows("c.example", 443))
        assertFalse(hosts.allows("d.example", 443))
    }

    @Test
    fun theListHoldsOneToSixteenEntries() {
        assertNull(AllowedHosts.parse(emptyList()))
        val hosts = (0..HttpsPlugin.MAX_ALLOWED_HOSTS).map { "h$it.example" }
        assertNotNull(AllowedHosts.parse(hosts.take(HttpsPlugin.MAX_ALLOWED_HOSTS)))
        assertNull(AllowedHosts.parse(hosts))
    }

    @Test
    fun theSetConstructorRefusesABadSet() {
        val bad = listOf(
            emptySet(),
            (0..HttpsPlugin.MAX_ALLOWED_HOSTS).map { "h$it.example" }.toSet(),
            setOf("a.example", "secret_host.example"),
            setOf("a.example", "a.example:443"),
        )
        for (hosts in bad) {
            try {
                HttpsPlugin(hosts)
                fail("accepted $hosts")
            } catch (e: IllegalArgumentException) {
                assertEquals(AllowedHosts.REFUSED_MESSAGE, e.message)
            }
        }
        assertFalse(AllowedHosts.REFUSED_MESSAGE.contains("secret"))
    }

    @Test
    fun theSetConstructorAcceptsAGoodSet() {
        assertTaken("a good set", TestRequest(port = 8443), setOf("api.example.com:8443"))
        HttpsPlugin(VECTOR_HOSTS)
    }

    @Test
    fun theMetaDataFormParsesItsValue() {
        val hosts = AllowedHosts.fromMetaData("a.example,b.example:8443") ?: return fail("parsed")
        assertTrue(hosts.allows("a.example", 443))
        assertTrue(hosts.allows("b.example", 8443))
        val refused = listOf(
            null, "", ",", "a.example,", ",a.example", "a.example,,b.example",
            "a.example, b.example", "a.example;b.example", "a.example,a.example:443",
            (0..HttpsPlugin.MAX_ALLOWED_HOSTS).joinToString(",") { "h$it.example" },
        )
        for (value in refused) assertNull("'$value'", AllowedHosts.fromMetaData(value))
    }

    @Test
    fun theMetaDataFormReadsItsHosts() {
        val connector = FakeConnector()
        val plugin = HttpsPlugin(connector) { "api.example.com,api.example.com:8443" }
        assertEquals(REFUSED, answerOf(plugin, TestRequest().encode()))
        plugin.onAttach(TestPluginHost(sensitive = true))
        assertEquals(TAKEN, answerOf(plugin, TestRequest().encode()))
        assertEquals(TAKEN, answerOf(plugin, TestRequest(port = 8443).encode()))
        assertEquals(REFUSED, answerOf(plugin, TestRequest(host = "other.example").encode()))
        assertEquals(2, connector.asked)
    }

    @Test
    fun aBadMetaDataRefusesEveryCall() {
        for (value in listOf(null, "", "API.example.com", "a.example, b.example")) {
            val connector = FakeConnector()
            val plugin = HttpsPlugin(connector) { value }
            plugin.onAttach(TestPluginHost(sensitive = true))
            assertEquals("'$value'", REFUSED, answerOf(plugin, TestRequest().encode()))
            assertEquals("'$value'", 0, connector.asked)
        }
    }

    @Test
    fun theNoArgumentFormRefusesBeforeAttach() {
        val plugin = HttpsPlugin()
        assertEquals(REFUSED, answerOf(plugin, TestRequest().encode()))
    }

    @Test
    fun theChannelDeclarationMatchesTheRustHalf() {
        val plugin = HttpsPlugin(VECTOR_HOSTS)
        assertEquals("framebind.https", plugin.channel)
        assertEquals(33_619_968, plugin.maxMessage)
        assertTrue(plugin.sensitive)
        assertFalse(plugin.runsOnMain)
        assertEquals(2, plugin.concurrency)
        assertEquals(
            "dev.framebind.plugin.https.ALLOWED_HOSTS",
            HttpsPlugin.ALLOWED_HOSTS_META_DATA,
        )
    }

    private fun assertRefused(vararg entries: String) {
        for (entry in entries) assertNull("'$entry'", AllowedHosts.parse(listOf(entry)))
    }
}
