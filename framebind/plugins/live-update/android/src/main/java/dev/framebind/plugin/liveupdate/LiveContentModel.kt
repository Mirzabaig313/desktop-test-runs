package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.DecodeException
import dev.framebind.host.plugin.MessageReader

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

/** What the lock screen shows of a live update. */
internal sealed interface LockScreen {
    /** Nothing on a secure lock screen. */
    data object Hidden : LockScreen

    /** Everything, unless the user hides sensitive content; then [publicTitle] if given. */
    class UnlessUserHides(val publicTitle: String?) : LockScreen

    /** Everything. */
    data object Shown : LockScreen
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
        "LiveContent(titleBytes=${LiveContentModel.utf8Length(title)}, " +
            "textBytes=${text?.let(LiveContentModel::utf8Length)}, " +
            "chipBytes=${chipText?.let(LiveContentModel::utf8Length)}, " +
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
        val lockScreen = readLockScreen(reader)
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

    private fun readLockScreen(reader: MessageReader): LockScreen = when (reader.u8()) {
        LOCK_HIDDEN -> LockScreen.Hidden
        LOCK_UNLESS_USER_HIDES ->
            LockScreen.UnlessUserHides(if (reader.option()) reader.str() else null)
        LOCK_SHOWN -> LockScreen.Shown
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

    /** The length of [text] in UTF-8 bytes, counted without making a copy of it. */
    fun utf8Length(text: String): Int {
        var bytes = 0
        var at = 0
        while (at < text.length) {
            val code = text.codePointAt(at)
            bytes += when {
                code < 0x80 -> 1
                code < 0x800 -> 2
                code < 0x10000 -> 3
                else -> 4
            }
            at += Character.charCount(code)
        }
        return bytes
    }

    /**
     * The title is required: it holds a character that shows something ([showsNothing]). An
     * empty title holds none, so it is [Fault.EmptyTitle] too; the length and the characters are
     * checked first, as in the Rust crate.
     */
    private fun checkTitle(title: String) {
        checkText(title, Field.Title, MAX_TITLE_BYTES)
        if (title.codePoints().allMatch(::showsNothing)) {
            throw ContentRefusal(Fault.EmptyTitle, null)
        }
    }

    private fun checkText(text: String, field: Field, maxBytes: Int) {
        if (utf8Length(text) > maxBytes) throw ContentRefusal(Fault.TooLong, field)
        if (text.codePoints().anyMatch(::isRefused)) throw ContentRefusal(Fault.BadCharacter, field)
    }

    /**
     * A character no text may hold: a control character, a line or paragraph separator, a
     * direction mark, an embedding, override or isolate, and the invisible characters that hide a
     * text or pad it with nothing. The two joiners, U+200C and U+200D, are accepted.
     */
    private fun isRefused(code: Int): Boolean =
        code <= 0x1F || code in 0x7F..0x9F || code == 0x2028 || code == 0x2029 ||
            code == 0x200E || code == 0x200F || code == 0x061C || code in 0x202A..0x202E ||
            code in 0x2066..0x2069 || code == 0x200B || code == 0x2060 || code == 0xFEFF ||
            code == 0x00AD || code == 0x3164 || code == 0x115F || code == 0x1160 ||
            code == 0xFFA0

    /**
     * A character that shows nothing, for the title rule only (a text may hold them): white space
     * as Unicode's `White_Space` property has it (`Character.isWhitespace` leaves out the
     * no-break spaces), the two joiners, the tag characters, the variation selectors, the
     * Mongolian vowel separator, the combining grapheme joiner, the invisible operators and the
     * Braille blank. The same set as the Rust `is_blank_character`.
     */
    private fun showsNothing(code: Int): Boolean =
        code in 0x09..0x0D || code == 0x20 || code == 0x85 || code == 0xA0 || code == 0x1680 ||
            code in 0x2000..0x200A || code == 0x2028 || code == 0x2029 || code == 0x202F ||
            code == 0x205F || code == 0x3000 || code == 0x200C || code == 0x200D ||
            code in 0xE0000..0xE007F || code in 0xFE00..0xFE0F || code in 0xE0100..0xE01EF ||
            code == 0x180E || code == 0x034F || code in 0x2061..0x2064 || code == 0x2800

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
    private const val LOCK_HIDDEN = 0
    private const val LOCK_UNLESS_USER_HIDES = 1
    private const val LOCK_SHOWN = 2
    private const val ITEM_BYTES = 8
}
