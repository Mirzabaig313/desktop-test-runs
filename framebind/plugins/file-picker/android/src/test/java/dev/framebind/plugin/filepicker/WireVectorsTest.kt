package dev.framebind.plugin.filepicker

import android.content.Intent
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.WireVectors
import dev.framebind.host.plugin.WireVectors.hexField
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The vectors the Rust tests read too. Kotlin never reads a reply, so the invalid `pick-reply`
 * lines are only counted.
 */
class WireVectorsTest {
    @Test
    fun theVectorsMatch() {
        val (valid, invalid) = WireVectors.sections().let { it.valid to it.invalid }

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
            assertEquals(v.middle, 3, codeOf(h.call(hexField(v.middle)).answer()))
            assertFalse(h.pickerStarted())
        }
        val skipped = invalid.count { it.method == "pick-reply" }
        assertTrue(skipped >= 19)
        assertEquals(invalid.size, refused.size + skipped)
    }

    private fun checkRequest(v: WireVectors.Line) {
        val field = v.middle.removePrefix("types=")
        require(field != v.middle) { "bad fields" }
        val types = if (field == "-") emptyList() else text(field).split(",")
        val bytes = hexField(v.last)
        assertTrue(v.middle, requestOf(types).contentEquals(bytes))
        val h = Harness(FakeSource())
        h.call(bytes)
        h.picker()
        assertEquals(v.middle, types, h.source.requests.single().types)
    }

    private fun checkReply(v: WireVectors.Line) {
        val expected = hexField(v.last)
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
        val data = hexField(pairs[3][1])
        val read = FakeRead(data, name = text(pairs[1][1]), type = text(pairs[2][1]))
        val h = Harness(FakeSource(FakeDocument(read = read)))
        val answer = h.pickAndRead() as? PluginAnswer.Reply ?: error("not a reply")
        assertTrue(v.middle.take(80), answer.payload.contentEquals(expected))
    }

    /** `-` is empty; a character followed by `{n}` is repeated n times. */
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
}
