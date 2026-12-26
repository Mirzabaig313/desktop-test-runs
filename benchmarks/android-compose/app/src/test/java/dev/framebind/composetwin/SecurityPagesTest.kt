package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The `open` extra of the two pages the part S comparison adds, and the overlay page's fixed
 * texts. `StartScreen` keeps its own values.
 */
class SecurityPagesTest {
    @Test
    fun openClipboardShowsTheClipboardPage() {
        assertEquals(Screen.CLIPBOARD, SecurityStart.fromExtra("clipboard"))
    }

    @Test
    fun openOverlayShowsTheOverlayPage() {
        assertEquals(Screen.OVERLAY, SecurityStart.fromExtra("overlay"))
    }

    @Test
    fun otherValuesAreNotTheirs() {
        assertNull(SecurityStart.fromExtra(null))
        assertNull(SecurityStart.fromExtra("Clipboard"))
        assertNull(SecurityStart.fromExtra("Overlay"))
        assertNull(SecurityStart.fromExtra(" overlay"))
        assertNull(SecurityStart.fromExtra("feed"))
        assertNull(SecurityStart.fromExtra("controls"))
        assertNull(SecurityStart.fromExtra(""))
    }

    @Test
    fun theStartFallsThroughToTheOlderPages() {
        assertEquals(Screen.CLIPBOARD, SecurityStart.resolve("clipboard"))
        assertEquals(Screen.OVERLAY, SecurityStart.resolve("overlay"))
        assertEquals(Screen.FEED, SecurityStart.resolve("feed"))
        assertEquals(Screen.LIVE_UPDATE, SecurityStart.resolve("live-update"))
        assertEquals(Screen.CONTROLS, SecurityStart.resolve("controls"))
        assertEquals(Screen.HOME, SecurityStart.resolve(null))
        assertEquals(Screen.HOME, SecurityStart.resolve("list"))
    }

    @Test
    fun bothPagesAreRootsThatBackLeaves() {
        assertNull(Screen.CLIPBOARD.parent)
        assertNull(Screen.OVERLAY.parent)
    }

    @Test
    fun theTapCounterIsFixedText() {
        assertEquals("Taps: 0", OverlayModel.counterLine(0))
        assertEquals("Taps: 3", OverlayModel.counterLine(3))
        assertEquals("Protected button", OverlayModel.BUTTON_LABEL)
    }

    @Test
    fun aTapAddsOneAndANegativeCountReadsZero() {
        assertEquals(1, OverlayModel.afterTap(0))
        assertEquals(8, OverlayModel.afterTap(7))
        assertEquals("Taps: 0", OverlayModel.counterLine(-5))
    }
}
