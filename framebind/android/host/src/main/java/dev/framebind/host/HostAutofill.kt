package dev.framebind.host

import android.graphics.Rect
import android.os.Bundle
import android.util.SparseArray
import android.view.View
import android.view.ViewStructure
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue

/**
 * One hinted field as Rust gives it (`nativeAutofillFields`): what Android may be told about it.
 * There is no text here, no length and no placeholder. The box is in px of [HostView], which fills
 * the window.
 */
internal data class AutofillField(
    val id: Int,
    /** Android's word for what the field holds, one of [HostAutofill.HINTS]. */
    val hint: String,
    val inputType: Int,
    val left: Int,
    val top: Int,
    val width: Int,
    val height: Int,
    val focused: Boolean,
)

/** What [HostAutofill] asks of Android; a test gives its own. Main thread. */
internal interface AutofillPlatform {
    /** Whether the view counts for autofill: only while a session is open. */
    fun setImportant(important: Boolean)

    /** The user is in [field]: opens the session, or moves it there. */
    fun entered(field: AutofillField)

    /** The user left the field [id], or began to type in it: the suggestions go. */
    fun exited(id: Int)

    /** Ends the session with nothing saved. */
    fun cancel()
}

/** What [HostAutofill] asks of Rust; a test gives its own. Main thread. */
internal interface AutofillFields {
    /** [RustBridge.nativeAutofillFields] of the current host; 0 without one. */
    fun read(out: IntArray): Int

    /** [RustBridge.nativeAutofill] of the current host; false without one. */
    fun fill(id: Int, text: String): Boolean
}

/**
 * One value Android gives for the field [id]. [text] is asked for only when [isText] is true:
 * Android throws for any other kind.
 */
internal class FilledValue(val id: Int, val isText: Boolean, val text: () -> CharSequence)

/**
 * Android's autofill for the hinted fields of the UI, which Android sees as virtual children of
 * [HostView]. Rust decides when a field is entered or left and when the form has gone (the
 * `REQUEST_AUTOFILL_*` requests), which fields there are, and whether a fill is taken.
 *
 * Until the first hinted field has the focus nothing here runs, no `AutofillManager` is fetched
 * and Android gets an empty structure. No value ever goes to Android, so it has nothing to save,
 * and a session ends with a cancel only. A text to fill is handed to Rust in the call that brings
 * it: no field keeps one. Main thread.
 */
internal class HostAutofill(
    private val platform: AutofillPlatform,
    private val rust: AutofillFields,
) {
    /** A field was entered and the session not cancelled since. */
    private var open = false

    /** Made at the first look at the fields, so an app without hints has none. */
    private val numbers by lazy(LazyThreadSafetyMode.NONE) { IntArray(MAX_FIELD_INTS) }

    /** The hinted fields that can be filled now; none while no session is open. */
    fun fields(): List<AutofillField> {
        if (!open) return emptyList()
        val count = rust.read(numbers).coerceIn(0, MAX_FIELDS)
        return (0 until count).mapNotNull { field(it * FIELD_INTS) }
    }

    /** The field whose numbers start at [at]; null for a hint this side has no word for. */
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

    /** `REQUEST_AUTOFILL_ENTER`: the view counts from now on, then Android hears of the field. */
    fun enter(id: Int) {
        if (!open) {
            open = true
            platform.setImportant(true)
        }
        fields().firstOrNull { it.id == id }?.let(platform::entered)
    }

    /** `REQUEST_AUTOFILL_EXIT`. */
    fun exit(id: Int) {
        if (open) platform.exited(id)
    }

    /**
     * `REQUEST_AUTOFILL_CANCEL`, and the end of the activity: Android itself saves the session of
     * an activity that finishes when the service asked for it, so none may be left open then.
     */
    fun end() {
        if (!open) return
        open = false
        platform.cancel()
        platform.setImportant(false)
    }

    /** Whether the field [id] is on the screen, as the platform asks. */
    fun shows(id: Int): Boolean = fields().any { it.id == id }

    /**
     * Hands each text of the [count] values to Rust for its field, in the order given. A value that
     * is no text (a date, a switch, a place in a list) and a missing one are passed over. True when
     * any field took its text.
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
         * Android's words for the hints (the values of AndroidX's `HintConstants`), each at the
         * number Rust sends for it (`hint_number` in `framebind-android`'s `host/autofill.rs`).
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

        // The layout of `nativeAutofillFields`' array: the Rust twins are in `host/autofill.rs`,
        // `MAX_FIELDS`' under the name `MAX_AUTOFILL_FIELDS`.

        /** The most fields one call gives. */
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

        /** The length of the array. */
        internal const val MAX_FIELD_INTS = FIELD_INTS * MAX_FIELDS
    }
}

/** [AutofillFields] over the current host ([host] gives its handle, 0 once it is gone). */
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

/** [AutofillPlatform] over Android's `AutofillManager`, which is fetched at the first field. */
internal class AndroidAutofill(private val view: View) : AutofillPlatform {
    /** Null too on a phone without the autofill feature. */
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
         * One child of [structure] per field: its id, hint, input type, box and state, and that its
         * data is sensitive. No child gets a text, a value or a placeholder.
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

        /** The value at [i] of [values]; null when Android gives none there. */
        fun valueAt(values: SparseArray<AutofillValue>, i: Int): FilledValue? {
            val value: AutofillValue? = values.valueAt(i)
            if (value == null) return null
            return FilledValue(values.keyAt(i), value.isText) { value.textValue }
        }
    }
}

/**
 * The texts Android filled, which `AutofillManager` keeps for as long as the activity lives and
 * writes into the activity's saved state, passwords among them; the saved state goes to the
 * system's process.
 */
internal object SavedAutofill {
    /**
     * `AutofillManager.LAST_AUTOFILLED_DATA_TAG`, which is no public API: read in the sources of
     * Android 11 and 16.
     */
    internal const val FILLED_TEXTS_KEY = "android:lastAutoFilledData"

    /** The package of the map's class, `ParcelableMap`, and of the values in it. */
    internal const val AUTOFILL_PACKAGE = "android.view.autofill."

    /**
     * Whether the entry [key] of a saved state, whose value is of the class [className], holds
     * filled texts: by its key, or by its class should an Android version rename the key.
     */
    fun holdsTexts(key: String, className: String?): Boolean =
        key == FILLED_TEXTS_KEY || className?.startsWith(AUTOFILL_PACKAGE) == true

    /**
     * Takes the filled texts out of [state]: after `super.onSaveInstanceState`, while its values
     * are still the objects put in.
     */
    @Suppress("DEPRECATION") // `Bundle.get`: the class of a value is what is asked for.
    fun remove(state: Bundle) {
        val keys = state.keySet().filter { holdsTexts(it, state.get(it)?.javaClass?.name) }
        keys.forEach(state::remove)
    }
}
