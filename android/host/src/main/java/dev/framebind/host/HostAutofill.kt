package dev.framebind.host

import android.graphics.Rect
import android.os.Bundle
import android.util.SparseArray
import android.view.View
import android.view.ViewStructure
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue

/**
 * What Android may know about a hinted field. Never its text or the length of it. The box is in px
 * of [HostView].
 */
internal data class AutofillField(
    val id: Int,
    /** One of [HostAutofill.HINTS]. */
    val hint: String,
    val inputType: Int,
    val left: Int,
    val top: Int,
    val width: Int,
    val height: Int,
    val focused: Boolean,
)

/** What [HostAutofill] needs from Android. Main thread. */
internal interface AutofillPlatform {
    /** Whether the view counts for autofill. */
    fun setImportant(important: Boolean)

    /** The user is in [field]. Opens the session, or moves it there. */
    fun entered(field: AutofillField)

    /** The user left the field [id] or began to type in it. */
    fun exited(id: Int)

    /** Ends the session without saving. */
    fun cancel()
}

/** What [HostAutofill] needs from Rust. Main thread. */
internal interface AutofillFields {
    /** [RustBridge.nativeAutofillFields], or 0 without a host. */
    fun read(out: IntArray): Int

    /** [RustBridge.nativeAutofill], or false without a host. */
    fun fill(id: Int, text: String): Boolean
}

/**
 * A value from Android for the field [id]. Ask for [text] only when [isText] is true, since Android
 * throws for other kinds.
 */
internal class FilledValue(val id: Int, val isText: Boolean, val text: () -> CharSequence)

/**
 * Android's autofill for the hinted fields, which Android sees as virtual children of [HostView].
 * Rust decides when a field is entered or left and whether it takes a text. Main thread.
 *
 * Android learns nothing before the first hinted field has the focus, and never gets a value, so it
 * has nothing to save.
 */
internal class HostAutofill(
    private val platform: AutofillPlatform,
    private val rust: AutofillFields,
) {
    private var open = false

    /** Made at the first use, so an app without hints has none. */
    private val numbers by lazy(LazyThreadSafetyMode.NONE) { IntArray(MAX_FIELD_INTS) }

    /** The hinted fields that can be filled now. Empty while no session is open. */
    fun fields(): List<AutofillField> {
        if (!open) return emptyList()
        val count = rust.read(numbers).coerceIn(0, MAX_FIELDS)
        return (0 until count).mapNotNull { field(it * FIELD_INTS) }
    }

    /** Null for a hint without a word in [HINTS]. */
    private fun field(at: Int): AutofillField? {
        val hint = HINTS.getOrNull(numbers[at + FIELD_HINT]) ?: return null
        return AutofillField(
            id = numbers[at + FIELD_ID],
            hint = hint,
            inputType = numbers[at + FIELD_INPUT_TYPE],
            left = numbers[at + FIELD_LEFT],
            top = numbers[at + FIELD_TOP],
            width = numbers[at + FIELD_WIDTH],
            height = numbers[at + FIELD_HEIGHT],
            focused = numbers[at + FIELD_FOCUSED] != 0,
        )
    }

    fun enter(id: Int) {
        if (!open) {
            open = true
            platform.setImportant(true)
        }
        fields().firstOrNull { it.id == id }?.let(platform::entered)
    }

    fun exit(id: Int) {
        if (open) platform.exited(id)
    }

    /** Also called at the end of the activity, where Android would save an open session itself. */
    fun end() {
        if (!open) return
        open = false
        platform.cancel()
        platform.setImportant(false)
    }

    fun shows(id: Int): Boolean = fields().any { it.id == id }

    /**
     * Gives each text to Rust for its field and skips other kinds of values. True when any field
     * took its text.
     */
    fun fill(count: Int, valueAt: (Int) -> FilledValue?): Boolean {
        var filled = false
        for (i in 0 until count) {
            val value = valueAt(i) ?: continue
            if (value.isText && rust.fill(value.id, value.text().toString())) filled = true
        }
        return filled
    }

    companion object {
        /**
         * Android's words, the values of AndroidX's `HintConstants`, each at the number that Rust's
         * `hint_number` gives the hint.
         */
        val HINTS = arrayOf(
            "username",
            "password",
            "newPassword",
            "smsOTPCode",
            "emailAddress",
            "personName",
            "personGivenName",
            "personFamilyName",
            "phoneNumber",
            "streetAddress",
            "addressLocality",
            "postalCode",
            "addressCountry",
        )

        // The layout of `nativeAutofillFields`' array. The twins are in Rust's `host/autofill.rs`,
        // where `MAX_FIELDS` is `MAX_AUTOFILL_FIELDS`.

        internal const val MAX_FIELDS = 32

        /** Numbers per field, and their slots. */
        internal const val FIELD_INTS = 8
        internal const val FIELD_ID = 0
        internal const val FIELD_HINT = 1
        internal const val FIELD_INPUT_TYPE = 2
        internal const val FIELD_LEFT = 3
        internal const val FIELD_TOP = 4
        internal const val FIELD_WIDTH = 5
        internal const val FIELD_HEIGHT = 6
        internal const val FIELD_FOCUSED = 7

        internal const val MAX_FIELD_INTS = FIELD_INTS * MAX_FIELDS
    }
}

internal class RustAutofillFields(private val host: () -> Long) : AutofillFields {
    override fun read(out: IntArray): Int {
        val h = host()
        return if (h == 0L) 0 else RustBridge.nativeAutofillFields(h, out)
    }

    override fun fill(id: Int, text: String): Boolean {
        val h = host()
        return h != 0L && RustBridge.nativeAutofill(h, id, text)
    }
}

internal class AndroidAutofill(private val view: View) : AutofillPlatform {
    /** Null on a phone without autofill. */
    private val manager: AutofillManager? by lazy(LazyThreadSafetyMode.NONE) {
        view.context.getSystemService(AutofillManager::class.java)
    }

    override fun setImportant(important: Boolean) {
        view.importantForAutofill = if (important) {
            View.IMPORTANT_FOR_AUTOFILL_YES
        } else {
            View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        }
    }

    override fun entered(field: AutofillField) {
        val origin = IntArray(2)
        view.getLocationOnScreen(origin)
        val left = origin[0] + field.left
        val top = origin[1] + field.top
        val box = Rect(left, top, left + field.width, top + field.height)
        manager?.notifyViewEntered(view, field.id, box)
    }

    override fun exited(id: Int) {
        manager?.notifyViewExited(view, id)
    }

    override fun cancel() {
        manager?.cancel()
    }

    companion object {
        /**
         * Adds one child of [structure] for each field, without a text, a value or a placeholder.
         */
        fun describe(structure: ViewStructure, fields: List<AutofillField>) {
            if (fields.isEmpty()) return
            val parent = structure.autofillId ?: return
            val first = structure.addChildCount(fields.size)
            fields.forEachIndexed { i, field ->
                val child = structure.newChild(first + i)
                child.setAutofillId(parent, field.id)
                child.setAutofillType(View.AUTOFILL_TYPE_TEXT)
                child.setAutofillHints(arrayOf(field.hint))
                child.setInputType(field.inputType)
                child.setDimens(field.left, field.top, 0, 0, field.width, field.height)
                child.setEnabled(true)
                child.setFocusable(true)
                child.setFocused(field.focused)
                child.setDataIsSensitive(true)
            }
        }

        /** The value at [i], or null when Android gives none. */
        fun valueAt(values: SparseArray<AutofillValue>, i: Int): FilledValue? {
            val value: AutofillValue? = values.valueAt(i)
            if (value == null) return null
            return FilledValue(values.keyAt(i), value.isText) { value.textValue }
        }
    }
}

/**
 * `AutofillManager` writes the texts it filled, passwords included, into the activity's saved
 * state, which goes to a system process. This takes them out.
 */
internal object SavedAutofill {
    /**
     * `AutofillManager.LAST_AUTOFILLED_DATA_TAG`, which is not public. The same in Android 11 and
     * 16.
     */
    internal const val FILLED_TEXTS_KEY = "android:lastAutoFilledData"

    /** The package of the class that holds the texts, `ParcelableMap`. */
    internal const val AUTOFILL_PACKAGE = "android.view.autofill."

    /** By the key, or by the class in case an Android version renames the key. */
    fun holdsTexts(key: String, className: String?): Boolean =
        key == FILLED_TEXTS_KEY || className?.startsWith(AUTOFILL_PACKAGE) == true

    /** Call it after `super.onSaveInstanceState`, while the values are still objects. */
    @Suppress("DEPRECATION") // `Bundle.get`: only the class of the value matters.
    fun remove(state: Bundle) {
        val keys = state.keySet().filter { holdsTexts(it, state.get(it)?.javaClass?.name) }
        keys.forEach(state::remove)
    }
}
