package dev.framebind.nativetwin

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

    const val EMAIL_ERROR = "Enter an email address"

    val NOTE_DROP_DP: Float = 360f - (Tokens.MIN_TOUCH_DP + Tokens.space.s)

    const val NOTE_MIN_LINES = 3
    const val NOTE_MAX_LINES = 8

    const val DISABLED_OPACITY = 0.38f

    fun opacity(enabled: Boolean): Float = if (enabled) 1f else DISABLED_OPACITY
}

enum class EnterAction { DEFAULT, NEXT, DONE }

enum class Capitalize { NONE, SENTENCES, WORDS }

enum class FieldKind { TEXT, EMAIL, MULTILINE, SECRET }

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

enum class ContinueOutcome {
    FOCUS_EMAIL,

    GIVE_UP_FOCUS,
}

class FieldsForm {
    var emailError: String? = null
        private set

    fun onContinue(email: CharSequence): ContinueOutcome =
        if (email.contains('@')) {
            emailError = null
            ContinueOutcome.GIVE_UP_FOCUS
        } else {
            emailError = FieldsText.EMAIL_ERROR
            ContinueOutcome.FOCUS_EMAIL
        }

    companion object {
        fun continueEnabled(emailEmpty: Boolean, passwordEmpty: Boolean): Boolean =
            !emailEmpty && !passwordEmpty
    }
}

class Reveal(field: Field) {
    val label: String = requireNotNull(field.revealLabel) { "only a secret field has an eye" }

    var shown = false
        private set

    val eyeText: String get() = if (shown) FieldsText.HIDE else FieldsText.SHOW

    fun toggle(): Boolean {
        shown = !shown
        return shown
    }

    fun mask(): Boolean {
        if (!shown) return false
        shown = false
        return true
    }

    fun on(trigger: MaskTrigger): Boolean = MaskRule.masks(trigger) && mask()
}

enum class EnterSource {
    IME_ACTION,

    ENTER_DOWN,

    ENTER_UP,

    OTHER_KEY,
}

enum class EnterOutcome {
    RUN,

    CONSUME,

    PASS,
}

object EnterChain {
    fun next(field: Field): Field? = when (field) {
        Field.NAME -> Field.EMAIL
        Field.EMAIL -> Field.PASSWORD
        else -> null
    }

    fun actionCode(field: Field): Int = when (field.action) {
        EnterAction.DEFAULT -> EditorConfig.ACTION_UNSPECIFIED
        EnterAction.NEXT -> EditorConfig.ACTION_NEXT
        EnterAction.DONE -> EditorConfig.ACTION_DONE
    }

    fun decide(field: Field, source: EnterSource, actionId: Int): EnterOutcome = when {
        field.kind == FieldKind.MULTILINE || source == EnterSource.OTHER_KEY -> EnterOutcome.PASS
        field.action == EnterAction.DEFAULT -> EnterOutcome.CONSUME
        source == EnterSource.ENTER_DOWN -> EnterOutcome.CONSUME
        actionId != actionCode(field) -> EnterOutcome.CONSUME
        else -> EnterOutcome.RUN
    }
}

fun enterSource(hasEvent: Boolean, keyCode: Int, action: Int): EnterSource {
    if (!hasEvent) return EnterSource.IME_ACTION
    val enter = keyCode == PlatformIds.KEYCODE_ENTER || keyCode == PlatformIds.KEYCODE_NUMPAD_ENTER
    return when {
        !enter -> EnterSource.OTHER_KEY
        action == PlatformIds.KEY_DOWN -> EnterSource.ENTER_DOWN
        else -> EnterSource.ENTER_UP
    }
}

class NicknameSwitch {
    var on = true
        private set

    val label: String get() = if (on) FieldsText.DISABLE else FieldsText.ENABLE

    fun toggle() {
        on = !on
    }
}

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
