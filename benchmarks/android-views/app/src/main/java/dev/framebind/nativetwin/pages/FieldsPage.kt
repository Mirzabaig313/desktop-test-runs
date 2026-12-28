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

/** The gallery's Fields page. */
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
        password.addTextChangedListener(AfterChange { updateContinue() })
        card.addView(secret(Field.PASSWORD))
        continueButton = ui.button(FieldsText.CONTINUE, ButtonVariant.FILLED) { onContinue() }
        val row = ui.row()
        row.addView(continueButton)
        card.addView(row)
        return card
    }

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

    private fun maskOn(field: Field, trigger: MaskTrigger) {
        if (reveals.getValue(field).on(trigger)) showSecret(field)
    }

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
        edits[Field.PASSWORD]?.text?.clear()
        edits[Field.CODE]?.text?.clear()
    }

    private companion object {
        const val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
        const val WRAP = ViewGroup.LayoutParams.WRAP_CONTENT
    }
}

class PageRoot(context: Context) : LinearLayout(context) {
    var onPressDown: (Float, Float) -> Unit = { _, _ -> }
    var onWindowVisibility: (Int) -> Unit = {}
    private val at = IntArray(2)

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        importantForAutofill = IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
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

    fun contains(v: View, x: Float, y: Float): Boolean {
        v.getLocationOnScreen(at)
        return x >= at[0] && x < at[0] + v.width && y >= at[1] && y < at[1] + v.height
    }
}

private class ErrorDelegate(private val form: FieldsForm) : View.AccessibilityDelegate() {
    override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(host, info)
        val error = form.emailError
        info.isContentInvalid = error != null
        info.error = error
    }
}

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
