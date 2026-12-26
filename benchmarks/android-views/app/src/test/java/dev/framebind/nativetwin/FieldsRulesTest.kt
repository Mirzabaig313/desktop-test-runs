package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The Fields page's state rules (crates/framebind-gallery/src/fields.rs and the field widget). */
class FieldsRulesTest {
    @Test
    fun continue_is_enabled_only_while_email_and_password_hold_text() {
        assertFalse(FieldsForm.continueEnabled(emailEmpty = true, passwordEmpty = true))
        assertFalse(FieldsForm.continueEnabled(emailEmpty = false, passwordEmpty = true))
        assertFalse(FieldsForm.continueEnabled(emailEmpty = true, passwordEmpty = false))
        assertTrue(FieldsForm.continueEnabled(emailEmpty = false, passwordEmpty = false))
    }

    @Test
    fun continue_without_an_at_sign_shows_the_error_and_focuses_the_email() {
        val form = FieldsForm()
        assertNull(form.emailError)
        assertEquals(ContinueOutcome.FOCUS_EMAIL, form.onContinue("ana"))
        assertEquals("Enter an email address", form.emailError)
        // The same message again: still shown, nothing else changes.
        assertEquals(ContinueOutcome.FOCUS_EMAIL, form.onContinue("ana.example.com"))
        assertEquals(FieldsText.EMAIL_ERROR, form.emailError)
    }

    @Test
    fun continue_with_an_at_sign_clears_the_error_and_gives_up_the_focus() {
        val form = FieldsForm()
        form.onContinue("ana")
        assertEquals(ContinueOutcome.GIVE_UP_FOCUS, form.onContinue("ana@example.com"))
        assertNull(form.emailError)
        // A bare "@" passes, as the gallery's `contains('@')`.
        assertEquals(ContinueOutcome.GIVE_UP_FOCUS, form.onContinue("@"))
    }

    @Test
    fun reveal_starts_masked_and_toggles_the_eye_text_not_its_name() {
        val r = Reveal(Field.PASSWORD)
        assertFalse(r.shown)
        assertEquals("Show", r.eyeText)
        assertEquals("Show password", r.label)
        assertTrue(r.toggle())
        assertTrue(r.shown)
        assertEquals("Hide", r.eyeText)
        // One name in both states: the toggle state tells whether the secret shows.
        assertEquals("Show password", r.label)
        assertFalse(r.toggle())
        assertEquals("Show", r.eyeText)
    }

    @Test
    fun the_code_eye_is_named_show_code() {
        assertEquals("Show code", Reveal(Field.CODE).label)
        assertEquals("Show password", Reveal(Field.PASSWORD).label)
    }

    @Test(expected = IllegalArgumentException::class)
    fun a_field_that_is_not_secret_has_no_eye() {
        Reveal(Field.EMAIL)
    }

    @Test
    fun a_shown_secret_masks_again_when_not_in_use() {
        val r = Reveal(Field.PASSWORD)
        assertFalse("nothing to mask", r.mask())
        r.toggle()
        assertTrue("masked", r.mask())
        assertFalse(r.shown)
        assertEquals("Show", r.eyeText)
        assertFalse("already masked", r.mask())
    }

    @Test
    fun enter_chain_is_next_next_done() {
        assertEquals(EnterAction.NEXT, Field.NAME.action)
        assertEquals(EnterAction.NEXT, Field.EMAIL.action)
        assertEquals(EnterAction.DONE, Field.PASSWORD.action)
        assertEquals(Field.EMAIL, EnterChain.next(Field.NAME))
        assertEquals(Field.PASSWORD, EnterChain.next(Field.EMAIL))
        assertNull(EnterChain.next(Field.PASSWORD))
        // The other fields have no action of their own (the gallery's `EnterAction::Default`).
        for (f in listOf(Field.NOTE, Field.CODE, Field.NICKNAME)) {
            assertEquals(f.name, EnterAction.DEFAULT, f.action)
            assertNull(f.name, EnterChain.next(f))
        }
    }

    private val next = EditorConfig.ACTION_NEXT
    private val done = EditorConfig.ACTION_DONE
    private val unspecified = EditorConfig.ACTION_UNSPECIFIED

    @Test
    fun enter_runs_the_action_once_per_press() {
        // A hardware or injected Enter reaches the listener on its down and its up, with the
        // field's own action id (TextView `getActionIdForEnterEvent`). The down is only taken:
        // TextView hands the up to the same listener only when it took the down, and run on
        // the down, Next would move the focus first, so the up would reach the next field,
        // whose TextView moves the focus on again (two fields for one Enter).
        val n = Field.NAME
        assertEquals(EnterOutcome.CONSUME, EnterChain.decide(n, EnterSource.ENTER_DOWN, next))
        assertEquals(EnterOutcome.RUN, EnterChain.decide(n, EnterSource.ENTER_UP, next))
        // The keyboard's action button arrives once, with no key event.
        val p = Field.PASSWORD
        assertEquals(EnterOutcome.RUN, EnterChain.decide(p, EnterSource.IME_ACTION, done))
        // Another key is the platform's.
        assertEquals(EnterOutcome.PASS, EnterChain.decide(n, EnterSource.OTHER_KEY, next))
    }

    @Test
    fun only_the_fields_own_action_runs() {
        // Next runs Next, Done runs Done. Any other action (Previous, which the platform adds
        // as a flag, or Done on a Next field) runs nothing and is taken, so TextView does not
        // move the focus by itself: the gallery's host ignores Previous too.
        val previous = 7
        val n = Field.NAME
        assertEquals(EnterOutcome.CONSUME, EnterChain.decide(n, EnterSource.IME_ACTION, previous))
        assertEquals(EnterOutcome.CONSUME, EnterChain.decide(n, EnterSource.IME_ACTION, done))
        val p = Field.PASSWORD
        assertEquals(EnterOutcome.CONSUME, EnterChain.decide(p, EnterSource.IME_ACTION, next))
        assertEquals(EnterOutcome.CONSUME, EnterChain.decide(p, EnterSource.ENTER_UP, previous))
    }

    @Test
    fun enter_does_nothing_on_a_field_without_an_action() {
        // The gallery's core runs no handler and takes the key: no focus moves.
        for (s in listOf(EnterSource.ENTER_DOWN, EnterSource.ENTER_UP, EnterSource.IME_ACTION)) {
            for (id in listOf(unspecified, next, done)) {
                assertEquals(EnterOutcome.CONSUME, EnterChain.decide(Field.CODE, s, id))
                assertEquals(EnterOutcome.CONSUME, EnterChain.decide(Field.NICKNAME, s, id))
            }
        }
    }

    @Test
    fun enter_in_the_note_types_a_newline() {
        for (s in EnterSource.entries) {
            assertEquals(EnterOutcome.PASS, EnterChain.decide(Field.NOTE, s, 0))
        }
    }

    @Test
    fun key_events_map_to_their_source() {
        val k = PlatformIds
        assertEquals(android.view.KeyEvent.KEYCODE_ENTER, k.KEYCODE_ENTER)
        assertEquals(android.view.KeyEvent.KEYCODE_NUMPAD_ENTER, k.KEYCODE_NUMPAD_ENTER)
        assertEquals(android.view.KeyEvent.ACTION_DOWN, k.KEY_DOWN)
        assertEquals(android.view.KeyEvent.KEYCODE_TAB, 61)
        assertEquals(EnterSource.IME_ACTION, enterSource(hasEvent = false, 0, 0))
        for (code in listOf(k.KEYCODE_ENTER, k.KEYCODE_NUMPAD_ENTER)) {
            assertEquals(EnterSource.ENTER_DOWN, enterSource(true, code, k.KEY_DOWN))
            assertEquals(EnterSource.ENTER_UP, enterSource(true, code, k.KEY_UP))
        }
        assertEquals(EnterSource.OTHER_KEY, enterSource(true, 61, k.KEY_DOWN))
        assertEquals(EnterSource.OTHER_KEY, enterSource(true, 61, k.KEY_UP))
    }

    @Test
    fun nickname_switch_reads_disable_then_enable() {
        val s = NicknameSwitch()
        assertTrue(s.on)
        assertEquals("Disable", s.label)
        s.toggle()
        assertFalse(s.on)
        assertEquals("Enable", s.label)
        s.toggle()
        assertTrue(s.on)
        assertEquals("Disable", s.label)
    }

    @Test
    fun disabled_controls_are_drawn_at_38_percent() {
        assertEquals(1f, FieldsText.opacity(enabled = true), 0f)
        assertEquals(0.38f, FieldsText.opacity(enabled = false), 0f)
    }

    @Test
    fun only_secret_fields_are_secret() {
        val secret = Field.entries.filter { it.kind == FieldKind.SECRET }
        assertEquals(listOf(Field.PASSWORD, Field.CODE), secret)
        assertFalse(Field.CODE.allowCopy)
        assertTrue(Field.entries.filter { it != Field.CODE }.all { it.allowCopy })
    }
}
