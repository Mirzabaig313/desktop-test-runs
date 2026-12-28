package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.OutsideTextError

/** As the Rust `ContentError`. */
internal enum class Fault { EmptyTitle, TooLong, TooManyItems, OutOfRange, BadCharacter }

internal enum class Field {
    Title, Text, ChipText, PublicTitle, ChannelName, Progress, Segments, Points, Countdown,
    StaleAfter,
}

/** Names the fault and field, never the text. */
internal class ContentRefusal(val fault: Fault, val field: Field?) :
    Exception(if (field == null) fault.name else "${fault.name}(${field.name})") {
    /** As the shared vectors write it: `TooLong(Title)` or `EmptyTitle`. */
    val vectorName: String get() = message ?: fault.name
}

/** [length] in progress units, [color] as `0xRRGGBBAA`. */
internal class Segment(val length: Long, val color: Long)

/** [position] in progress units, [color] as `0xRRGGBBAA`. */
internal class Point(val position: Long, val color: Long)

internal sealed interface Progress {
    data object None : Progress

    data object Indeterminate : Progress

    class Determinate(val value: Long, val max: Long) : Progress

    class Journey(val value: Long, val segments: List<Segment>, val points: List<Point>) : Progress
}

/**
 * The content of one show. The texts are visible outside the app and to apps with notification
 * access; [toString] prints none.
 */
internal class LiveContent(
    val title: String,
    val text: String?,
    val chipText: String?,
    val progress: Progress,
    val countdownMs: Long?,
    val lockScreen: LockScreen,
    val staleAfterMs: Long,
) {
    override fun toString(): String =
        "LiveContent(titleBytes=${OutsideText.utf8Length(title)}, " +
            "textBytes=${text?.let(OutsideText::utf8Length)}, " +
            "chipBytes=${chipText?.let(OutsideText::utf8Length)}, " +
            "progress=${progress.javaClass.simpleName}, countdown=${countdownMs != null}, " +
            "lock=${lockScreen.javaClass.simpleName}, staleAfterMs=$staleAfterMs)"
}

internal class ShowRequest(val id: Long, val content: LiveContent)

/**
 * The limits of a live update and their checks. The limits are the Rust crate's (`limits.rs`),
 * under the same names. Messages are hostile input.
 */
internal object LiveContentModel {
    /** Live updates in play at once. */
    const val MAX_LIVE_UPDATES = 4

    /** UTF-8 bytes; also the public title and channel name. */
    const val MAX_TITLE_BYTES = 96

    /** UTF-8 bytes. */
    const val MAX_TEXT_BYTES = 192

    /** UTF-8 bytes. */
    const val MAX_CHIP_TEXT_BYTES = 28

    const val MAX_SEGMENTS = 10

    const val MAX_POINTS = 4

    /** Android takes an `int`. */
    const val MAX_PROGRESS = 2_147_483_647L

    const val MIN_STALE_AFTER_MS = 60_000L

    const val MAX_STALE_AFTER_MS = 86_400_000L

    const val DEFAULT_STALE_AFTER_MS = 120_000L

    const val MAX_COUNTDOWN_MS = 86_400_000L

    /** Time from a post to its answer, which paces Rust's next show. */
    const val MIN_UPDATE_INTERVAL_MS = 1_000L

    /** How long a countdown's notification outlives its end. */
    const val COUNTDOWN_GRACE_MS = 60_000L

    const val MAX_MESSAGE_BYTES = 1_024

    /**
     * Decodes the whole message, then applies every rule, as the Rust crate does. @throws
     * DecodeException if it does not decode. @throws ContentRefusal if the content breaks a rule.
     */
    fun readShow(payload: ByteArray): ShowRequest {
        val reader = MessageReader(payload)
        val id = reader.u32()
        val title = reader.str()
        val text = if (reader.option()) reader.str() else null
        val chipText = if (reader.option()) reader.str() else null
        val progress = readProgress(reader)
        val countdownMs = if (reader.option()) reader.u32() else null
        val lockScreen = OutsideText.readLockScreen(reader)
        val staleAfterMs = reader.u32()
        reader.finish()
        val content = LiveContent(
            title, text, chipText, progress, countdownMs, lockScreen, staleAfterMs,
        )
        check(content)
        return ShowRequest(id, content)
    }

    private fun readProgress(reader: MessageReader): Progress = when (reader.u8()) {
        PROGRESS_NONE -> Progress.None
        PROGRESS_INDETERMINATE -> Progress.Indeterminate
        PROGRESS_DETERMINATE -> Progress.Determinate(reader.u32(), reader.u32())
        PROGRESS_JOURNEY -> {
            val value = reader.u32()
            // 8 bytes per item, so a forged count cannot make this allocate.
            val segments = List(reader.listLen(ITEM_BYTES)) { Segment(reader.u32(), reader.u32()) }
            val points = List(reader.listLen(ITEM_BYTES)) { Point(reader.u32(), reader.u32()) }
            Progress.Journey(value, segments, points)
        }
        else -> throw DecodeException(DecodeException.Kind.BadTag)
    }

    fun readEmpty(payload: ByteArray) = MessageReader(payload).finish()

    fun readEnd(payload: ByteArray): Long {
        val reader = MessageReader(payload)
        val id = reader.u32()
        reader.finish()
        return id
    }

    /**
     * @throws DecodeException if it does not decode. @throws ContentRefusal if the name is empty,
     * too long or has a refused character.
     */
    fun readChannelName(payload: ByteArray): String {
        val reader = MessageReader(payload)
        val name = reader.str()
        reader.finish()
        if (name.isEmpty()) throw ContentRefusal(Fault.OutOfRange, Field.ChannelName)
        checkText(name, Field.ChannelName, MAX_TITLE_BYTES)
        return name
    }

    /** In the order of the Rust `LiveContent::validate`. */
    fun check(content: LiveContent) {
        checkTitle(content.title)
        content.text?.let { checkText(it, Field.Text, MAX_TEXT_BYTES) }
        content.chipText?.let { checkText(it, Field.ChipText, MAX_CHIP_TEXT_BYTES) }
        checkProgress(content.progress)
        content.countdownMs?.let { checkRange(it, 1, MAX_COUNTDOWN_MS, Field.Countdown) }
        (content.lockScreen as? LockScreen.UnlessUserHides)?.publicTitle
            ?.let { checkText(it, Field.PublicTitle, MAX_TITLE_BYTES) }
        checkRange(content.staleAfterMs, MIN_STALE_AFTER_MS, MAX_STALE_AFTER_MS, Field.StaleAfter)
    }

    /** `stale_after_ms`, or a countdown's end plus the grace. */
    fun timeoutMs(content: LiveContent): Long {
        val countdown = content.countdownMs ?: return content.staleAfterMs
        return maxOf(content.staleAfterMs, countdown + COUNTDOWN_GRACE_MS)
    }

    /**
     * A title without a visible character is [Fault.EmptyTitle]; length and characters are checked
     * first, as in the Rust crate.
     */
    private fun checkTitle(title: String) {
        checkText(title, Field.Title, MAX_TITLE_BYTES)
        if (!OutsideText.showsSomething(title)) throw ContentRefusal(Fault.EmptyTitle, null)
    }

    private fun checkText(text: String, field: Field, maxBytes: Int) {
        when (OutsideText.checkOutsideText(text, maxBytes)) {
            null -> Unit
            OutsideTextError.TooLong -> throw ContentRefusal(Fault.TooLong, field)
            OutsideTextError.BadCharacter -> throw ContentRefusal(Fault.BadCharacter, field)
        }
    }

    private fun checkRange(value: Long, min: Long, max: Long, field: Field) {
        if (value !in min..max) throw ContentRefusal(Fault.OutOfRange, field)
    }

    private fun checkProgress(progress: Progress) {
        when (progress) {
            Progress.None, Progress.Indeterminate -> Unit
            is Progress.Determinate -> {
                checkRange(progress.max, 1, MAX_PROGRESS, Field.Progress)
                checkRange(progress.value, 0, progress.max, Field.Progress)
            }
            is Progress.Journey -> checkJourney(progress)
        }
    }

    private fun checkJourney(journey: Progress.Journey) {
        if (journey.segments.size > MAX_SEGMENTS) {
            throw ContentRefusal(Fault.TooManyItems, Field.Segments)
        }
        if (journey.points.size > MAX_POINTS) throw ContentRefusal(Fault.TooManyItems, Field.Points)
        if (journey.segments.isEmpty() || journey.segments.any { it.length == 0L }) {
            throw ContentRefusal(Fault.OutOfRange, Field.Segments)
        }
        // 10 lengths below 2^32 cannot overflow a Long.
        val end = journey.segments.sumOf { it.length }
        if (end > MAX_PROGRESS) throw ContentRefusal(Fault.OutOfRange, Field.Progress)
        if (journey.value > end) throw ContentRefusal(Fault.OutOfRange, Field.Progress)
        if (journey.points.any { it.position == 0L || it.position >= end }) {
            throw ContentRefusal(Fault.OutOfRange, Field.Points)
        }
    }

    private const val PROGRESS_NONE = 0
    private const val PROGRESS_INDETERMINATE = 1
    private const val PROGRESS_DETERMINATE = 2
    private const val PROGRESS_JOURNEY = 3
    private const val ITEM_BYTES = 8
}
