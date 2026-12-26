package dev.framebind.nativetwin

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import android.text.Editable
import android.text.TextWatcher
import android.view.ActionMode
import android.view.Gravity
import android.view.InputDevice
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.textclassifier.TextClassifier
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout

/**
 * A platform `EditText` for one [Field] of the Fields page: the gallery's text field and secret
 * field (crates/framebind-widgets/src/field/mod.rs, field/input.rs). Every way text leaves the
 * field asks [TextGate]: the toolbars drop the items it refuses; the menu items, the Ctrl
 * shortcuts, the keyboard's menu and the accessibility copy and cut all reach
 * [onTextContextMenuItem] (the accessibility actions are also checked first); the editor's
 * two drag starts (a long press inside the selection, a mouse move over it) are taken before
 * the editor sees them. A shown password's copy is made here, as a sensitive clip.
 */
class FieldEditText(context: Context, val field: Field) : EditText(context) {
    /** The secret shows (its eye was tapped); always false for a field that is not secret. */
    var revealed = false

    private val menuRule = object : ActionMode.Callback {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean = true

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
            for (id in TextGate.menuItemsToRemove(field, revealed)) menu.removeItem(id)
            return true
        }

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean = false

        override fun onDestroyActionMode(mode: ActionMode) {}
    }

    init {
        customSelectionActionModeCallback = menuRule
        customInsertionActionModeCallback = menuRule
        // Taken, the editor sees the long press as handled and starts no drag.
        setOnLongClickListener { TextGate.consumeLongPress(field, hasSelection()) }
    }

    override fun onTextContextMenuItem(id: Int): Boolean =
        when (TextGate.onMenuItem(id, field, revealed)) {
            MenuDecision.PLATFORM -> super.onTextContextMenuItem(id)
            MenuDecision.REFUSE -> false
            MenuDecision.SENSITIVE_COPY -> copySelectionAsSensitive()
        }

    /** The selection to the clipboard, marked sensitive, cleared after 60 s; kept nowhere here. */
    private fun copySelectionAsSensitive(): Boolean {
        val start = selectionStart
        val end = selectionEnd
        if (start < 0 || start == end) return false
        val selected = text.subSequence(minOf(start, end), maxOf(start, end))
        val copied = SensitiveClipboard.copy(context, selected)
        // As the platform's copy: the toolbar goes, here by collapsing the selection.
        if (copied) setSelection(maxOf(start, end))
        return copied
    }

    // No field takes part in autofill, as in the gallery (its host gives autofill an empty
    // structure). An importance flag is not enough: from API 34 a field that is not important
    // for autofill can still start a fill request (View.isAutofillable), and on the test phone
    // a tap on Name opened the autofill service's window over the page. No autofill type is
    // the first thing that check reads, so no field starts a request.
    override fun getAutofillType(): Int = View.AUTOFILL_TYPE_NONE

    override fun performAccessibilityAction(action: Int, arguments: Bundle?): Boolean {
        if (TextGate.refusesAccessibility(action, field, revealed)) return false
        return super.performAccessibilityAction(action, arguments)
    }

    @Suppress("ClickableViewAccessibility") // A taken mouse move is not a click.
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val mouseMove = event.isFromSource(InputDevice.SOURCE_MOUSE) &&
            event.actionMasked == MotionEvent.ACTION_MOVE
        if (TextGate.consumeMouseMove(field, mouseMove, hasSelection())) return true
        return super.onTouchEvent(event)
    }
}

/**
 * The system clipboard for a shown password's copy, as the gallery's host does it
 * (android/host Clipboard.kt): the clip marked `EXTRA_IS_SENSITIVE` (API 33+) and cleared
 * after 60 s if the clipboard still holds it ([SensitiveClip]). Main thread only. Kept for
 * the process, so the clear runs after the page is popped; `MainActivity` also runs
 * [clearIfDue] on resume and on window focus, for a clear that came due in the background.
 */
object SensitiveClipboard {
    private val handler = Handler(Looper.getMainLooper())
    private val clip = SensitiveClip()
    private var app: Context? = null
    private val check = Runnable { app?.let { clearIfDue(it) } }

    /** Puts [text] on the clipboard; false when the system refused it. */
    fun copy(context: Context, text: CharSequence): Boolean {
        val appContext = context.applicationContext
        val manager = appContext.getSystemService(ClipboardManager::class.java) ?: return false
        val data = ClipData.newPlainText("", text)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            data.description.extras = PersistableBundle().apply {
                putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
            }
        }
        try {
            manager.setPrimaryClip(data)
        } catch (e: RuntimeException) {
            // A clip too large for a binder transaction: refused, as the gallery's host does.
            return false
        }
        // The system stamps its own copy of the clip; read back while the app has the focus.
        clip.copied(manager.primaryClipDescription?.timestamp ?: 0L, SystemClock.elapsedRealtime())
        app = appContext
        handler.removeCallbacks(check)
        handler.postDelayed(check, SensitiveClip.CLEAR_AFTER_MS)
        return true
    }

    /** Clears the clip if it is due and still ours; also run when the window gains focus. */
    fun clearIfDue(context: Context) {
        val app = context.applicationContext
        val manager = app.getSystemService(ClipboardManager::class.java) ?: return
        val stamp = manager.primaryClipDescription?.timestamp
        if (clip.shouldClear(stamp, SystemClock.elapsedRealtime())) manager.clearPrimaryClip()
    }
}

/** Calls [f] after each change of a field's text (field/mod.rs `TextField::on_change`). */
class AfterChange(private val f: (Editable) -> Unit) : TextWatcher {
    override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) {}

    override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) {}

    override fun afterTextChanged(s: Editable) = f(s)
}

/** Where an editor-action call came from, for [EnterChain.decide]. Twin only. */
fun enterSource(event: KeyEvent?): EnterSource =
    enterSource(event != null, event?.keyCode ?: 0, event?.action ?: 0)

/**
 * Builds the field boxes of the Fields page with the gallery's look (framebind-widgets
 * field/layout.rs `style_box`, field/eye.rs `style_eye`): a 1 dp `Outline` border
 * (2 dp `Primary` while focused), `RADIUS.m` corners, the surface colour, 16 × 12 dp padding,
 * at least 48 dp tall, Body text, the placeholder in `OnSurfaceMuted`, a 2 dp `Primary` caret.
 */
class FieldBoxes(private val ui: Ui) {
    fun edit(field: Field): FieldEditText {
        val et = FieldEditText(ui.context, field)
        et.hint = field.placeholder
        et.includeFontPadding = false
        et.inputType = EditorConfig.inputType(field, revealed = false)
        et.imeOptions = EditorConfig.imeOptions(field)
        if (field.kind == FieldKind.MULTILINE) {
            // After the input type, which resets the line counts.
            et.minLines = FieldsText.NOTE_MIN_LINES
            et.maxLines = FieldsText.NOTE_MAX_LINES
            et.gravity = Gravity.TOP or Gravity.START
        } else {
            et.gravity = Gravity.CENTER_VERTICAL or Gravity.START
        }
        if (field.kind == FieldKind.SECRET) {
            // Never written to the saved instance state, never offered to autofill or
            // content capture, on the field itself so any page that reuses it keeps this.
            et.isSaveEnabled = false
            et.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            et.importantForContentCapture =
                View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
            // No text classifier, so the toolbar offers no smart action (Open, Dial) that
            // would put a shown secret into an Intent; the gallery has no smart actions.
            et.setTextClassifier(TextClassifier.NO_OP)
        }
        et.minHeight = ui.dp(Tokens.MIN_TOUCH_DP)
        et.minimumHeight = ui.dp(Tokens.MIN_TOUCH_DP)
        ui.bind { styleEdit(et) }
        return et
    }

    private fun styleEdit(et: FieldEditText) {
        val c = ui.colors
        ui.style(et, TypeRole.BODY, ColorRole.ON_SURFACE)
        et.setHintTextColor(c.onSurfaceMuted)
        // The gallery's selection: Primary at alpha 0x55.
        et.highlightColor = (c.primary and 0x00FFFFFF) or (0x55 shl 24)
        et.textCursorDrawable = GradientDrawable().apply {
            setColor(c.primary)
            setSize(ui.dp(2f), ui.dp(2f))
        }
        et.background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), box(2f, c.primary))
            addState(intArrayOf(), box(1f, c.outline))
        }
        // After the background, which may reset it. A secret's end is its 48 dp eye.
        val end = if (et.field.kind == FieldKind.SECRET) Tokens.MIN_TOUCH_DP else Tokens.space.l
        et.setPaddingRelative(
            ui.dp(Tokens.space.l), ui.dp(Tokens.space.m), ui.dp(end), ui.dp(Tokens.space.m),
        )
    }

    private fun box(strokeDp: Float, stroke: Int) = GradientDrawable().apply {
        cornerRadius = Tokens.radius.m * ui.density
        setColor(ui.colors.surface)
        setStroke(ui.dp(strokeDp), stroke)
    }

    /** Sets a secret field's input type for [revealed], keeping the caret and the look. */
    fun showSecret(et: FieldEditText, revealed: Boolean) {
        val start = et.selectionStart
        val end = et.selectionEnd
        et.revealed = revealed
        et.inputType = EditorConfig.inputType(et.field, revealed)
        // The input type picks a monospace face for a password; the gallery keeps Body.
        ui.style(et, TypeRole.BODY, ColorRole.ON_SURFACE)
        if (start >= 0 && end >= 0) et.setSelection(start, end)
    }

    /**
     * A secret field with its eye: the "Show" or "Hide" label (Label type, `Primary`) in a
     * 48 dp square at the box's end, a toggle button named [Reveal.label] to accessibility
     * services. The field's text never goes into a description.
     */
    fun secret(et: FieldEditText, reveal: Reveal, onEye: () -> Unit): Pair<FrameLayout, Button> {
        val frame = FrameLayout(ui.context)
        frame.addView(et, FrameLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT))
        val eye = Button(ui.context)
        eye.text = reveal.eyeText
        eye.isAllCaps = false
        eye.stateListAnimator = null
        eye.elevation = 0f
        eye.includeFontPadding = false
        eye.isSingleLine = true
        eye.gravity = Gravity.CENTER
        eye.minWidth = 0
        eye.minimumWidth = 0
        eye.minHeight = 0
        eye.minimumHeight = 0
        eye.setPadding(0, 0, 0, 0)
        eye.contentDescription = reveal.label
        // Its background has no focused state; outside touch mode the platform would draw
        // its default highlight over it, which the gallery's eye does not have.
        eye.defaultFocusHighlightEnabled = false
        eye.accessibilityDelegate = ToggleDelegate(reveal)
        eye.setOnClickListener { onEye() }
        ui.bind {
            ui.style(eye, TypeRole.LABEL, ColorRole.PRIMARY)
            eye.background = StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_pressed), pill(ui.colors.surfacePressed))
                addState(intArrayOf(), pill(Color.TRANSPARENT))
            }
        }
        val lp = FrameLayout.LayoutParams(ui.dp(Tokens.MIN_TOUCH_DP), MATCH, Gravity.END)
        frame.addView(eye, lp)
        return frame to eye
    }

    private fun pill(color: Int) = GradientDrawable().apply {
        cornerRadius = Tokens.radius.full * ui.density
        setColor(color)
    }

    private companion object {
        const val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
    }
}

/**
 * The eye to accessibility services (field/eye.rs `build_eye`): a toggle button, checked while
 * the secret shows, under its one fixed name.
 */
private class ToggleDelegate(private val reveal: Reveal) : View.AccessibilityDelegate() {
    override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(host, info)
        info.className = "android.widget.ToggleButton"
        info.isCheckable = true
        @Suppress("DEPRECATION") // setChecked(int) is API 36; minSdk is 30.
        info.isChecked = reveal.shown
    }
}
