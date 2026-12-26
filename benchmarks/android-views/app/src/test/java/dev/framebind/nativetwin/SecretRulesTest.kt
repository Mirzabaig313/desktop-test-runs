package dev.framebind.nativetwin

import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The secret fields' rules: what may leave a field (crates/framebind-widgets/src/field/
 * input.rs `menu`), the sensitive clip's clear (android/host Clipboard.kt) and when a shown
 * secret masks again (field/eye.rs `mask_when_unused`).
 */
class SecretRulesTest {
    private val ids = PlatformIds

    @Test
    fun platform_ids_are_the_platforms() {
        // android.jar's constants are compile-time values, inlined here: no stub runs.
        assertEquals(android.R.id.copy, ids.MENU_COPY)
        assertEquals(android.R.id.cut, ids.MENU_CUT)
        assertEquals(android.R.id.shareText, ids.MENU_SHARE)
        assertEquals(AccessibilityNodeInfo.ACTION_COPY, ids.A11Y_COPY)
        assertEquals(AccessibilityNodeInfo.ACTION_CUT, ids.A11Y_CUT)
        assertEquals(View.VISIBLE, ids.VISIBLE)
    }

    @Test
    fun plain_fields_leave_every_exit_to_the_platform() {
        for (f in listOf(Field.NAME, Field.EMAIL, Field.NOTE, Field.NICKNAME)) {
            for (id in listOf(ids.MENU_COPY, ids.MENU_CUT, ids.MENU_SHARE)) {
                assertEquals(f.name, MenuDecision.PLATFORM, TextGate.onMenuItem(id, f, false))
            }
            assertEquals(emptyList<Int>(), TextGate.menuItemsToRemove(f, revealed = false))
            assertFalse(TextGate.refusesAccessibility(ids.A11Y_COPY, f, revealed = false))
            assertFalse(TextGate.refusesAccessibility(ids.A11Y_CUT, f, revealed = false))
            assertFalse(TextGate.consumeLongPress(f, hasSelection = true))
            assertFalse(TextGate.consumeMouseMove(f, isMouseMove = true, hasSelection = true))
        }
    }

    @Test
    fun a_masked_password_lets_nothing_out() {
        val p = Field.PASSWORD
        for (id in listOf(ids.MENU_COPY, ids.MENU_CUT, ids.MENU_SHARE)) {
            assertEquals(MenuDecision.REFUSE, TextGate.onMenuItem(id, p, revealed = false))
        }
        assertEquals(
            listOf(ids.MENU_COPY, ids.MENU_CUT, ids.MENU_SHARE),
            TextGate.menuItemsToRemove(p, revealed = false),
        )
        assertTrue(TextGate.refusesAccessibility(ids.A11Y_COPY, p, revealed = false))
        assertTrue(TextGate.refusesAccessibility(ids.A11Y_CUT, p, revealed = false))
    }

    @Test
    fun a_shown_password_copies_only_as_a_sensitive_clip() {
        val p = Field.PASSWORD
        assertEquals(MenuDecision.SENSITIVE_COPY, TextGate.onMenuItem(ids.MENU_COPY, p, true))
        assertEquals(MenuDecision.REFUSE, TextGate.onMenuItem(ids.MENU_CUT, p, true))
        assertEquals(MenuDecision.REFUSE, TextGate.onMenuItem(ids.MENU_SHARE, p, true))
        assertEquals(listOf(ids.MENU_CUT, ids.MENU_SHARE), TextGate.menuItemsToRemove(p, true))
        // The accessibility copy reaches the menu item, which makes the sensitive clip.
        assertFalse(TextGate.refusesAccessibility(ids.A11Y_COPY, p, revealed = true))
        assertTrue(TextGate.refusesAccessibility(ids.A11Y_CUT, p, revealed = true))
    }

    @Test
    fun the_code_never_lets_anything_out() {
        val c = Field.CODE
        for (shown in listOf(false, true)) {
            for (id in listOf(ids.MENU_COPY, ids.MENU_CUT, ids.MENU_SHARE)) {
                assertEquals(MenuDecision.REFUSE, TextGate.onMenuItem(id, c, shown))
            }
            assertEquals(
                listOf(ids.MENU_COPY, ids.MENU_CUT, ids.MENU_SHARE),
                TextGate.menuItemsToRemove(c, shown),
            )
            assertTrue(TextGate.refusesAccessibility(ids.A11Y_COPY, c, shown))
            assertTrue(TextGate.refusesAccessibility(ids.A11Y_CUT, c, shown))
        }
    }

    @Test
    fun other_menu_items_and_actions_are_the_platforms() {
        val paste = android.R.id.paste
        assertEquals(MenuDecision.PLATFORM, TextGate.onMenuItem(paste, Field.CODE, true))
        val click = AccessibilityNodeInfo.ACTION_CLICK
        assertFalse(TextGate.refusesAccessibility(click, Field.CODE, revealed = true))
    }

    @Test
    fun a_secret_selection_is_never_dragged() {
        // Editor starts a drag from a long press inside the selection, or a mouse move.
        for (f in listOf(Field.PASSWORD, Field.CODE)) {
            assertTrue(TextGate.consumeLongPress(f, hasSelection = true))
            // No selection: the platform's word select.
            assertFalse(TextGate.consumeLongPress(f, hasSelection = false))
            assertTrue(TextGate.consumeMouseMove(f, isMouseMove = true, hasSelection = true))
            assertFalse(TextGate.consumeMouseMove(f, isMouseMove = false, hasSelection = true))
            assertFalse(TextGate.consumeMouseMove(f, isMouseMove = true, hasSelection = false))
        }
    }

    @Test
    fun a_sensitive_clip_is_cleared_after_60_s_if_it_is_still_ours() {
        val clip = SensitiveClip()
        clip.copied(stamp = 500L, nowMs = 1_000L)
        assertEquals(61_000L, clip.dueAtMs)
        assertFalse("not due", clip.shouldClear(currentStamp = 500L, nowMs = 60_999L))
        assertTrue(clip.shouldClear(currentStamp = 500L, nowMs = 61_000L))
        // Forgotten once cleared.
        assertFalse(clip.shouldClear(currentStamp = 500L, nowMs = 70_000L))
    }

    @Test
    fun a_clip_copied_since_stays() {
        val clip = SensitiveClip()
        clip.copied(stamp = 500L, nowMs = 0L)
        assertFalse(clip.shouldClear(currentStamp = 900L, nowMs = 60_000L))
        // Forgotten: the user's own clip is never cleared later.
        assertFalse(clip.shouldClear(currentStamp = 500L, nowMs = 90_000L))
    }

    @Test
    fun an_unreadable_clipboard_keeps_the_clip_for_a_later_check() {
        val clip = SensitiveClip()
        clip.copied(stamp = 500L, nowMs = 0L)
        assertFalse(clip.shouldClear(currentStamp = null, nowMs = 60_000L))
        assertTrue(clip.shouldClear(currentStamp = 500L, nowMs = 75_000L))
    }

    @Test
    fun a_copy_with_no_stamp_records_nothing() {
        val clip = SensitiveClip()
        clip.copied(stamp = 0L, nowMs = 0L)
        assertEquals(null, clip.dueAtMs)
        assertFalse(clip.shouldClear(currentStamp = 0L, nowMs = 60_000L))
    }

    @Test
    fun a_shown_secret_masks_on_focus_loss_a_press_outside_or_the_window_hidden() {
        assertTrue(MaskRule.masks(MaskRule.focus(hasFocus = false)))
        assertFalse(MaskRule.masks(MaskRule.focus(hasFocus = true)))
        assertTrue(MaskRule.masks(MaskRule.press(inside = false)))
        assertFalse(MaskRule.masks(MaskRule.press(inside = true)))
        assertFalse(MaskRule.masks(MaskRule.window(View.VISIBLE)))
        assertTrue(MaskRule.masks(MaskRule.window(View.INVISIBLE)))
        assertTrue(MaskRule.masks(MaskRule.window(View.GONE)))
    }

    @Test
    fun reveal_applies_the_mask_rule() {
        val r = Reveal(Field.PASSWORD)
        r.toggle()
        assertFalse(r.on(MaskTrigger.PRESS_INSIDE))
        assertTrue(r.shown)
        assertTrue(r.on(MaskTrigger.PRESS_OUTSIDE))
        assertFalse(r.shown)
        r.toggle()
        assertTrue(r.on(MaskTrigger.WINDOW_HIDDEN))
        r.toggle()
        assertTrue(r.on(MaskTrigger.FOCUS_LOST))
    }
}
