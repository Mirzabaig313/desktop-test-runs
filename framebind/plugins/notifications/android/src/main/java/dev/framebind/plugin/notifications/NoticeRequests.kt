package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.OutsideTextError

internal enum class Fault { BadId, BadDelay, Empty, TooLong, BadCharacter }

internal enum class Field { ChannelId, ChannelName, Title, Text, PublicTitle }

/** Names the fault and field, never the text. */
internal class RequestRefusal(val fault: Fault, val field: Field?) :
    Exception(if (field == null) fault.name else "${fault.name}(${field.name})")

internal enum class Importance { Silent, Normal, Urgent }

/** A null [name] means the default channel, named after the app. */
internal class NoticeChannel(val id: String, val name: String?, val importance: Importance)

/**
 * The texts are visible outside the app and to apps with notification access. [toString] prints
 * none.
 */
internal class Notice(
    val channel: NoticeChannel,
    val title: String,
    val text: String?,
    val place: Long,
    val lockScreen: LockScreen,
) {
    override fun toString(): String =
        "Notice(titleBytes=${OutsideText.utf8Length(title)}, " +
            "textBytes=${text?.let(OutsideText::utf8Length)}, place=$place, " +
            "lock=${lockScreen.javaClass.simpleName})"
}

internal class ShowRequest(val id: Int, val notice: Notice)

/**
 * [message] is the same notification as a show message, which the alarm carries. The holder
 * zero-fills it.
 */
internal class ScheduleRequest(
    val id: Int,
    val afterMs: Long,
    val notice: Notice,
    val message: ByteArray,
)

/**
 * The requests and their limits, which are the Rust crate's (`limits.rs`), under the same names.
 * Messages are hostile input. An alarm's message is read by the same [readShow].
 */
internal object NoticeRequests {
    /** Ids 0 to 23, shown and scheduled together. */
    const val MAX_NOTIFICATIONS = 24

    /** UTF-8 bytes. */
    const val MAX_TITLE_BYTES = 96

    /** UTF-8 bytes. */
    const val MAX_TEXT_BYTES = 192

    const val MAX_CHANNEL_ID_BYTES = 32

    const val MAX_SCHEDULE_AHEAD_MS = 2_592_000_000L

    /**
     * The Rust half sends the next show at the answer, which keeps the app under Android's 5 posts
     * a second.
     */
    const val MIN_SHOW_INTERVAL_MS = 1_250L

    const val MAX_MESSAGE_BYTES = 1_024

    val EVERY_ID: List<Int> = (0 until MAX_NOTIFICATIONS).toList()

    private const val DEFAULT_CHANNEL_ID = "default"

    /** u8 version, u32 id. */
    private const val HEAD_BYTES = 5

    /** Only a schedule has the u32 delay. */
    private const val DELAY_BYTES = 4

    fun readShow(payload: ByteArray): ShowRequest {
        val reader = MessageReader(payload)
        readVersion(reader)
        val id = reader.u32()
        val notice = readNotice(reader)
        reader.finish()
        checkNotice(notice)
        return ShowRequest(checkId(id), notice)
    }

    fun readSchedule(payload: ByteArray): ScheduleRequest {
        val reader = MessageReader(payload)
        readVersion(reader)
        val id = reader.u32()
        val afterMs = reader.u32()
        val notice = readNotice(reader)
        reader.finish()
        if (afterMs !in 1..MAX_SCHEDULE_AHEAD_MS) throw RequestRefusal(Fault.BadDelay, null)
        checkNotice(notice)
        return ScheduleRequest(checkId(id), afterMs, notice, showMessage(payload))
    }

    fun readRemove(payload: ByteArray): Int {
        val reader = MessageReader(payload)
        val id = reader.u32()
        reader.finish()
        return checkId(id)
    }

    fun readEmpty(payload: ByteArray) = MessageReader(payload).finish()

    private fun showMessage(schedule: ByteArray): ByteArray {
        val message = ByteArray(schedule.size - DELAY_BYTES)
        schedule.copyInto(message, 0, 0, HEAD_BYTES)
        schedule.copyInto(message, HEAD_BYTES, HEAD_BYTES + DELAY_BYTES, schedule.size)
        return message
    }

    /** Checked first, since another version may have another layout. */
    private fun readVersion(reader: MessageReader) {
        if (reader.u8() != NoticeWire.VERSION) throw DecodeException(DecodeException.Kind.BadTag)
    }

    private fun readNotice(reader: MessageReader): Notice {
        val channel = NoticeChannel(
            id = reader.str(),
            name = if (reader.option()) reader.str() else null,
            importance = Importance.entries.getOrNull(reader.u8())
                ?: throw DecodeException(DecodeException.Kind.BadTag),
        )
        return Notice(
            channel = channel,
            title = reader.str(),
            text = if (reader.option()) reader.str() else null,
            place = reader.u32(),
            lockScreen = OutsideText.readLockScreen(reader),
        )
    }

    private fun checkId(id: Long): Int {
        if (id !in 0 until MAX_NOTIFICATIONS) throw RequestRefusal(Fault.BadId, null)
        return id.toInt()
    }

    private fun checkNotice(notice: Notice) {
        checkChannelId(notice.channel.id)
        val name = notice.channel.name
        when {
            name != null -> checkTitle(name, Field.ChannelName)
            notice.channel.id != DEFAULT_CHANNEL_ID ->
                throw RequestRefusal(Fault.Empty, Field.ChannelName)
        }
        checkTitle(notice.title, Field.Title)
        notice.text?.let { checkText(it, Field.Text, MAX_TEXT_BYTES) }
        val publicTitle = (notice.lockScreen as? LockScreen.UnlessUserHides)?.publicTitle
        publicTitle?.let { checkTitle(it, Field.PublicTitle) }
    }

    private fun checkChannelId(id: String) {
        val fault = when {
            id.isEmpty() -> Fault.Empty
            OutsideText.utf8Length(id) > MAX_CHANNEL_ID_BYTES -> Fault.TooLong
            !id.all { it in 'a'..'z' || it in '0'..'9' || it == '_' } -> Fault.BadCharacter
            else -> return
        }
        throw RequestRefusal(fault, Field.ChannelId)
    }

    private fun checkTitle(title: String, field: Field) {
        checkText(title, field, MAX_TITLE_BYTES)
        if (!OutsideText.showsSomething(title)) throw RequestRefusal(Fault.Empty, field)
    }

    private fun checkText(text: String, field: Field, maxBytes: Int) {
        val fault = when (OutsideText.checkOutsideText(text, maxBytes)) {
            null -> return
            OutsideTextError.TooLong -> Fault.TooLong
            OutsideTextError.BadCharacter -> Fault.BadCharacter
        }
        throw RequestRefusal(fault, field)
    }
}
