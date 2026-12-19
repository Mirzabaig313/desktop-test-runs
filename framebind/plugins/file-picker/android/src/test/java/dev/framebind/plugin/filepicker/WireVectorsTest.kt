package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.WireVectors
import java.io.ByteArrayOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every line of `plugins/file-picker/wire-vectors.txt`, the file the Rust half's tests read too
 * (through `:host`'s [WireVectors], from the path `android/gradle/wire-vectors.gradle.kts`
 * gives). A valid `pick` line's bytes go through the plugin, which starts the picker with the
 * line's types, and this test's own [requestOf] must write the same bytes. A valid `pick-reply`
 * line is the plugin's reply when the picker is closed, or when the provider gives the line's
 * name, type and bytes. An invalid `pick` line is answered code 3 before any picker. The Kotlin
 * half never reads a reply, so the invalid `pick-reply` lines are counted and skipped.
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

        val requests = valid.filter { it.method == "pick" }
        assertTrue(requests.size >= 6)
        for (v in requests) checkRequest(v)

        val replies = valid.filter { it.method == "pick-reply" }
        assertTrue(replies.size >= 7)
        for (v in replies) checkReply(v)
        assertEquals(valid.size, requests.size + replies.size)

        val refused = invalid.filter { it.method == "pick" }
        assertTrue(refused.size >= 13)
        for (v in refused) {
            assertEquals("BadType", v.last)
            val h = Harness(FakeSource())
            assertEquals(v.middle, 3, codeOf(h.call(hexBytes(v.middle)).answer()))
            assertFalse(h.pickerStarted())
        }
        val skipped = invalid.count { it.method == "pick-reply" }
        assertTrue(skipped >= 19)
        assertEquals(invalid.size, refused.size + skipped)
    }

    private fun checkRequest(v: Line) {
        val field = v.middle.removePrefix("types=")
        require(field != v.middle) { "bad fields" }
        val types = if (field == "-") emptyList() else text(field).split(",")
        val bytes = hexBytes(v.last)
        assertTrue(v.middle, requestOf(types).contentEquals(bytes))
        val h = Harness(FakeSource())
        h.call(bytes)
        h.picker()
        assertEquals(v.middle, types, h.source.requests.single().types)
    }

    private fun checkReply(v: Line) {
        val expected = hexBytes(v.last)
        if (v.middle == "result=closed") {
            val h = Harness(FakeSource())
            val pending = h.pick()
            h.picker().answer(Harness.RESULT_CANCELED, null)
            assertEquals(PluginAnswer.Reply(expected), pending.answer())
            return
        }
        val pairs = v.middle.split(" | ").map { it.split("=", limit = 2) }
        require(pairs.map { it[0] } == listOf("result", "name", "type", "data")) { "bad fields" }
        require(pairs[0][1] == "picked") { "bad result" }
        val data = hexBytes(pairs[3][1])
        val read = FakeRead(data, name = text(pairs[1][1]), type = text(pairs[2][1]))
        val h = Harness(FakeSource(FakeDocument(read = read)))
        val answer = h.pickAndRead() as? PluginAnswer.Reply ?: error("not a reply")
        assertTrue(v.middle.take(80), answer.payload.contentEquals(expected))
    }

    /** A text value: `-` is empty, and a character followed by `{n}` is n of it. */
    private fun text(value: String): String {
        if (value == "-") return ""
        val out = StringBuilder()
        var i = 0
        while (i < value.length) {
            val c = value[i++]
            if (i < value.length && value[i] == '{') {
                val end = value.indexOf('}', i)
                repeat(value.substring(i + 1, end).toInt()) { out.append(c) }
                i = end + 1
            } else {
                out.append(c)
            }
        }
        return out.toString()
    }

    /** Hex: `-` is empty, and a byte followed by `{n}` is n of it. */
    private fun hexBytes(hex: String): ByteArray {
        if (hex == "-") return ByteArray(0)
        val out = ByteArrayOutputStream()
        var i = 0
        while (i < hex.length) {
            val byte = hex.substring(i, i + 2).toInt(16).toByte()
            i += 2
            var count = 1
            if (i < hex.length && hex[i] == '{') {
                val end = hex.indexOf('}', i)
                count = hex.substring(i + 1, end).toInt()
                i = end + 1
            }
            out.write(ByteArray(count) { byte })
        }
        return out.toByteArray()
    }
}
