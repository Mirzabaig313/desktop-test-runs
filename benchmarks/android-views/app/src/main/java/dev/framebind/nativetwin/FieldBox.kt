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

/** The gallery's text field and secret field. */
class FieldEditText(context: Context, val field: Field) : EditText(context) {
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
        setOnLongClickListener { TextGate.consumeLongPress(field, hasSelection()) }
    }

    override fun onTextContextMenuItem(id: Int): Boolean =
        when (TextGate.onMenuItem(id, field, revealed)) {
            MenuDecision.PLATFORM -> super.onTextContextMenuItem(id)
            MenuDecision.REFUSE -> false
            MenuDecision.SENSITIVE_COPY -> copySelectionAsSensitive()
        }

    private fun copySelectionAsSensitive(): Boolean {
        val start = selectionStart
        val end = selectionEnd
        if (start < 0 || start == end) return false
        val selected = text.subSequence(minOf(start, end), maxOf(start, end))
        val copied = SensitiveClipboard.copy(context, selected)
        if (copied) setSelection(maxOf(start, end))
        return copied
    }

    override fun getAutofillType(): Int = View.AUTOFILL_TYPE_NONE

    override fun performAccessibilityAction(action: Int, arguments: Bundle?): Boolean {
        if (TextGate.refusesAccessibility(action, field, revealed)) return false
        return super.performAccessibilityAction(action, arguments)
    }

    @Suppress("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val mouseMove = event.isFromSource(InputDevice.SOURCE_MOUSE) &&
            event.actionMasked == MotionEvent.ACTION_MOVE
        if (TextGate.consumeMouseMove(field, mouseMove, hasSelection())) return true
        return super.onTouchEvent(event)
    }
}

object SensitiveClipboard {
    private val handler = Handler(Looper.getMainLooper())
    private val clip = SensitiveClip()
    private var app: Context? = null
    private val check = Runnable { app?.let { clearIfDue(it) } }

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
            return false
        }
        clip.copied(manager.primaryClipDescription?.timestamp ?: 0L, SystemClock.elapsedRealtime())
        app = appContext
        handler.removeCallbacks(check)
        handler.postDelayed(check, SensitiveClip.CLEAR_AFTER_MS)
        return true
    }

    fun clearIfDue(context: Context) {
        val app = context.applicationContext
        val manager = app.getSystemService(ClipboardManager::class.java) ?: return
        val stamp = manager.primaryClipDescription?.timestamp
        if (clip.shouldClear(stamp, SystemClock.elapsedRealtime())) manager.clearPrimaryClip()
    }
}

class AfterChange(private val f: (Editable) -> Unit) : TextWatcher {
    override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) {}

    override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) {}

    override fun afterTextChanged(s: Editable) = f(s)
}

fun enterSource(event: KeyEvent?): EnterSource =
    enterSource(event != null, event?.keyCode ?: 0, event?.action ?: 0)

class FieldBoxes(private val ui: Ui) {
    fun edit(field: Field): FieldEditText {
        val et = FieldEditText(ui.context, field)
        et.hint = field.placeholder
        et.includeFontPadding = false
        et.inputType = EditorConfig.inputType(field, revealed = false)
        et.imeOptions = EditorConfig.imeOptions(field)
        if (field.kind == FieldKind.MULTILINE) {
            et.minLines = FieldsText.NOTE_MIN_LINES
            et.maxLines = FieldsText.NOTE_MAX_LINES
            et.gravity = Gravity.TOP or Gravity.START
        } else {
            et.gravity = Gravity.CENTER_VERTICAL or Gravity.START
        }
        if (field.kind == FieldKind.SECRET) {
            et.isSaveEnabled = false
            et.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            et.importantForContentCapture =
                View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
            // No text classifier: its smart actions would put a shown secret into an Intent.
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
        et.highlightColor = (c.primary and 0x00FFFFFF) or (0x55 shl 24)
        et.textCursorDrawable = GradientDrawable().apply {
            setColor(c.primary)
            setSize(ui.dp(2f), ui.dp(2f))
        }
        et.background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), box(2f, c.primary))
            addState(intArrayOf(), box(1f, c.outline))
        }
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

    fun showSecret(et: FieldEditText, revealed: Boolean) {
        val start = et.selectionStart
        val end = et.selectionEnd
        et.revealed = revealed
        et.inputType = EditorConfig.inputType(et.field, revealed)
        ui.style(et, TypeRole.BODY, ColorRole.ON_SURFACE)
        if (start >= 0 && end >= 0) et.setSelection(start, end)
    }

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

private class ToggleDelegate(private val reveal: Reveal) : View.AccessibilityDelegate() {
    override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(host, info)
        info.className = "android.widget.ToggleButton"
        info.isCheckable = true
        @Suppress("DEPRECATION")
        info.isChecked = reveal.shown
    }
}
