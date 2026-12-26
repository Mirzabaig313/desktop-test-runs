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
 * The activity's content view. It never draws: the UI is drawn into the window's own surface,
 * which [HostActivity] takes (`Window.takeSurface`), so the view hierarchy draws nothing. It
 * fills the window, so its coordinates are the surface's. What it is for:
 *
 * - the focus, and the keyboard: it is a text editor while a field in the UI has the focus.
 *   [onCreateInputConnection] sets the keyboard up from the focused field and hands it a
 *   [RustInputConnection], or returns null when no field is focused;
 * - accessibility: services see the UI's nodes through [getAccessibilityNodeProvider] and
 *   touch exploration's hovers; Rust's AccessKit adapter answers both. The events it queues are
 *   raised by `nativeA11yFlush`, after every call into the host (here and in [HostActivity]);
 * - autofill: a field with a hint is a virtual child of this view while the form it is in is open
 *   ([HostAutofill]); a UI without hints shows none;
 * - the window insets, the keyboard's included: [HostActivity] listens for them on this view.
 *
 * `host` gives the current host handle (0 once it is gone); `afterCall` runs after every call
 * into it, as in [RustInputConnection].
 */
class HostView(
    context: Context,
    private val host: () -> Long,
    private val afterCall: (Boolean) -> Unit,
) : View(context) {
    private val info = IntArray(4)
    private val probe = IntArray(4)
    /** The connection last handed to the keyboard; an older one does nothing once closed. */
    private var connection: RustInputConnection? = null

    /** What Android's autofill is told, and the texts it gives back. */
    internal val hostAutofill = HostAutofill(AndroidAutofill(this), RustAutofillFields(host))

    private val accessibility = context.getSystemService(AccessibilityManager::class.java)

    /** The UI's nodes, one provider for the view's life; every call goes to Rust. */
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
        // Nothing to draw (see above); the window's surface is the renderer's alone.
        setWillNotDraw(true)
        // API 34+: only real accessibility tools (TalkBack, Switch Access, Voice Access) may
        // read the UI, which holds vault content. API 30–33 has no such control.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            setAccessibilityDataSensitive(View.ACCESSIBILITY_DATA_SENSITIVE_YES)
        }
        // Content capture would report this view (its class and bounds: we hand it no virtual
        // nodes) to the system's capture service. Excluded with anything below it, nothing
        // goes. API 30, our minSdk.
        importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
        // Until a hinted field has the focus (HostAutofill). The guard is the empty structure
        // below: from Android 14 a view marked so can be in the structure all the same.
        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    }

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider = provider

    /**
     * Turned off, accessibility leaves nothing behind in Rust: its adapter holds a copy of
     * what is on screen (a shown password, an open note) for as long as it lives.
     */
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
     * The assistant ("what's on my screen") would build its view structure from the same
     * nodes, text included; it gets none. `FLAG_SECURE` keeps a release build's window from
     * it too, but not a build made with screenshots allowed.
     */
    override fun onProvideVirtualStructure(structure: ViewStructure) {}

    /**
     * The hinted fields that can be filled now, without their texts, while a session is open, and
     * nothing at any other time. `super` is not called: in autofill's compatibility mode (for
     * browsers the system lists) it copies the accessibility nodes, texts included; this app is
     * not listed, but nothing would stop it. The same holds for the two functions below.
     */
    override fun onProvideAutofillVirtualStructure(structure: ViewStructure, flags: Int) =
        AndroidAutofill.describe(structure, hostAutofill.fields())

    /** The user picked a suggestion: each text goes to Rust, which checks and wipes it. */
    override fun autofill(values: SparseArray<AutofillValue>) =
        afterCall(hostAutofill.fill(values.size()) { AndroidAutofill.valueAt(values, it) })

    /** The platform's own answer is true for any id. */
    override fun isVisibleToUserForAutofill(virtualId: Int): Boolean =
        hostAutofill.shows(virtualId)

    /**
     * Touch exploration (TalkBack) sends the finger as hovers: Rust says which node is under
     * it. A mouse's hovers, with touch exploration off, go to the platform as before, so they
     * never start the accessibility tree.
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

    /** Raises the accessibility events Rust queued; outside any native call. */
    fun flushAccessibility() {
        val h = host()
        if (h != 0L) RustBridge.nativeA11yFlush(h, this)
    }

    /**
     * True only while a field has the focus, so the platform never treats the bare page as an
     * editor (no keyboard on launch). Asking has no side effect: it queues no request and does
     * not restart input.
     */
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
        // The keyboard starts this connection with nothing composing and no batch open, and
        // the old connection's finishComposingText never arrives (it is closed after this one
        // exists): Rust ends both on its side too. It changes neither the text nor the
        // selection read above, and queues no request.
        afterCall(RustBridge.nativeImeEdit(h, RustInputConnection.OP_RESET, null, 0, 0))
        outAttrs.inputType = info[0]
        outAttrs.imeOptions = info[1]
        outAttrs.initialSelStart = info[2]
        outAttrs.initialSelEnd = info[3]
        // A secret's text never goes to the keyboard, not even as the bullets it would get.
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
        /** UTF-16 units on each side of the selection; `EditorInfo` keeps about 2 048 in all. */
        const val SURROUNDING = 1024
    }
}
