package dev.framebind.nativetwin

// The Fields page's rules as plain Kotlin (no android.* imports), so the JVM tests can run
// them; FieldsPage only wires them to views. FieldsSourceTest compares the strings, sizes and
// keyboard settings with the framework's sources.

/**
 * The fixed strings and sizes of the gallery's Fields page (crates/framebind-gallery/src/
 * fields.rs) and of its field widget's eye (crates/framebind-widgets/src/field/eye.rs).
 */
object FieldsText {
    const val PAGE_TITLE = "Fields"
    const val ACCOUNT_TITLE = "Fields"
    const val ACCOUNT_STATUS = "Next, Next, Done; Continue checks the email"
    const val NOTE_TITLE = "Note"
    const val NOTE_STATUS = "the keyboard opens over it"
    const val STATES_TITLE = "Form states"
    const val STATES_STATUS = "a code; a field to disable"
    const val CONTINUE = "Continue"
    const val DISABLE = "Disable"
    const val ENABLE = "Enable"
    const val SHOW = "Show"
    const val HIDE = "Hide"

    /** The email's error when Continue finds no `@` in it: a fixed text, never the email's. */
    const val EMAIL_ERROR = "Enter an email address"

    /** The space above the Note card, in dp (fields.rs `NOTE_DROP_DP`): 360 less Continue's row. */
    val NOTE_DROP_DP: Float = 360f - (Tokens.MIN_TOUCH_DP + Tokens.space.s)

    const val NOTE_MIN_LINES = 3
    const val NOTE_MAX_LINES = 8

    /** A disabled control's opacity (button.rs `DISABLED_OPACITY`), over all of it. */
    const val DISABLED_OPACITY = 0.38f

    fun opacity(enabled: Boolean): Float = if (enabled) 1f else DISABLED_OPACITY
}

/**
 * What Enter says and does in a one-line field (framebind-core text_input/mod.rs
 * `EnterAction`).
 */
enum class EnterAction { DEFAULT, NEXT, DONE }

/** The capitals the keyboard offers (framebind-core text_input/mod.rs `Capitalize`). */
enum class Capitalize { NONE, SENTENCES, WORDS }

/** The keyboard a field asks for (framebind-core text_input/mod.rs `InputKind`, this page's). */
enum class FieldKind { TEXT, EMAIL, MULTILINE, SECRET }

/**
 * The six fields of the gallery's Fields page, in page order, each with the settings fields.rs
 * gives it: the placeholder (also the field's accessible name and the script's hook), the kind,
 * the Enter action, the capitals, the eye's accessible name for a secret, and whether it copies.
 */
enum class Field(
    val placeholder: String,
    val kind: FieldKind,
    val action: EnterAction,
    val capitalize: Capitalize,
    val revealLabel: String? = null,
    val allowCopy: Boolean = true,
) {
    NAME("Name", FieldKind.TEXT, EnterAction.NEXT, Capitalize.WORDS),
    EMAIL("Email", FieldKind.EMAIL, EnterAction.NEXT, Capitalize.NONE),
    PASSWORD("Password", FieldKind.SECRET, EnterAction.DONE, Capitalize.NONE, "Show password"),
    NOTE("Note", FieldKind.MULTILINE, EnterAction.DEFAULT, Capitalize.SENTENCES),
    CODE("Code", FieldKind.SECRET, EnterAction.DEFAULT, Capitalize.NONE, "Show code", false),
    NICKNAME("Nickname", FieldKind.TEXT, EnterAction.DEFAULT, Capitalize.SENTENCES),
}

/** What Continue did (fields.rs `continue_button`). */
enum class ContinueOutcome {
    /** The error shows; the email takes the focus and the keyboard. */
    FOCUS_EMAIL,

    /** The error is cleared; the focus is given up, so the keyboard hides. */
    GIVE_UP_FOCUS,
}

/** The account card's form rules (fields.rs `both_filled`, `continue_button`). */
class FieldsForm {
    /** The email's error, set and cleared by Continue. */
    var emailError: String? = null
        private set

    /** Checks the email (never the password): an `@` in it clears the error, none sets it. */
    fun onContinue(email: CharSequence): ContinueOutcome =
        if (email.contains('@')) {
            emailError = null
            ContinueOutcome.GIVE_UP_FOCUS
        } else {
            emailError = FieldsText.EMAIL_ERROR
            ContinueOutcome.FOCUS_EMAIL
        }

    companion object {
        /** Continue's enabled value. Of the password it takes only whether it is empty. */
        fun continueEnabled(emailEmpty: Boolean, passwordEmpty: Boolean): Boolean =
            !emailEmpty && !passwordEmpty
    }
}

/**
 * A secret field's eye (crates/framebind-widgets/src/field/eye.rs): masked at first, its
 * visible text "Show" or "Hide", its accessible name one fixed string in both states (the
 * toggle state tells whether the secret shows).
 */
class Reveal(field: Field) {
    val label: String = requireNotNull(field.revealLabel) { "only a secret field has an eye" }

    var shown = false
        private set

    val eyeText: String get() = if (shown) FieldsText.HIDE else FieldsText.SHOW

    /** The eye's tap. Returns whether the secret shows now. */
    fun toggle(): Boolean {
        shown = !shown
        return shown
    }

    /**
     * Masks a shown secret again: the focus left the field, a press landed outside it, or
     * the app went to the background. Returns whether it changed.
     */
    fun mask(): Boolean {
        if (!shown) return false
        shown = false
        return true
    }

    /** Masks when [MaskRule] says [trigger] does. Returns whether it changed. */
    fun on(trigger: MaskTrigger): Boolean = MaskRule.masks(trigger) && mask()
}

/**
 * Where an Enter reached a field's editor-action listener from. Twin only: the gallery's core
 * gets one key event or one editor action and has no counterpart of this.
 */
enum class EnterSource {
    /** The keyboard's action button: one call, no key event. */
    IME_ACTION,

    /** An Enter key's down (a hardware key or `input keyevent`), on the focused field. */
    ENTER_DOWN,

    /**
     * The same key's up. `TextView` gives it to the listener only when the listener took the
     * down, and only on the view focused at the up.
     */
    ENTER_UP,

    /** Any other key. */
    OTHER_KEY,
}

/** What the listener does with an Enter. Twin only, as [EnterSource]. */
enum class EnterOutcome {
    /** Run the field's action (move the focus on, or give it up). */
    RUN,

    /** Take the key and do nothing. */
    CONSUME,

    /** Leave it to the platform (a multiline field types a newline). */
    PASS,
}

/** The Enter chain: Name, Next, Email, Next, Password, Done (fields.rs `account_card`). */
object EnterChain {
    /** The field Next moves the focus to; `null` for the last field and fields without Next. */
    fun next(field: Field): Field? = when (field) {
        Field.NAME -> Field.EMAIL
        Field.EMAIL -> Field.PASSWORD
        else -> null
    }

    /** The `EditorInfo` action code of [field]'s Enter action. */
    fun actionCode(field: Field): Int = when (field.action) {
        EnterAction.DEFAULT -> EditorConfig.ACTION_UNSPECIFIED
        EnterAction.NEXT -> EditorConfig.ACTION_NEXT
        EnterAction.DONE -> EditorConfig.ACTION_DONE
    }

    /**
     * The action runs once per press: on the keyboard's action, or on an Enter key's up. The
     * down is only taken, which makes `TextView` hand the up to this same listener. Run on the
     * down, Next would move the focus first, the up would reach the next field, and its
     * `TextView` would move the focus on again by itself: two fields for one Enter.
     *
     * Only the field's own action runs ([actionId] is the keyboard's action, or the field's
     * own for an Enter key); another (Previous, or Done on a Next field) runs nothing and is
     * taken, so `TextView` does not move the focus itself: the gallery's host ignores
     * Previous. The gallery's core takes Enter on a field with no action and runs nothing,
     * so such a field consumes both halves; a multiline field types a newline.
     */
    fun decide(field: Field, source: EnterSource, actionId: Int): EnterOutcome = when {
        field.kind == FieldKind.MULTILINE || source == EnterSource.OTHER_KEY -> EnterOutcome.PASS
        field.action == EnterAction.DEFAULT -> EnterOutcome.CONSUME
        source == EnterSource.ENTER_DOWN -> EnterOutcome.CONSUME
        actionId != actionCode(field) -> EnterOutcome.CONSUME
        else -> EnterOutcome.RUN
    }
}

/**
 * Where an editor-action call came from: [hasEvent] false for the keyboard's action button,
 * else the key event's [keyCode] and [action] (`KeyEvent` values, [PlatformIds]).
 */
fun enterSource(hasEvent: Boolean, keyCode: Int, action: Int): EnterSource {
    if (!hasEvent) return EnterSource.IME_ACTION
    val enter = keyCode == PlatformIds.KEYCODE_ENTER || keyCode == PlatformIds.KEYCODE_NUMPAD_ENTER
    return when {
        !enter -> EnterSource.OTHER_KEY
        action == PlatformIds.KEY_DOWN -> EnterSource.ENTER_DOWN
        else -> EnterSource.ENTER_UP
    }
}

/**
 * The Form states card's switch (fields.rs `form_states_card`, `nickname_on`): the nickname
 * field is enabled while it is on.
 */
class NicknameSwitch {
    var on = true
        private set

    /** The button's label: what a tap does. */
    val label: String get() = if (on) FieldsText.DISABLE else FieldsText.ENABLE

    fun toggle() {
        on = !on
    }
}

/**
 * The keyboard each field asks for, as the gallery's Android host builds the `EditorInfo`
 * (crates/framebind-android/src/ime/mod.rs `editor_info`). The values are the platform's
 * `InputType` and `EditorInfo` constants, written out so this file needs no android.* import.
 */
object EditorConfig {
    const val TYPE_CLASS_TEXT = 0x1
    const val CAP_WORDS = 0x2000
    const val CAP_SENTENCES = 0x4000
    const val MULTI_LINE = 0x2_0000
    const val NO_SUGGESTIONS = 0x8_0000
    const val EMAIL_ADDRESS = 0x20
    const val PASSWORD = 0x80
    const val VISIBLE_PASSWORD = 0x90
    const val ACTION_UNSPECIFIED = 0
    const val ACTION_NEXT = 5
    const val ACTION_DONE = 6
    const val NO_PERSONALIZED_LEARNING = 0x100_0000
    const val NO_FULLSCREEN = 0x200_0000
    const val NO_EXTRACT_UI = 0x1000_0000
    const val NO_ENTER_ACTION = 0x4000_0000

    fun inputType(field: Field, revealed: Boolean): Int {
        val caps = when (field.capitalize) {
            Capitalize.NONE -> 0
            Capitalize.SENTENCES -> CAP_SENTENCES
            Capitalize.WORDS -> CAP_WORDS
        }
        return when (field.kind) {
            FieldKind.TEXT -> TYPE_CLASS_TEXT or caps
            FieldKind.EMAIL -> TYPE_CLASS_TEXT or EMAIL_ADDRESS
            FieldKind.MULTILINE -> TYPE_CLASS_TEXT or MULTI_LINE or caps
            FieldKind.SECRET ->
                TYPE_CLASS_TEXT or (if (revealed) VISIBLE_PASSWORD else PASSWORD) or NO_SUGGESTIONS
        }
    }

    fun imeOptions(field: Field): Int {
        val action = EnterChain.actionCode(field)
        val extra = when (field.kind) {
            FieldKind.SECRET -> NO_PERSONALIZED_LEARNING
            FieldKind.MULTILINE -> NO_ENTER_ACTION
            else -> 0
        }
        return NO_EXTRACT_UI or NO_FULLSCREEN or action or extra
    }
}
