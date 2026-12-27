package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.PermissionState
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.WireVectors
import dev.framebind.host.plugin.WireVectors.hexField
import dev.framebind.host.plugin.WireVectors.hexText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Every line of `plugins/notifications/wire-vectors.txt`, the contract of every half. A valid
 * request is written by the reference [RequestWriter] and read back by [NoticeRequests]; a reply
 * and an event are written by [NoticeWire]; an invalid request is refused for the reason its line
 * names, and the plugin answers it as a bad message and does nothing. The Kotlin half reads no
 * reply and no event, so their invalid lines are counted and skipped.
 */
class WireVectorsTest {
    private val sections = WireVectors.sections()

    @Test
    fun theFileHasEveryMethod() {
        val valid = sections.valid.map { it.method }.toSet()
        assertEquals((METHODS.keys + REPLIES + "tapped"), valid)
        val refused = sections.invalid.map { it.method }.toSet()
        for (method in METHODS.keys) assertTrue(method, method in refused)
        assertTrue(sections.valid.size >= 48)
        assertTrue(sections.invalid.size >= 100)
    }

    @Test
    fun everyValidRequestReadsBack() {
        for (line in sections.valid.filter { it.method in METHODS }) {
            val fields = VectorFields(line.middle)
            val bytes = hexField(line.last)
            assertEquals(line.middle, hexText(bytes), hexText(write(line.method, fields)))
            assertEquals(line.middle, hexText(bytes), hexText(rewrite(line.method, bytes)))
        }
    }

    @Test
    fun everyValidReplyMatchesItsLine() {
        for (line in sections.valid.filter { it.method in REPLIES + "tapped" }) {
            val written = answer(line.method, VectorFields(line.middle))
            assertEquals("${line.method} ${line.middle}", line.last, hexText(written))
        }
    }

    @Test
    fun everyInvalidRequestIsRefusedForItsReason() {
        for (line in sections.invalid.filter { it.method in METHODS }) {
            val refusal = try {
                rewrite(line.method, hexField(line.middle))
                "none"
            } catch (e: DecodeException) {
                "BadMessage"
            } catch (e: RequestRefusal) {
                e.fault.name + (e.field?.let { ":" + FIELD_NAMES.getValue(it) } ?: "")
            }
            assertEquals("${line.method} ${line.middle}", line.last, refusal)
        }
    }

    @Test
    fun everyInvalidRequestIsABadMessage() {
        val rig = Rig().attach()
        rig.phone.seed(1)
        for (line in sections.invalid.filter { it.method in METHODS }) {
            val call = rig.call(METHODS.getValue(line.method), hexField(line.middle))
            val answers = rig.answersOf(call.id)
            assertEquals(line.middle, listOf<PluginAnswer>(PluginAnswer.BadMessage), answers)
        }
        assertEquals(listOf("held 1"), rig.phone.log + "held ${rig.phone.ids().single()}")
        assertEquals(0, rig.mainThread.size)
        assertTrue(rig.host.permissionStateRequests.isEmpty())
    }

    @Test
    fun theOtherInvalidLinesAreRepliesAndEvents() {
        val skipped = sections.invalid.map { it.method }.filter { it !in METHODS }.toSet()
        assertTrue(skipped.toString(), (REPLIES + "tapped").containsAll(skipped))
    }

    private fun write(method: String, f: VectorFields): ByteArray = when (method) {
        "show" -> RequestWriter.show(f.value("id").toLong(), f.notice())
        "schedule" ->
            RequestWriter.schedule(f.value("id").toLong(), f.value("after").toLong(), f.notice())
        "remove" -> RequestWriter.remove(f.value("id").toLong())
        else -> ByteArray(0)
    }

    /** What the reader under test made of [bytes], written again. */
    private fun rewrite(method: String, bytes: ByteArray): ByteArray = when (method) {
        "show" -> NoticeRequests.readShow(bytes)
            .let { RequestWriter.show(it.id.toLong(), it.notice) }
        "schedule" -> NoticeRequests.readSchedule(bytes)
            .let { RequestWriter.schedule(it.id.toLong(), it.afterMs, it.notice) }
        "remove" -> RequestWriter.remove(NoticeRequests.readRemove(bytes).toLong())
        else -> ByteArray(0).also { NoticeRequests.readEmpty(bytes) }
    }

    private fun answer(method: String, f: VectorFields): ByteArray = when (method) {
        "show-reply", "schedule-reply" -> NoticeWire.outcomeReply(
            when (f.value("outcome")) {
                "done" -> NoticeWire.OUTCOME_DONE
                "notifications-off" -> NoticeWire.OUTCOME_NOTIFICATIONS_OFF
                "channel-off" -> NoticeWire.OUTCOME_CHANNEL_OFF
                // Android schedules, so its half never says so.
                "not-on-this-system" -> 3
                else -> error("unknown outcome")
            },
        )
        "access-reply", "request-access-reply" -> NoticeWire.accessReply(
            when (f.value("state")) {
                "granted" -> PermissionState.GRANTED
                "denied" -> PermissionState.DENIED
                "blocked" -> PermissionState.BLOCKED
                "not-declared" -> PermissionState.NOT_DECLARED
                else -> error("unknown state")
            },
        )
        "open-settings-reply" -> NoticeWire.openedReply(f.flag("opened"))
        "abilities-reply" -> NoticeWire.abilitiesReply(
            Abilities(
                f.flag("hides_on_lock_screen"), f.flag("schedules_while_closed"),
                f.flag("tells_place_of_tap"), f.flag("reports_when_off"),
                f.flag("asks_permission"),
            ),
        )
        "tapped" -> NoticeWire.tapped(Tap(f.value("id").toInt(), f.value("place").toLong()))
        "remove-reply", "clear-reply" -> ByteArray(0)
        else -> error("no writer for $method")
    }

    private companion object {
        /** The numbers of the file's header, not of the code. */
        val METHODS = mapOf(
            "show" to 1, "schedule" to 2, "remove" to 3, "clear" to 4, "access" to 5,
            "request-access" to 6, "open-settings" to 7, "abilities" to 8,
        )
        val REPLIES = METHODS.keys.map { "$it-reply" }.toSet()
        val FIELD_NAMES = mapOf(
            Field.ChannelId to "channel-id", Field.ChannelName to "channel-name",
            Field.Title to "title", Field.Text to "text", Field.PublicTitle to "public-title",
        )
    }
}
