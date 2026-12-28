package dev.framebind.host

import android.content.Context
import android.os.Build
import android.os.Bundle
import android.text.InputType
import android.text.TextUtils
import android.util.SparseArray
import android.view.MotionEvent
import android.view.View
import android.view.ViewStructure
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import android.view.autofill.AutofillValue
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection

/**
 * The activity's content view. It draws nothing, since the UI goes to the window's own surface. It
 * fills the window and takes the focus, the keyboard, the insets, accessibility and autofill.
 *
 * [host] gives the current host handle, 0 once it is gone. [afterCall] runs after every call into
 * the host.
 */
class HostView(
    context: Context,
    private val host: () -> Long,
    private val afterCall: (Boolean) -> Unit,
) : View(context) {
    private val info = IntArray(4)
    private val probe = IntArray(4)
    /** The connection last given to the keyboard. An older one does nothing once closed. */
    private var connection: RustInputConnection? = null

    internal val hostAutofill = HostAutofill(AndroidAutofill(this), RustAutofillFields(host))

    private val accessibility = context.getSystemService(AccessibilityManager::class.java)

    private val provider = object : AccessibilityNodeProvider() {
        override fun createAccessibilityNodeInfo(virtualViewId: Int): AccessibilityNodeInfo? {
            val h = host()
            return if (h == 0L) {
                null
            } else {
                RustBridge.nativeA11yNodeInfo(h, this@HostView, virtualViewId)
            }
        }

        override fun findFocus(focus: Int): AccessibilityNodeInfo? {
            val h = host()
            return if (h == 0L) null else RustBridge.nativeA11yFindFocus(h, this@HostView, focus)
        }

        override fun performAction(virtualViewId: Int, action: Int, arguments: Bundle?): Boolean {
            val h = host()
            if (h == 0L) return false
            val handled = RustBridge.nativeA11yAction(h, virtualViewId, action, arguments)
            // A click may have changed the UI or asked for the keyboard.
            afterCall(true)
            flushAccessibility()
            return handled
        }
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        setWillNotDraw(true)
        // From Android 14 only real accessibility tools (TalkBack, Switch Access, Voice Access) may
        // read the UI. Earlier versions have no such control.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            setAccessibilityDataSensitive(View.ACCESSIBILITY_DATA_SENSITIVE_YES)
        }
        // Keeps this view's class and bounds from the system's content capture.
        importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
        // Until a hinted field has the focus. From Android 14 a view marked like this can still be
        // in the structure, so the structure below stays empty as well.
        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    }

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider = provider

    /** Rust's adapter holds a copy of what is on screen for as long as it lives. */
    private val accessibilityOff =
        AccessibilityManager.AccessibilityStateChangeListener { enabled ->
            val h = host()
            if (!enabled && h != 0L) RustBridge.nativeA11yDeactivate(h)
        }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        accessibility?.addAccessibilityStateChangeListener(accessibilityOff)
    }

    override fun onDetachedFromWindow() {
        accessibility?.removeAccessibilityStateChangeListener(accessibilityOff)
        super.onDetachedFromWindow()
    }

    /**
     * The assistant builds its view structure from the accessibility nodes, text included. It gets
     * none. `FLAG_SECURE` keeps it out too, but not in a build that allows screenshots.
     */
    override fun onProvideVirtualStructure(structure: ViewStructure) {}

    /**
     * The hinted fields, without their texts, while an autofill session is open. `super` is not
     * called here or in the two functions below: in autofill's compatibility mode it copies the
     * accessibility nodes with their texts.
     */
    override fun onProvideAutofillVirtualStructure(structure: ViewStructure, flags: Int) =
        AndroidAutofill.describe(structure, hostAutofill.fields())

    override fun autofill(values: SparseArray<AutofillValue>) =
        afterCall(hostAutofill.fill(values.size()) { AndroidAutofill.valueAt(values, it) })

    /** The platform's own answer is true for any id. */
    override fun isVisibleToUserForAutofill(virtualId: Int): Boolean =
        hostAutofill.shows(virtualId)

    /**
     * With touch exploration on, a finger arrives as hovers, and Rust finds the node under it. A
     * mouse's hovers go to the platform, so they never start the accessibility tree.
     */
    override fun dispatchHoverEvent(event: MotionEvent): Boolean {
        val h = host()
        if (h != 0L && accessibility?.isTouchExplorationEnabled == true &&
            RustBridge.nativeA11yHover(h, event.actionMasked, event.x, event.y)
        ) {
            flushAccessibility()
            return true
        }
        return super.dispatchHoverEvent(event)
    }

    /** Raises the accessibility events that Rust queued. Not from inside a native call. */
    fun flushAccessibility() {
        val h = host()
        if (h != 0L) RustBridge.nativeA11yFlush(h, this)
    }

    /** True only while a field has the focus, so the app does not start with the keyboard open. */
    override fun onCheckIsTextEditor(): Boolean {
        val h = host()
        return h != 0L && RustBridge.nativeEditorInfo(h, probe)
    }

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        val h = host()
        if (h == 0L || !RustBridge.nativeEditorInfo(h, info)) {
            connection = null
            return null
        }
        // Android closes the old connection only after this one exists, so its finishComposingText
        // never arrives. Rust ends the composing text and any open batch here.
        afterCall(RustBridge.nativeImeEdit(h, RustInputConnection.OP_RESET, null, 0, 0))
        outAttrs.inputType = info[0]
        outAttrs.imeOptions = info[1]
        outAttrs.initialSelStart = info[2]
        outAttrs.initialSelEnd = info[3]
        // A secret goes to the keyboard in no form, not even as bullets.
        if (!isPassword(info[0])) {
            val before = RustBridge
                .nativeImeText(h, RustInputConnection.TEXT_BEFORE, SURROUNDING).orEmpty()
            val selected =
                RustBridge.nativeImeText(h, RustInputConnection.TEXT_SELECTED, 0).orEmpty()
            val after = RustBridge
                .nativeImeText(h, RustInputConnection.TEXT_AFTER, SURROUNDING).orEmpty()
            outAttrs.setInitialSurroundingSubText(
                before + selected + after,
                info[2] - before.length,
            )
            outAttrs.initialCapsMode = TextUtils.getCapsMode(before, before.length, info[0])
        }
        val connection = RustInputConnection(this, host, afterCall) { it === this.connection }
        this.connection = connection
        return connection
    }

    private fun isPassword(inputType: Int): Boolean {
        val variation = inputType and InputType.TYPE_MASK_VARIATION
        return when (inputType and InputType.TYPE_MASK_CLASS) {
            InputType.TYPE_CLASS_TEXT -> variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD
            InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
            else -> false
        }
    }

    private companion object {
        /** UTF-16 units on each side of the selection. `EditorInfo` keeps about 2,048 in all. */
        const val SURROUNDING = 1024
    }
}
