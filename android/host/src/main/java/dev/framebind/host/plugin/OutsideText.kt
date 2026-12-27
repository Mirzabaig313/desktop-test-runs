package dev.framebind.host.plugin

/**
 * Why [OutsideText.checkOutsideText] refuses a text. The twin of the Rust
 * `framebind_core::plugin::OutsideTextError`; it names the fault, never the text.
 */
enum class OutsideTextError {
    /** The text is longer than its limit in UTF-8 bytes. */
    TooLong,

    /** The text holds a character that could hide, break or reorder it. */
    BadCharacter,
}

/**
 * What the lock screen shows of a plugin's notification. The twin of the Rust
 * `framebind_core::plugin::LockScreen`.
 */
sealed interface LockScreen {
    /**
     * Nothing of it on a secure lock screen. With several of an app's notifications Android can
     * show a summary of its own there: the app's name and icon, no text.
     */
    data object Hidden : LockScreen

    /** Everything, unless the user hides sensitive content; then [publicTitle] if given. */
    class UnlessUserHides(val publicTitle: String?) : LockScreen

    /** Everything. */
    data object Shown : LockScreen
}

/**
 * The rule for text that leaves the app: the texts a plugin gives the system, which draws them
 * outside the app and beside text of others. Plain Kotlin with no Android class. Any thread. The
 * Rust half checks the same with `framebind_core::plugin::check_outside_text` and
 * `shows_something`; `plugins/outside-text-vectors.txt` lists both sets of characters, and the
 * Rust and Kotlin tests both read it.
 */
object OutsideText {
    /**
     * What is wrong with [text], or null when it passes: at most [maxBytes] UTF-8 bytes, checked
     * first, and no refused character. An empty text passes.
     */
    fun checkOutsideText(text: String, maxBytes: Int): OutsideTextError? = when {
        utf8Length(text) > maxBytes -> OutsideTextError.TooLong
        text.codePoints().anyMatch(::isRefused) -> OutsideTextError.BadCharacter
        else -> null
    }

    /**
     * Whether [text] holds a character that shows something, which a title needs. An empty text
     * holds none. A rule beside [checkOutsideText], not part of it.
     */
    fun showsSomething(text: String): Boolean = !text.codePoints().allMatch(::showsNothing)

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
     * Reads a lock-screen mode as the Rust halves write it: a byte, 0 for [LockScreen.Hidden], 1
     * for [LockScreen.UnlessUserHides] with an optional text after it, 2 for [LockScreen.Shown].
     * The title is read, not checked.
     * @throws DecodeException for any other byte, or bytes that do not decode.
     */
    fun readLockScreen(reader: MessageReader): LockScreen = when (reader.u8()) {
        LOCK_HIDDEN -> LockScreen.Hidden
        LOCK_UNLESS_USER_HIDES ->
            LockScreen.UnlessUserHides(if (reader.option()) reader.str() else null)
        LOCK_SHOWN -> LockScreen.Shown
        else -> throw DecodeException(DecodeException.Kind.BadTag)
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

    private const val LOCK_HIDDEN = 0
    private const val LOCK_UNLESS_USER_HIDES = 1
    private const val LOCK_SHOWN = 2
}
