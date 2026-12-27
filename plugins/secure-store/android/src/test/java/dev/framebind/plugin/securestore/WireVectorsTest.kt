package dev.framebind.plugin.securestore

import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.WireVectors
import dev.framebind.host.plugin.WireVectors.hexField
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * Every line of `plugins/secure-store/wire-vectors.txt`, which the Rust half's tests read too, and
 * the codes and sentences in its head. A valid request goes through the plugin and has to be
 * understood as its fields say; a valid reply is written from its fields; an invalid request is
 * refused as the line says, with nothing asked of the system. This half reads no reply, so the
 * invalid replies are counted only.
 */
class WireVectorsTest {
    @get:Rule val temporary = TemporaryFolder()

    private val methods = listOf("put", "get", "delete", "clear", "security", "unlock")
    private val replies = methods.map { "$it-reply" }

    @Test
    fun everyValidRequestIsUnderstood() {
        val lines = WireVectors.sections().valid.filter { it.method in methods }
        assertEquals(24, lines.size)
        for (line in lines) checkRequest(line)
    }

    private fun checkRequest(line: WireVectors.Line) {
        val fields = fieldsOf(line.middle)
        val what = "${line.method} ${line.middle.take(60)}"
        val request = Request(methods.indexOf(line.method) + 1, hexField(line.last))
        val switches = fields["switches"]?.toInt(16) ?: 0
        val name = fields["name"]?.let(::expanded)
        val secret = fields["secret"]?.let(::hexField)
        val written = when (line.method) {
            "put" -> put(name!!, secret!!, switches)
            "get" -> get(name!!, switches)
            "delete" -> delete(name!!)
            "clear" -> clear()
            "security" -> security(switches)
            else -> unlock(switches)
        }
        assertArrayEquals(what, request.payload, written.payload)

        val plugin = FakeSystem(temporary.newFolder()).plugin()
        when (line.method) {
            "put" -> {
                assertEquals(what, DONE, plugin.ask(request))
                assertEquals(what, found(secret!!), plugin.ask(get(name!!)))
            }
            "get" -> {
                plugin.ask(put(name!!, SECRET))
                assertEquals(what, found(SECRET), plugin.ask(request))
            }
            "delete" -> {
                plugin.ask(put(name!!, SECRET))
                assertEquals(what, deleted(true), plugin.ask(request))
            }
            "security" -> assertEquals(what, heldBy(KeyHolder.NOT_MADE), plugin.ask(request))
            else -> assertEquals(what, DONE, plugin.ask(request))
        }
    }

    @Test
    fun everyValidReplyIsWritten() {
        val lines = WireVectors.sections().valid.filter { it.method in replies }
        assertEquals(18, lines.size)
        var ours = 0
        for (line in lines) {
            val written = replyOf(line) ?: continue
            assertArrayEquals(line.middle.take(60), hexField(line.last), written)
            ours++
        }
        // The rest: the readers and the holders of the key that only other platforms have.
        assertEquals(lines.size - 4, ours)
    }

    private fun replyOf(line: WireVectors.Line): ByteArray? {
        val fields = fieldsOf(line.middle)
        return when (line.method) {
            "get-reply" -> {
                val found = fields.getValue("found")
                if (found == "none") StoreReply.none() else StoreReply.found(hexField(found))
            }
            "delete-reply" -> StoreReply.deleted(fields.getValue("deleted").toBooleanStrict())
            "security-reply" -> {
                val key = fields.getValue("key").replace('-', '_').uppercase()
                val holder = KeyHolder.entries.find { it.name == key }
                val isOurs = fields["readers"] == "this-app" && holder != null
                if (isOurs) StoreReply.security(holder) else null
            }
            else -> StoreReply.empty()
        }
    }

    @Test
    fun everyInvalidRequestIsRefused() {
        val invalid = WireVectors.sections().invalid
        val lines = invalid.filter { it.method in methods }
        assertTrue("found ${lines.size}", lines.size >= 77)
        for (line in lines) {
            val system = FakeSystem(temporary.newFolder())
            val request = Request(methods.indexOf(line.method) + 1, hexField(line.middle))
            val expected = if (line.last == "BadMessage") {
                PluginAnswer.BadMessage
            } else {
                refused(codesOfTheFile().getValue(line.last))
            }
            val what = "${line.method} ${line.middle.take(60)}"
            assertEquals(what, expected, system.plugin().ask(request))
            assertEquals(what, emptyList<String>(), system.steps.seen)
            assertEquals(what, 0, system.copies.size)
        }
        val skipped = invalid.count { it.method in replies }
        assertEquals(invalid.size, lines.size + skipped)
    }

    @Test
    fun theCodesAreTheFiles() {
        val codes = codesOfTheFile()
        assertEquals(StoreErrorCode.entries, codes.values.sortedBy { it.code })
    }

    /** The table of codes in the file's head, by the names there; each row's sentence is ours. */
    private fun codesOfTheFile(): Map<String, StoreErrorCode> {
        val row = Regex("""(?m)^#   code (\d+) (\w+): (.+)$""")
        return row.findAll(WireVectors.text()).associate { found ->
            val (number, name, sentence) = found.destructured
            val code = StoreErrorCode.entries.single { it.code == number.toInt() }
            assertEquals(name, sentence, code.message)
            assertEquals(name.uppercase(), code.name.replace("_", ""))
            name to code
        }
    }

    @Test
    fun anUnknownMethodIsNotAnswered() {
        val plugin = FakeSystem(temporary.newFolder()).plugin()
        for (method in listOf(-1, 0, 7, Int.MAX_VALUE)) {
            val answer = plugin.ask(Request(method, byteArrayOf(1)))
            assertEquals(PluginAnswer.UnknownMethod, answer)
        }
    }

    @Test
    fun theLargestPutFitsTheChannel() {
        val largest = put("n".repeat(64), ByteArray(16_384) { 1 }, 3)
        assertEquals(16_458, largest.payload.size)
        assertTrue(largest.payload.size <= SecureStorePlugin.MAX_MESSAGE_BYTES)
    }

    private fun fieldsOf(fields: String): Map<String, String> =
        if (fields == "-") {
            emptyMap()
        } else {
            fields.split(" | ").associate { it.substringBefore('=') to it.substringAfter('=') }
        }

    /** A text value: a character followed by `{n}` is n of it. */
    private fun expanded(text: String): String =
        Regex("""(.)\{(\d+)\}""").replace(text) { found ->
            found.groupValues[1].repeat(found.groupValues[2].toInt())
        }

    private companion object {
        val SECRET = "secret".toByteArray()
    }
}
