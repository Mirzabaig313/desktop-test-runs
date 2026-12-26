package dev.framebind.nativetwin.pages

import android.content.Context
import android.icu.text.BreakIterator
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import dev.framebind.nativetwin.AfterChange
import dev.framebind.nativetwin.ButtonVariant
import dev.framebind.nativetwin.ColorRole
import dev.framebind.nativetwin.ContinueOutcome
import dev.framebind.nativetwin.EchoLine
import dev.framebind.nativetwin.EnterAction
import dev.framebind.nativetwin.EnterChain
import dev.framebind.nativetwin.EnterOutcome
import dev.framebind.nativetwin.Field
import dev.framebind.nativetwin.FieldBoxes
import dev.framebind.nativetwin.FieldEditText
import dev.framebind.nativetwin.FieldsForm
import dev.framebind.nativetwin.FieldsText
import dev.framebind.nativetwin.GraphemeCounter
import dev.framebind.nativetwin.MaskRule
import dev.framebind.nativetwin.MaskTrigger
import dev.framebind.nativetwin.MainActivity
import dev.framebind.nativetwin.NicknameSwitch
import dev.framebind.nativetwin.Page
import dev.framebind.nativetwin.Reveal
import dev.framebind.nativetwin.Tokens
import dev.framebind.nativetwin.TypeRole
import dev.framebind.nativetwin.Ui
import dev.framebind.nativetwin.enterSource

/**
 * The Fields page (crates/framebind-gallery/src/fields.rs), section for section: the top bar;
 * the Fields card (Name, Email with its error line, Password with its eye, Continue); 304 dp
 * of empty space (`NOTE_DROP_DP`); the Note card (the echo line, then a note of 3 to 8 lines);
 * the Form states card (a one-time code with its own eye name that never copies, a nickname
 * field and the button that disables it). Platform `EditText`s; the rules are in
 * FieldsModel.kt and EchoLine.kt, this class only wires them to views.
 *
 * Next on Name and Email moves the focus on, Done on the password gives it up (the keyboard
 * hides). Continue is enabled while the email and the password hold text; with no `@` in the
 * email it shows the error under it and gives it the focus and the keyboard.
 */
class FieldsPage(private val app: MainActivity, ui: Ui) : Page(ui) {
    override val view: PageRoot = PageRoot(app)

    private val boxes = FieldBoxes(ui)
    private val form = FieldsForm()
    private val nicknameSwitch = NicknameSwitch()
    private val echo = EchoLine(IcuGraphemes())
    private val edits = HashMap<Field, FieldEditText>()
    private val reveals = HashMap<Field, Reveal>()
    private val secretFrames = HashMap<Field, View>()
    private val eyes = HashMap<Field, Button>()
    private lateinit var errorLine: TextView
    private lateinit var continueButton: Button
    private lateinit var echoView: TextView
    private val imm = app.getSystemService(InputMethodManager::class.java)

    init {
        view.orientation = LinearLayout.VERTICAL
        view.onPressDown = { x, y -> maskSecretsOutside(x, y) }
        view.onWindowVisibility = { v -> for (f in reveals.keys) maskOn(f, MaskRule.window(v)) }
        view.addView(ui.topBar(FieldsText.PAGE_TITLE) { app.pop() })
        val column = ui.column(Tokens.space.m)
        val pad = ui.dp(Tokens.space.l)
        column.setPadding(pad, pad, pad, pad)
        column.addView(accountCard())
        column.addView(space(FieldsText.NOTE_DROP_DP))
        column.addView(noteCard())
        column.addView(formStatesCard())
        val scroll = ScrollView(app)
        // No scrollbar: the gallery draws none (as the Home page).
        scroll.isVerticalScrollBarEnabled = false
        scroll.addView(column, ViewGroup.LayoutParams(MATCH, WRAP))
        view.addView(scroll, LinearLayout.LayoutParams(MATCH, 0, 1f))
        ui.bind { view.setBackgroundColor(ui.colors.background) }
        updateContinue()
        updateEcho()
    }

    private fun accountCard(): LinearLayout {
        val card = ui.card()
        ui.cardHeader(card, FieldsText.ACCOUNT_TITLE, FieldsText.ACCOUNT_STATUS)
        val name = edit(Field.NAME)
        name.addTextChangedListener(AfterChange { echo.nameChanged(it); updateEcho() })
        card.addView(name)
        card.addView(emailWithError())
        val password = edit(Field.PASSWORD)
        // Of the password only whether it is empty is read: its text and length go nowhere.
        password.addTextChangedListener(AfterChange { updateContinue() })
        card.addView(secret(Field.PASSWORD))
        continueButton = ui.button(FieldsText.CONTINUE, ButtonVariant.FILLED) { onContinue() }
        val row = ui.row()
        row.addView(continueButton)
        card.addView(row)
        return card
    }

    /** The email and the line under it: `Danger` Caption, 4 dp below, no room while empty. */
    private fun emailWithError(): LinearLayout {
        val email = edit(Field.EMAIL)
        email.addTextChangedListener(
            AfterChange {
                echo.emailChanged(it)
                updateEcho()
                updateContinue()
            },
        )
        email.accessibilityDelegate = ErrorDelegate(form)
        errorLine = ui.text("", TypeRole.CAPTION, ColorRole.DANGER)
        // The email carries the error for accessibility services, as the gallery's box does.
        errorLine.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        errorLine.visibility = View.GONE
        val wrap = ui.column()
        wrap.addView(email)
        val lp = LinearLayout.LayoutParams(MATCH, WRAP)
        lp.topMargin = ui.dp(Tokens.space.xs)
        wrap.addView(errorLine, lp)
        return wrap
    }

    private fun noteCard(): LinearLayout {
        val card = ui.card()
        ui.cardHeader(card, FieldsText.NOTE_TITLE, FieldsText.NOTE_STATUS)
        echoView = ui.text("", TypeRole.CAPTION, ColorRole.ON_SURFACE_MUTED)
        card.addView(echoView)
        val note = edit(Field.NOTE)
        note.addTextChangedListener(AfterChange { echo.noteChanged(it); updateEcho() })
        card.addView(note)
        return card
    }

    private fun formStatesCard(): LinearLayout {
        val card = ui.card()
        ui.cardHeader(card, FieldsText.STATES_TITLE, FieldsText.STATES_STATUS)
        edit(Field.CODE)
        card.addView(secret(Field.CODE))
        card.addView(edit(Field.NICKNAME))
        lateinit var toggle: Button
        toggle = ui.button(nicknameSwitch.label, ButtonVariant.TONAL) {
            nicknameSwitch.toggle()
            toggle.text = nicknameSwitch.label
            setNicknameEnabled(nicknameSwitch.on)
        }
        val row = ui.row()
        row.addView(toggle)
        card.addView(row)
        return card
    }

    /** A field with its Enter action and, for a secret, the masking on focus loss. */
    private fun edit(field: Field): FieldEditText {
        val et = boxes.edit(field)
        edits[field] = et
        et.setOnEditorActionListener { _, actionId, event ->
            when (EnterChain.decide(field, enterSource(event), actionId)) {
                EnterOutcome.RUN -> {
                    runAction(field)
                    true
                }
                EnterOutcome.CONSUME -> true
                EnterOutcome.PASS -> false
            }
        }
        if (field.revealLabel != null) {
            reveals[field] = Reveal(field)
            et.setOnFocusChangeListener { _, has -> maskOn(field, MaskRule.focus(has)) }
        }
        return et
    }

    private fun secret(field: Field): FrameLayout {
        val et = edits.getValue(field)
        val reveal = reveals.getValue(field)
        val (frame, eye) = boxes.secret(et, reveal) {
            reveal.toggle()
            showSecret(field)
        }
        secretFrames[field] = frame
        eyes[field] = eye
        return frame
    }

    private fun runAction(field: Field) {
        when (field.action) {
            EnterAction.NEXT -> EnterChain.next(field)?.let { edits.getValue(it).requestFocus() }
            EnterAction.DONE -> giveUpFocus()
            EnterAction.DEFAULT -> Unit
        }
    }

    private fun onContinue() {
        // A disabled Button still runs its listener for an accessibility click (View's
        // ACTION_CLICK checks only that it is clickable); the gallery refuses it.
        if (!continueEnabled()) return
        val email = edits.getValue(Field.EMAIL)
        when (form.onContinue(email.text)) {
            ContinueOutcome.FOCUS_EMAIL -> {
                email.requestFocus()
                imm.showSoftInput(email, 0)
            }
            ContinueOutcome.GIVE_UP_FOCUS -> giveUpFocus()
        }
        val error = form.emailError
        errorLine.text = error ?: ""
        errorLine.visibility = if (error == null) View.GONE else View.VISIBLE
    }

    /**
     * Gives the focus up and hides the keyboard, as the gallery's `focus.set(None)`. The page
     * root takes the focus: out of touch mode (after the script's key events) a plain
     * `clearFocus()` hands it to the first focusable view instead.
     */
    private fun giveUpFocus() {
        view.requestFocus()
        imm.hideSoftInputFromWindow(view.windowToken, 0)
    }

    private fun continueEnabled(): Boolean = FieldsForm.continueEnabled(
        emailEmpty = edits.getValue(Field.EMAIL).text.isEmpty(),
        passwordEmpty = edits.getValue(Field.PASSWORD).text.isEmpty(),
    )

    private fun updateContinue() {
        val on = continueEnabled()
        continueButton.isEnabled = on
        continueButton.alpha = FieldsText.opacity(on)
    }

    private fun updateEcho() {
        echoView.text = echo.line(edits.getValue(Field.EMAIL).text)
    }

    /** Disabled: dimmed, not focusable, and the focus and any selection given up. */
    private fun setNicknameEnabled(on: Boolean) {
        val nickname = edits.getValue(Field.NICKNAME)
        if (!on) {
            if (nickname.hasFocus()) giveUpFocus()
            nickname.setSelection(nickname.selectionEnd.coerceAtLeast(0))
        }
        nickname.isEnabled = on
        nickname.alpha = FieldsText.opacity(on)
    }

    private fun showSecret(field: Field) {
        val reveal = reveals.getValue(field)
        boxes.showSecret(edits.getValue(field), reveal.shown)
        val eye = eyes.getValue(field)
        eye.text = reveal.eyeText
    }

    /** Masks [field]'s secret when [MaskRule] says [trigger] does. */
    private fun maskOn(field: Field, trigger: MaskTrigger) {
        if (reveals.getValue(field).on(trigger)) showSecret(field)
    }

    /** A press outside a shown secret's box and eye masks it (the gallery's `Env::press`). */
    private fun maskSecretsOutside(x: Float, y: Float) {
        for (field in reveals.keys) {
            maskOn(field, MaskRule.press(view.contains(secretFrames.getValue(field), x, y)))
        }
    }

    private fun space(dp: Float): View = View(app).apply {
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        layoutParams = LinearLayout.LayoutParams(MATCH, ui.dp(dp))
    }

    override fun onRemoved() {
        // Empties the two secrets' text before the page's views go. It does not wipe the
        // memory the text used (Kotlin cannot), and it calls the password's watcher once.
        edits[Field.PASSWORD]?.text?.clear()
        edits[Field.CODE]?.text?.clear()
    }

    private companion object {
        const val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
        const val WRAP = ViewGroup.LayoutParams.WRAP_CONTENT
    }
}

/**
 * The page's root, for the masking of field/eye.rs `mask_when_unused`. It reports each
 * touch's down (to mask a shown secret pressed outside) and the window's visibility (the
 * gallery masks in the background). It also takes the focus when a field gives it up,
 * drawing nothing for it. It keeps the page's views out of the autofill structure, as the
 * activity root does; this flag alone did not stop a fill request on the phone (2026-11-19),
 * so the fields' gate is FieldEditText's getAutofillType.
 */
class PageRoot(context: Context) : LinearLayout(context) {
    var onPressDown: (Float, Float) -> Unit = { _, _ -> }
    var onWindowVisibility: (Int) -> Unit = {}
    private val at = IntArray(2)

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        importantForAutofill = IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        // It takes the focus when a field gives it up; outside touch mode the platform would
        // draw its default highlight over the whole page, which the gallery does not.
        defaultFocusHighlightEnabled = false
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_DOWN) onPressDown(ev.rawX, ev.rawY)
        return super.dispatchTouchEvent(ev)
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        onWindowVisibility(visibility)
    }

    /** Whether the screen point ([x], [y]) is inside [v]. */
    fun contains(v: View, x: Float, y: Float): Boolean {
        v.getLocationOnScreen(at)
        return x >= at[0] && x < at[0] + v.width && y >= at[1] && y < at[1] + v.height
    }
}

/**
 * The email's error to accessibility services (field/mod.rs `name_box`, field/error.rs): its
 * error text, the field marked invalid.
 */
private class ErrorDelegate(private val form: FieldsForm) : View.AccessibilityDelegate() {
    override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(host, info)
        val error = form.emailError
        info.isContentInvalid = error != null
        info.error = error
    }
}

/** Graphemes by ICU's character break iterator, the platform's (spec §4.6). Twin only. */
private class IcuGraphemes : GraphemeCounter {
    private val breaks = BreakIterator.getCharacterInstance()

    override fun count(s: CharSequence): Int {
        breaks.setText(s)
        var n = 0
        breaks.first()
        while (breaks.next() != BreakIterator.DONE) n++
        return n
    }
}
