package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.OutsideTextError

/** Why a request that decodes is refused: a number out of range, or a broken rule of a text. */
internal enum class Fault { BadId, BadDelay, Empty, TooLong, BadCharacter }

/** The text a [Fault] names: the Rust `Field`. */
internal enum class Field { ChannelId, ChannelName, Title, Text, PublicTitle }

/**
 * A request was refused. It names the fault and the field and never the text, so it is safe to let
 * it travel up a stack.
 */
internal class RequestRefusal(val fault: Fault, val field: Field?) :
    Exception(if (field == null) fault.name else "${fault.name}(${field.name})")

/** How much a channel's notifications ask for attention: the Rust `Importance`. */
internal enum class Importance { Silent, Normal, Urgent }

/** The channel of a notification. A null [name] is the default channel's, the app's label. */
internal class NoticeChannel(val id: String, val name: String?, val importance: Importance)

/**
 * A notification as it was read from the wire. The texts leave the app: they are shown outside it
 * and read by apps with notification access. [toString] prints lengths and numbers.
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

/** A show: its [id] and its [notice]. */
internal class ShowRequest(val id: Int, val notice: Notice)

/**
 * A schedule: its [id], its [notice], in how many ms it is due, and [message], the same
 * notification as the message of a show, which is what the alarm carries. Whoever has the request
 * zero-fills [message] after use.
 */
internal class ScheduleRequest(
    val id: Int,
    val afterMs: Long,
    val notice: Notice,
    val message: ByteArray,
)

/**
 * The requests, their limits and their checks: plain Kotlin with no Android class. The constants
 * are the twins of the Rust crate's (`plugins/notifications/rust/src/limits.rs`), each under the
 * same name. Every message is hostile input: a refusal is a [RequestRefusal] or a
 * [DecodeException], and both are answered as a bad message. What an alarm carries is read by the
 * same [readShow].
 */
internal object NoticeRequests {
    /**
     * How many ids there are, 0 to 23, for shown and scheduled notifications together. The Rust
     * twin is `MAX_NOTIFICATIONS`.
     */
    const val MAX_NOTIFICATIONS = 24

    /**
     * The longest title, public title and channel name, in UTF-8 bytes. The Rust twin is
     * `MAX_TITLE_BYTES`.
     */
    const val MAX_TITLE_BYTES = 96

    /** The longest text, in UTF-8 bytes. The Rust twin is `MAX_TEXT_BYTES`. */
    const val MAX_TEXT_BYTES = 192

    /** The longest channel id, in bytes. The Rust twin is `MAX_CHANNEL_ID_BYTES`. */
    const val MAX_CHANNEL_ID_BYTES = 32

    /** The longest delay of a schedule: 30 days. The Rust twin is `MAX_SCHEDULE_AHEAD_MS`. */
    const val MAX_SCHEDULE_AHEAD_MS = 2_592_000_000L

    /**
     * How long after its post a show is answered. The Rust half sends the next one then, which
     * keeps an app under the 5 posts a second Android takes. The Rust twin is
     * `MIN_SHOW_INTERVAL_MS`.
     */
    const val MIN_SHOW_INTERVAL_MS = 1_250L

    /** The largest message, in both directions. The Rust twin is `MAX_MESSAGE_BYTES`. */
    const val MAX_MESSAGE_BYTES = 1_024

    /** Every id there is. */
    val EVERY_ID: List<Int> = (0 until MAX_NOTIFICATIONS).toList()

    /** The channel id that needs no name. */
    private const val DEFAULT_CHANNEL_ID = "default"

    /** A u8 and a u32: the version and the id that a show and a schedule both start with. */
    private const val HEAD_BYTES = 5

    /** The u32 of the delay, which a schedule has after them and a show has not. */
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

    /** The message of a schedule without its delay, which is the message of a show. */
    private fun showMessage(schedule: ByteArray): ByteArray {
        val message = ByteArray(schedule.size - DELAY_BYTES)
        schedule.copyInto(message, 0, 0, HEAD_BYTES)
        schedule.copyInto(message, HEAD_BYTES, HEAD_BYTES + DELAY_BYTES, schedule.size)
        return message
    }

    /** Refused before anything behind it is read: another version can have another layout. */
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

    /** The rules of a text, and that it shows something. */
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
