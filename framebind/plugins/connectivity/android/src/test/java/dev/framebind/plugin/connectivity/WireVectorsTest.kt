package dev.framebind.plugin.connectivity

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.TestPluginHost
import dev.framebind.host.plugin.WireVectors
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
    private class Line(val method: String, val middle: String, val last: String)

    private fun sections(): Pair<List<Line>, List<Line>> {
        val valid = ArrayList<Line>()
        val invalid = ArrayList<Line>()
        var inInvalid = false
        for (line in WireVectors.text().lines()) {
            if (line == "# invalid") {
                inInvalid = true
                continue
            }
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(" => ")
            require(parts.size == 3) { "bad vector line" }
            (if (inInvalid) invalid else valid) += Line(parts[0], parts[1], parts[2])
        }
        return valid to invalid
    }

    @Test
    fun theVectorsMatch() {
        val (valid, invalid) = sections()
        assertEquals(1, ConnectivityModel.STATE)
        assertEquals(1, ConnectivityModel.EVENT_CHANGED)

        val requests = valid.filter { it.method == "state" }
        assertEquals(1, requests.size)
        for (v in requests) assertTrue(stateCall(hexBytes(v.last)) is PluginAnswer.Reply)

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
            assertEquals(v.middle, PluginAnswer.BadMessage, stateCall(hexBytes(v.middle)))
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

    private fun hexBytes(hex: String): ByteArray {
        if (hex == "-") return ByteArray(0)
        require(hex.length % 2 == 0) { "odd hex" }
        return ByteArray(hex.length / 2) { hex.substring(it * 2, it * 2 + 2).toInt(16).toByte() }
    }

    private fun hexText(bytes: ByteArray): String =
        if (bytes.isEmpty()) "-" else bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }

    private companion object {
        val KINDS = listOf("none", "wifi", "cellular", "wired", "other")
    }
}
