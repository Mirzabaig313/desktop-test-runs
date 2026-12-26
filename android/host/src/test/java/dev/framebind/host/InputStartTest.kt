package dev.framebind.host

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** When a start (`REQUEST_START_INPUT`) or restart (`REQUEST_RESTART_INPUT`) shows the keyboard. */
class InputStartTest {
    @Test
    fun focusMovedToAFieldShowsAHiddenKeyboard() {
        assertTrue(InputStart.showsKeyboard(focusMoved = true, imeVisible = false))
    }

    @Test
    fun aRestartOnTheSameFieldLeavesAClosedKeyboardClosed() {
        assertFalse(InputStart.showsKeyboard(focusMoved = false, imeVisible = false))
    }

    @Test
    fun aShownKeyboardIsNotShownAgain() {
        assertFalse(InputStart.showsKeyboard(focusMoved = true, imeVisible = true))
        assertFalse(InputStart.showsKeyboard(focusMoved = false, imeVisible = true))
    }
}
