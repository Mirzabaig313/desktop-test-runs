package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.WireVectors
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * Every line of `plugins/live-update/wire-vectors.txt`, the file the Rust half's tests read too
 * (read through `:host`'s [WireVectors], from the path `android/gradle/wire-vectors.gradle.kts`
 * gives). A valid request is written by the reference [ShowEncoder] and read back by
 * [LiveContentModel]; a reply is written by [LiveWire]; a refused request must be refused for the
 * reason the line names. The Kotlin half never reads a reply, so the invalid reply lines are
 * counted and skipped.
 */
class WireVectorsTest {
    private class Valid(val method: String, val fields: String, val hex: String)

    private class Invalid(val method: String, val hex: String, val refusal: String)

    private class Vectors(val valid: List<Valid>, val invalid: List<Invalid>)

    private val vectors: Vectors by lazy { parse() }

    private fun parse(): Vectors {
        val text = WireVectors.text()
        val valid = ArrayList<Valid>()
        val invalid = ArrayList<Invalid>()
        var inInvalid = false
        for (line in text.lines()) {
            if (line == "# invalid") {
                inInvalid = true
                continue
            }
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(" => ")
            require(parts.size == 3) { "bad vector line" }
            if (inInvalid) invalid += Invalid(parts[0], parts[1], parts[2])
            else valid += Valid(parts[0], parts[1], parts[2])
        }
        return Vectors(valid, invalid)
    }

    @Test
    fun theFileHoldsBothSectionsAndEveryMethod() {
        assertTrue(vectors.valid.size > 45)
        assertTrue(vectors.invalid.size > 100)
        val methods = vectors.valid.map { it.method }.toSet()
        for (m in REQUESTS + REPLIES) assertTrue("no valid line for $m", m in methods)
        val refused = vectors.invalid.map { it.method }.toSet()
        for (m in REQUESTS) assertTrue("no invalid line for $m", m in refused)
    }

    @Test
    fun everyValidRequestIsWrittenAndReadBack() {
        var checked = 0
        for (v in vectors.valid.filter { it.method in REQUESTS }) {
            val bytes = hexBytes(v.hex)
            assertEquals(v.method, v.hex, hexText(encode(v.method, v.fields)))
            readRequest(v.method, bytes)
            checked++
        }
        assertTrue(checked > 25)
    }

    @Test
    fun aShowReadWritesBackTheSameBytes() {
        for (v in vectors.valid.filter { it.method == "show" }) {
            val request = LiveContentModel.readShow(hexBytes(v.hex))
            assertEquals(v.fields, v.hex, hexText(ShowEncoder.show(request.id, request.content)))
        }
    }

    @Test
    fun namesAndIdsReadBackAsWritten() {
        for (v in vectors.valid.filter { it.method == "set-channel-name" }) {
            assertEquals(field(v.fields, "name"), LiveContentModel.readChannelName(hexBytes(v.hex)))
        }
        for (v in vectors.valid.filter { it.method == "end" }) {
            assertEquals(field(v.fields, "id").toLong(), LiveContentModel.readEnd(hexBytes(v.hex)))
        }
    }

    @Test
    fun everyValidReplyMatchesItsLine() {
        var checked = 0
        for (v in vectors.valid.filter { it.method in REPLIES }) {
            assertEquals(v.fields, v.hex, hexText(reply(v.method, v.fields)))
            checked++
        }
        assertTrue(checked >= 18)
    }

    @Test
    fun everyInvalidRequestIsRefusedForItsReason() {
        var checked = 0
        for (v in vectors.invalid.filter { it.method in REQUESTS }) {
            val refusal = try {
                readRequest(v.method, hexBytes(v.hex))
                fail("${v.method} ${v.hex} was read")
                ""
            } catch (e: DecodeException) {
                "BadMessage"
            } catch (e: ContentRefusal) {
                e.vectorName
            }
            assertEquals("${v.method} ${v.hex}", v.refusal, refusal)
            checked++
        }
        assertTrue(checked > 80)
    }

    @Test
    fun theInvalidRepliesAreSkipped() {
        val skipped = vectors.invalid.count { it.method in REPLIES }
        assertTrue(skipped >= 20)
        val requests = vectors.invalid.count { it.method in REQUESTS }
        assertEquals(vectors.invalid.size, skipped + requests)
    }

    @Test
    fun theMethodNumbersAreThoseOfTheHeader() {
        assertEquals(1, LiveWire.ACCESS)
        assertEquals(2, LiveWire.REQUEST_NOTIFICATIONS)
        assertEquals(3, LiveWire.OPEN_PROMOTION_SETTINGS)
        assertEquals(4, LiveWire.SET_CHANNEL_NAME)
        assertEquals(5, LiveWire.SHOW)
        assertEquals(6, LiveWire.END)
        assertEquals(7, LiveWire.END_ALL)
    }

    private fun readRequest(method: String, bytes: ByteArray) {
        when (method) {
            "show" -> LiveContentModel.readShow(bytes)
            "set-channel-name" -> LiveContentModel.readChannelName(bytes)
            "end" -> LiveContentModel.readEnd(bytes)
            else -> LiveContentModel.readEmpty(bytes)
        }
    }

    private fun encode(method: String, fields: String): ByteArray = when (method) {
        "show" -> {
            val f = pairs(fields, SHOW_KEYS)
            ShowEncoder.show(f.getValue("id").toLong(), parseContent(f))
        }
        "set-channel-name" -> MessageWriter().str(field(fields, "name")).finish()
        "end" -> MessageWriter().u32(field(fields, "id").toLong()).finish()
        else -> ByteArray(0)
    }

    private fun reply(method: String, fields: String): ByteArray {
        if (fields == "-") return ByteArray(0)
        val f = pairs(fields, REPLY_KEYS.getValue(method))
        return when (method) {
            "access-reply", "request-notifications-reply" -> LiveWire.accessReply(
                f.getValue("notifications").toBooleanStrict(),
                listOf("allowed", "not-allowed", "unsupported").indexOf(f.getValue("promotion")),
                f.getValue("platform_level").toLong(),
            )
            "open-promotion-settings-reply" ->
                LiveWire.openedReply(f.getValue("opened").toBooleanStrict())
            "show-reply" -> LiveWire.showReply(
                listOf("shown", "notifications-off", "channel-off", "removed")
                    .indexOf(f.getValue("outcome")),
                listOf("promoted", "requested", "not-allowed", "unsupported")
                    .indexOf(f.getValue("promotion")),
            )
            else -> error("no reply writer for $method")
        }
    }

    /** The `key=value` pairs of [fields]; a key outside [allowed] or given twice fails. */
    private fun pairs(fields: String, allowed: Set<String>): Map<String, String> {
        val out = LinkedHashMap<String, String>()
        for (pair in fields.split(" | ")) {
            val at = pair.indexOf('=')
            require(at > 0) { "no key in a field" }
            val key = pair.substring(0, at)
            require(key in allowed) { "unknown key $key" }
            require(out.put(key, pair.substring(at + 1)) == null) { "key $key twice" }
        }
        return out
    }

    private fun field(fields: String, key: String) = pairs(fields, setOf(key)).getValue(key)

    private fun parseContent(f: Map<String, String>) = LiveContent(
        title = f.getValue("title"),
        text = f["text"],
        chipText = f["chip"],
        progress = f["progress"]?.let(::parseProgress) ?: Progress.None,
        countdownMs = f["countdown"]?.toLong(),
        lockScreen = f["lock"]?.let(::parseLock) ?: LockScreen.Hidden,
        staleAfterMs = f["stale"]?.toLong() ?: LiveContentModel.DEFAULT_STALE_AFTER_MS,
    )

    private fun parseProgress(text: String): Progress {
        val parts = text.split(':')
        return when (parts[0]) {
            "none" -> Progress.None
            "indeterminate" -> Progress.Indeterminate
            "determinate" -> {
                val (value, max) = parts[1].split('/')
                Progress.Determinate(value.toLong(), max.toLong())
            }
            "journey" -> Progress.Journey(
                parts[1].toLong(),
                items(parts[2]).map { Segment(it.first, it.second) },
                items(parts[3]).map { Point(it.first, it.second) },
            )
            else -> error("unknown progress $text")
        }
    }

    private fun items(text: String): List<Pair<Long, Long>> =
        if (text == "-") {
            emptyList()
        } else {
            text.split('+').map {
                val parts = it.split('/')
                require(parts.size == 2) { "an item is position/color" }
                parts[0].toLong() to parts[1].toLong(16)
            }
        }

    private fun parseLock(text: String): LockScreen {
        val at = text.indexOf(':')
        val kind = if (at < 0) text else text.substring(0, at)
        return when (kind) {
            "hidden" -> LockScreen.Hidden
            "shown" -> LockScreen.Shown
            "unless-hidden" -> LockScreen.UnlessUserHides(
                if (at < 0) null else text.substring(at + 1),
            )
            else -> error("unknown lock $text")
        }
    }

    private companion object {
        val SHOW_KEYS =
            setOf("id", "title", "text", "chip", "progress", "countdown", "lock", "stale")
        val REPLY_KEYS = mapOf(
            "access-reply" to setOf("notifications", "promotion", "platform_level"),
            "request-notifications-reply" to setOf("notifications", "promotion", "platform_level"),
            "open-promotion-settings-reply" to setOf("opened"),
            "show-reply" to setOf("outcome", "promotion"),
        )
        val REQUESTS = listOf(
            "access", "request-notifications", "open-promotion-settings", "set-channel-name",
            "show", "end", "end-all",
        )
        val REPLIES = listOf(
            "access-reply", "request-notifications-reply", "open-promotion-settings-reply",
            "set-channel-name-reply", "end-reply", "end-all-reply", "show-reply",
        )
    }
}
