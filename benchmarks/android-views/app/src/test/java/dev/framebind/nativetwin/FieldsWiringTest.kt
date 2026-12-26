package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Fields page's view hooks call their rules. The rules themselves are tested in
 * [SecretRulesTest] and [FieldsRulesTest]; the hooks are platform overrides and listeners a
 * JVM test cannot drive, so this test reads the twin's own Kotlin (squeezed as
 * [RepoSource.squeeze]: no comments, no white space) and checks each hook's body holds its
 * rule's call, one call a test. It checks the source only: that the platform calls each hook,
 * and what the phone then does, is checked on the phone.
 */
class FieldsWiringTest {
    private val box by lazy { RepoSource.code("$MAIN/FieldBox.kt") }
    private val page by lazy { RepoSource.code("$MAIN/pages/FieldsPage.kt") }
    private val activity by lazy { RepoSource.code("$MAIN/MainActivity.kt") }

    /**
     * The hook in [code] that starts at [start]: from there to the end of the first braced
     * block after it, string literals skipped. Fails when [start] is not in [code].
     */
    private fun hook(code: String, start: String): String {
        val from = code.indexOf(RepoSource.squeeze(start))
        assertTrue("hook not found: $start", from >= 0)
        var i = code.indexOf('{', from)
        assertTrue("no body after: $start", i >= 0)
        var depth = 0
        while (i < code.length) {
            when (code[i]) {
                '"' -> i = code.indexOf('"', i + 1).coerceAtLeast(i)
                '{' -> depth++
                '}' -> if (--depth == 0) return code.substring(from, i + 1)
            }
            i++
        }
        error("unclosed body after: $start")
    }

    /** The hook of [code] starting at [start] calls [call] (squeezed the same way). */
    private fun calls(code: String, start: String, call: String) {
        val body = hook(code, start)
        val c = RepoSource.squeeze(call)
        assertTrue("$start does not call $c: $body", body.contains(c))
    }

    /** The settings `FieldBoxes.edit` gives a secret field only. */
    private fun secretSettings(call: String) {
        val edit = hook(box, "fun edit(field: Field): FieldEditText")
        calls(edit, "if (field.kind == FieldKind.SECRET)", call)
    }

    @Test
    fun hook_ends_at_its_own_closing_brace() {
        val code = RepoSource.squeeze("x f(){ a{ \"}\" } b } g(){c}")
        assertEquals("f(){a{\"}\"}b}", hook(code, "f()"))
    }

    @Test
    fun toolbars_remove_the_ids_text_gate_returns() {
        calls(
            box,
            "override fun onPrepareActionMode(",
            "for (id in TextGate.menuItemsToRemove(field, revealed)) menu.removeItem(id)",
        )
    }

    @Test
    fun both_toolbars_use_the_menu_rule() {
        calls(box, "init {", "customSelectionActionModeCallback = menuRule")
        calls(box, "init {", "customInsertionActionModeCallback = menuRule")
    }

    @Test
    fun menu_items_ask_text_gate() {
        calls(box, ITEM, "when (TextGate.onMenuItem(id, field, revealed))")
    }

    @Test
    fun a_refused_menu_item_does_nothing() {
        calls(box, ITEM, "MenuDecision.REFUSE -> false")
    }

    @Test
    fun a_shown_password_copies_as_a_sensitive_clip() {
        calls(box, ITEM, "MenuDecision.SENSITIVE_COPY -> copySelectionAsSensitive()")
        calls(box, "private fun copySelectionAsSensitive(", "SensitiveClipboard.copy(")
    }

    @Test
    fun sensitive_clip_is_marked_sensitive() {
        calls(box, COPY, "putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)")
    }

    @Test
    fun sensitive_clip_records_the_system_stamp() {
        calls(box, COPY, "clip.copied(manager.primaryClipDescription?.timestamp")
    }

    @Test
    fun sensitive_clip_restarts_its_timer() {
        calls(box, COPY, "handler.removeCallbacks(check)")
    }

    @Test
    fun sensitive_clip_posts_its_clear() {
        calls(box, COPY, "handler.postDelayed(check, SensitiveClip.CLEAR_AFTER_MS)")
    }

    @Test
    fun sensitive_clip_clears_only_when_due_and_still_ours() {
        calls(
            box,
            "fun clearIfDue(",
            "if (clip.shouldClear(stamp, SystemClock.elapsedRealtime()))" +
                "manager.clearPrimaryClip()",
        )
    }

    @Test
    fun activity_clears_a_due_sensitive_clip_on_resume() {
        val clear = "SensitiveClipboard.clearIfDue(applicationContext)"
        calls(activity, "override fun onResume(", clear)
    }

    @Test
    fun activity_clears_a_due_sensitive_clip_on_window_focus() {
        calls(
            activity,
            "override fun onWindowFocusChanged(",
            "if (hasFocus) SensitiveClipboard.clearIfDue(applicationContext)",
        )
    }

    @Test
    fun accessibility_copy_and_cut_ask_text_gate() {
        calls(
            box,
            "override fun performAccessibilityAction(",
            "if (TextGate.refusesAccessibility(action, field, revealed)) return false",
        )
    }

    @Test
    fun long_press_asks_text_gate() {
        calls(box, "setOnLongClickListener", "TextGate.consumeLongPress(field, hasSelection())")
    }

    @Test
    fun mouse_move_asks_text_gate() {
        calls(
            box,
            TOUCH,
            "if (TextGate.consumeMouseMove(field, mouseMove, hasSelection())) return true",
        )
    }

    @Test
    fun mouse_move_is_a_mouse_source_move() {
        calls(
            box,
            TOUCH,
            "val mouseMove = event.isFromSource(InputDevice.SOURCE_MOUSE) &&" +
                "event.actionMasked == MotionEvent.ACTION_MOVE",
        )
    }

    @Test
    fun secret_is_not_saved() {
        secretSettings("et.isSaveEnabled = false")
    }

    @Test
    fun secret_is_not_offered_to_autofill() {
        secretSettings("et.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO")
    }

    // Autofill, off in the whole app as in the gallery (its host gives autofill an empty
    // structure). From API 34 a field that is not important for autofill can still start a
    // fill request (`View.isAutofillable`), so the type is the gate that holds; the root line
    // keeps the app's structure empty as well.
    @Test
    fun fields_have_no_autofill_type() {
        calls(
            box,
            "class FieldEditText(",
            "override fun getAutofillType(): Int = View.AUTOFILL_TYPE_NONE",
        )
    }

    @Test
    fun activity_root_offers_nothing_to_autofill() {
        calls(
            activity,
            "override fun onCreate(",
            "root.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS",
        )
    }

    @Test
    fun secret_is_not_offered_to_content_capture() {
        secretSettings(
            "et.importantForContentCapture =" +
                "View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS",
        )
    }

    @Test
    fun secret_gets_no_smart_actions() {
        secretSettings("et.setTextClassifier(TextClassifier.NO_OP)")
    }

    @Test
    fun page_root_draws_no_focus_highlight() {
        calls(hook(page, "class PageRoot("), "init {", "defaultFocusHighlightEnabled = false")
    }

    @Test
    fun eye_draws_no_focus_highlight() {
        calls(box, "fun secret(et: FieldEditText", "eye.defaultFocusHighlightEnabled = false")
    }

    @Test
    fun continue_does_nothing_while_disabled() {
        calls(page, "private fun onContinue(", "if (!continueEnabled()) return")
    }

    @Test
    fun enter_listener_asks_enter_chain_with_enter_source() {
        calls(
            page,
            "et.setOnEditorActionListener",
            "EnterChain.decide(field, enterSource(event), actionId)",
        )
        val fromEvent = "fun enterSource(event: KeyEvent?): EnterSource =" +
            "enterSource(event != null, event?.keyCode ?: 0, event?.action ?: 0)"
        assertTrue(box.contains(RepoSource.squeeze(fromEvent)))
    }

    @Test
    fun masking_asks_mask_rule_and_reveal() {
        calls(page, "et.setOnFocusChangeListener", "maskOn(field, MaskRule.focus(has))")
        calls(page, "view.onPressDown =", "maskSecretsOutside(x, y)")
        calls(page, "private fun maskSecretsOutside(", "maskOn(field, MaskRule.press(")
        calls(page, "view.onWindowVisibility =", "maskOn(f, MaskRule.window(v))")
        calls(page, "private fun maskOn(", "if (reveals.getValue(field).on(trigger))")
        calls(page, "override fun dispatchTouchEvent(", "onPressDown(ev.rawX, ev.rawY)")
        calls(page, "override fun onWindowVisibilityChanged(", "onWindowVisibility(visibility)")
    }

    private companion object {
        const val MAIN = "benchmarks/android-views/app/src/main/java/dev/framebind/nativetwin"
        const val ITEM = "override fun onTextContextMenuItem("
        const val COPY = "fun copy(context: Context, text: CharSequence)"
        const val TOUCH = "override fun onTouchEvent("
    }
}
