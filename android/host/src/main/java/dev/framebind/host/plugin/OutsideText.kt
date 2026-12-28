package dev.framebind.host.plugin

/** Why a text was refused. The twin of Rust's `OutsideTextError`. */
enum class OutsideTextError {
    /** Longer than the limit in UTF-8 bytes. */
    TooLong,

    /** Holds a character that could hide, break or reorder the text. */
    BadCharacter,
}

/** What the lock screen shows of a notification. The twin of Rust's `LockScreen`. */
sealed interface LockScreen {
    /**
     * Nothing. For several notifications Android may show its own summary there, with the app's
     * name and icon.
     */
    data object Hidden : LockScreen

    /** Everything, unless the user hides sensitive content. Then [publicTitle], if given. */
    class UnlessUserHides(val publicTitle: String?) : LockScreen

    /** Everything. */
    data object Shown : LockScreen
}

/**
 * Checks texts that Android draws outside the app, beside those of others. The Rust half has the
 * same rules, and tests on both sides read `plugins/outside-text-vectors.txt`. Any thread.
 */
object OutsideText {
    /** What is wrong with [text], or null. An empty text passes. */
    fun checkOutsideText(text: String, maxBytes: Int): OutsideTextError? = when {
        utf8Length(text) > maxBytes -> OutsideTextError.TooLong
        text.codePoints().anyMatch(::isRefused) -> OutsideTextError.BadCharacter
        else -> null
    }

    /** Whether [text] shows anything at all, which a title must. Not part of [checkOutsideText]. */
    fun showsSomething(text: String): Boolean = !text.codePoints().allMatch(::showsNothing)

    /** The length of [text] in UTF-8 bytes, without a copy of it. */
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
     * Reads a lock-screen mode: a byte, 0 for [LockScreen.Hidden], 1 for
     * [LockScreen.UnlessUserHides] and an optional title, 2 for [LockScreen.Shown]. The title is
     * not checked.
     *
     * @throws DecodeException for any other byte, or a message that is cut off.
     */
    fun readLockScreen(reader: MessageReader): LockScreen = when (reader.u8()) {
        LOCK_HIDDEN -> LockScreen.Hidden
        LOCK_UNLESS_USER_HIDES ->
            LockScreen.UnlessUserHides(if (reader.option()) reader.str() else null)
        LOCK_SHOWN -> LockScreen.Shown
        else -> throw DecodeException(DecodeException.Kind.BadTag)
    }

    /**
     * Control characters, line and paragraph separators, direction marks, embeddings, overrides,
     * isolates and invisible characters. The joiners U+200C and U+200D are allowed.
     */
    private fun isRefused(code: Int): Boolean =
        code <= 0x1F || code in 0x7F..0x9F || code == 0x2028 || code == 0x2029 ||
            code == 0x200E || code == 0x200F || code == 0x061C || code in 0x202A..0x202E ||
            code in 0x2066..0x2069 || code == 0x200B || code == 0x2060 || code == 0xFEFF ||
            code == 0x00AD || code == 0x3164 || code == 0x115F || code == 0x1160 ||
            code == 0xFFA0

    /**
     * White space, joiners, tag characters, variation selectors, the Mongolian vowel separator, the
     * combining grapheme joiner, invisible operators and the Braille blank.
     * `Character.isWhitespace` would leave out the no-break spaces. The same set as Rust's
     * `is_blank_character`.
     */
    private fun showsNothing(code: Int): Boolean =
        code in 0x09..0x0D || code == 0x20 || code == 0x85 || code == 0xA0 || code == 0x1680 ||
            code in 0x2000..0x200A || code == 0x2028 || code == 0x2029 || code == 0x202F ||
            code == 0x205F || code == 0x3000 || code == 0x200C || code == 0x200D ||
            code in 0xE0000..0xE007F || code in 0xFE00..0xFE0F || code in 0xE0100..0xE01EF ||
            code == 0x180E || code == 0x034F || code in 0x2061..0x2064 || code == 0x2800

    private const val LOCK_HIDDEN = 0
    private const val LOCK_UNLESS_USER_HIDES = 1
    private const val LOCK_SHOWN = 2
}
