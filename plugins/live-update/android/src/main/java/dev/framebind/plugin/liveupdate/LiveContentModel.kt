package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.MessageReader
import dev.framebind.host.plugin.OutsideText
import dev.framebind.host.plugin.OutsideTextError

/** Why content is refused: the variants of the Rust `ContentError`. */
internal enum class Fault { EmptyTitle, TooLong, TooManyItems, OutOfRange, BadCharacter }

/** The field a [Fault] names: the Rust `Field`. */
internal enum class Field {
    Title, Text, ChipText, PublicTitle, ChannelName, Progress, Segments, Points, Countdown,
    StaleAfter,
}

/**
 * Content was refused. It names the fault and the field and never the text, so it is safe to
 * let it travel up a stack.
 */
internal class ContentRefusal(val fault: Fault, val field: Field?) :
    Exception(if (field == null) fault.name else "${fault.name}(${field.name})") {
    /** The refusal as the shared vectors write it: `TooLong(Title)`, or `EmptyTitle`. */
    val vectorName: String get() = message ?: fault.name
}

/** A journey's segment: [length] in progress units, [color] as `0xRRGGBBAA`. */
internal class Segment(val length: Long, val color: Long)

/** A journey's point: [position] in progress units, [color] as `0xRRGGBBAA`. */
internal class Point(val position: Long, val color: Long)

/** The progress of a live update. */
internal sealed interface Progress {
    /** No bar. */
    data object None : Progress

    /** A bar with no known end. */
    data object Indeterminate : Progress

    /** [value] of [max]. */
    class Determinate(val value: Long, val max: Long) : Progress

    /** A bar of [segments] with [points], at [value]. */
    class Journey(val value: Long, val segments: List<Segment>, val points: List<Point>) : Progress
}

/**
 * The content of one show, as it was read from the wire. The texts leave the app: they are
 * shown outside it and read by apps with notification access. [toString] prints no text.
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
    /** Lengths and kinds only. */
    override fun toString(): String =
        "LiveContent(titleBytes=${OutsideText.utf8Length(title)}, " +
            "textBytes=${text?.let(OutsideText::utf8Length)}, " +
            "chipBytes=${chipText?.let(OutsideText::utf8Length)}, " +
            "progress=${progress.javaClass.simpleName}, countdown=${countdownMs != null}, " +
            "lock=${lockScreen.javaClass.simpleName}, staleAfterMs=$staleAfterMs)"
}

/** A show: the live update's [id] and its [content]. */
internal class ShowRequest(val id: Long, val content: LiveContent)

/**
 * The content of a live update, its limits and their checks: plain Kotlin, no Android class, so
 * the JVM tests cover every rule. The constants are the twins of the Rust crate's
 * (`plugins/live-update/rust/src/limits.rs`), each under the same name. Every
 * message is hostile input: a refusal is a [ContentRefusal] or a
 * [dev.framebind.host.plugin.DecodeException], and both are answered as a bad message.
 */
internal object LiveContentModel {
    /**
     * The most live updates in play at once: the bound of the plugin's set of ids. The Rust twin
     * is `MAX_LIVE_UPDATES` in `plugins/live-update/rust/src/limits.rs`.
     */
    const val MAX_LIVE_UPDATES = 4

    /**
     * The longest title, public title and channel name, in UTF-8 bytes. The Rust twin is
     * `MAX_TITLE_BYTES` in `plugins/live-update/rust/src/limits.rs`.
     */
    const val MAX_TITLE_BYTES = 96

    /**
     * The longest body text, in UTF-8 bytes. The Rust twin is `MAX_TEXT_BYTES` in `plugins/live-
     * update/rust/src/limits.rs`.
     */
    const val MAX_TEXT_BYTES = 192

    /**
     * The longest chip text, in UTF-8 bytes. The Rust twin is `MAX_CHIP_TEXT_BYTES` in
     * `plugins/live-update/rust/src/limits.rs`.
     */
    const val MAX_CHIP_TEXT_BYTES = 28

    /**
     * The most segments in a journey. The Rust twin is `MAX_SEGMENTS` in `plugins/live-
     * update/rust/src/limits.rs`.
     */
    const val MAX_SEGMENTS = 10

    /**
     * The most points in a journey. The Rust twin is `MAX_POINTS` in `plugins/live-
     * update/rust/src/limits.rs`.
     */
    const val MAX_POINTS = 4

    /**
     * The largest progress maximum: Android takes an `int`. The Rust twin is `MAX_PROGRESS` in
     * `plugins/live-update/rust/src/limits.rs`.
     */
    const val MAX_PROGRESS = 2_147_483_647L

    /**
     * The shortest `stale_after_ms`: a minute. The Rust twin is `MIN_STALE_AFTER_MS` in
     * `plugins/live-update/rust/src/limits.rs`.
     */
    const val MIN_STALE_AFTER_MS = 60_000L

    /**
     * The longest `stale_after_ms`: a day. The Rust twin is `MAX_STALE_AFTER_MS` in
     * `plugins/live-update/rust/src/limits.rs`.
     */
    const val MAX_STALE_AFTER_MS = 86_400_000L

    /**
     * The `stale_after_ms` of a default content: two minutes. The Rust twin is
     * `DEFAULT_STALE_AFTER_MS` in `plugins/live-update/rust/src/limits.rs`.
     */
    const val DEFAULT_STALE_AFTER_MS = 120_000L

    /**
     * The longest `countdown_ms`: a day. The Rust twin is `MAX_COUNTDOWN_MS` in `plugins/live-
     * update/rust/src/limits.rs`.
     */
    const val MAX_COUNTDOWN_MS = 86_400_000L

    /**
     * The time between a show's post and its answer: Rust sends the next show of a live update
     * when the answer arrives. The Rust twin is `MIN_UPDATE_INTERVAL_MS` in `plugins/live-
     * update/rust/src/limits.rs`.
     */
    const val MIN_UPDATE_INTERVAL_MS = 1_000L

    /**
     * How long a countdown's notification outlives its end. The Rust twin is `COUNTDOWN_GRACE_MS`
     * in `plugins/live-update/rust/src/limits.rs`.
     */
    const val COUNTDOWN_GRACE_MS = 60_000L

    /**
     * The largest message of the channel, in both directions. The Rust twin is
     * `MAX_MESSAGE_BYTES` in `plugins/live-update/rust/src/limits.rs`.
     */
    const val MAX_MESSAGE_BYTES = 1_024

    /**
     * Reads and checks a show: the whole message is decoded first, then every rule is applied, as
     * the Rust crate does. Any thread.
     * @throws DecodeException when the bytes do not decode.
     * @throws ContentRefusal when the content breaks a rule.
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
            // A segment and a point are 8 bytes each: a forged count cannot make this allocate.
            val segments = List(reader.listLen(ITEM_BYTES)) { Segment(reader.u32(), reader.u32()) }
            val points = List(reader.listLen(ITEM_BYTES)) { Point(reader.u32(), reader.u32()) }
            Progress.Journey(value, segments, points)
        }
        else -> throw DecodeException(DecodeException.Kind.BadTag)
    }

    /** Checks that [payload] is empty, as the requests with no fields are. Throws otherwise. */
    fun readEmpty(payload: ByteArray) = MessageReader(payload).finish()

    /** Reads the id of an `end`. Throws [DecodeException] on any fault. */
    fun readEnd(payload: ByteArray): Long {
        val reader = MessageReader(payload)
        val id = reader.u32()
        reader.finish()
        return id
    }

    /**
     * Reads and checks a channel name.
     * @throws DecodeException when the bytes do not decode.
     * @throws ContentRefusal when the name is empty, too long or holds a refused character.
     */
    fun readChannelName(payload: ByteArray): String {
        val reader = MessageReader(payload)
        val name = reader.str()
        reader.finish()
        if (name.isEmpty()) throw ContentRefusal(Fault.OutOfRange, Field.ChannelName)
        checkText(name, Field.ChannelName, MAX_TITLE_BYTES)
        return name
    }

    /** Checks every rule of [content], in the order of the Rust `LiveContent::validate`. */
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

    /** The notification timeout: `stale_after_ms`, or a countdown's end plus the grace. */
    fun timeoutMs(content: LiveContent): Long {
        val countdown = content.countdownMs ?: return content.staleAfterMs
        // At most MAX_STALE_AFTER_MS plus the grace: both times are checked against that maximum.
        return maxOf(content.staleAfterMs, countdown + COUNTDOWN_GRACE_MS)
    }

    /**
     * The title is required: it holds a character that shows something
     * ([OutsideText.showsSomething]). An empty title holds none, so it is [Fault.EmptyTitle] too;
     * the length and the characters are checked first, as in the Rust crate.
     */
    private fun checkTitle(title: String) {
        checkText(title, Field.Title, MAX_TITLE_BYTES)
        if (!OutsideText.showsSomething(title)) throw ContentRefusal(Fault.EmptyTitle, null)
    }

    /** The shared rule for text that leaves the app, with its fault told for [field]. */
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
        // At most 10 lengths of at most 2^32 - 1: a Long cannot overflow.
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
