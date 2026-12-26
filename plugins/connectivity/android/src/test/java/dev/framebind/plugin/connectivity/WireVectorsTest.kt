package dev.framebind.plugin.connectivity

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import dev.framebind.host.plugin.WireVectors
import dev.framebind.host.plugin.WireVectors.hexField
import dev.framebind.host.plugin.WireVectors.hexText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every line of `plugins/connectivity/wire-vectors.txt`, the file the Rust half's tests read too
 * (through `:host`'s [WireVectors], from the path `android/gradle/wire-vectors.gradle.kts`
 * gives). A `state` request goes through the plugin; a `state-reply` or `changed` line is
 * written by [ConnectivityModel.write] from its fields. The Kotlin half never reads a reply or
 * an event, so the invalid lines of those two are counted and skipped.
 */
class WireVectorsTest {
    @Test
    fun theVectorsMatch() {
        val (valid, invalid) = WireVectors.sections().let { it.valid to it.invalid }
        assertEquals(1, ConnectivityModel.STATE)
        assertEquals(1, ConnectivityModel.EVENT_CHANGED)

        val requests = valid.filter { it.method == "state" }
        assertEquals(1, requests.size)
        for (v in requests) assertTrue(stateCall(hexField(v.last)) is PluginAnswer.Reply)

        val written = valid.filter { it.method == "state-reply" || it.method == "changed" }
        assertEquals(valid.size, requests.size + written.size)
        assertTrue(written.size >= 11)
        for (v in written) {
            assertEquals(v.middle, v.last, hexText(ConnectivityModel.write(parse(v.middle))))
        }

        val refused = invalid.filter { it.method == "state" }
        assertTrue(refused.isNotEmpty())
        for (v in refused) {
            assertEquals("BadMessage", v.last)
            assertEquals(v.middle, PluginAnswer.BadMessage, stateCall(hexField(v.middle)))
        }
        val skipped = invalid.count { it.method == "state-reply" || it.method == "changed" }
        assertTrue(skipped >= 17)
        assertEquals(invalid.size, refused.size + skipped)
    }

    /** A `state` call with [payload] to a plugin on a fake network. */
    private fun stateCall(payload: ByteArray): PluginAnswer? {
        val plugin = ConnectivityPlugin { FakeNetworkSource() }
        plugin.onAttach(TestPluginHost())
        var answer: PluginAnswer? = null
        val call = PluginTesting.forTest(plugin, 1, ConnectivityModel.STATE, payload) {
            answer = it
        }
        PluginTesting.runOnCall(plugin, call)
        return answer
    }

    /** The `online | metered | kind` fields of a line, each key once and in that order. */
    private fun parse(fields: String): ConnectivityState {
        val pairs = fields.split(" | ").map { it.split("=") }
        require(pairs.map { it[0] } == listOf("online", "metered", "kind")) { "bad fields" }
        return ConnectivityState(
            online = pairs[0][1].toBooleanStrict(),
            metered = pairs[1][1].toBooleanStrict(),
            kind = KINDS.indexOf(pairs[2][1]).also { require(it >= 0) { "bad kind" } },
        )
    }

    private companion object {
        val KINDS = listOf("none", "wifi", "cellular", "wired", "other")
    }
}
