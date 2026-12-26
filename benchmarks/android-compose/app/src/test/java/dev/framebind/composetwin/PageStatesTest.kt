package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which page's saved state a move drops: a popped page's, so it opens fresh next time. */
class PageStatesTest {
    @Test
    fun goingBackFromListDropsTheListsState() {
        assertEquals(Screen.LIST, PageStates.droppedOnMove(Screen.LIST, Screen.HOME))
    }

    @Test
    fun openingListKeepsHomesState() {
        assertNull(PageStates.droppedOnMove(Screen.HOME, Screen.LIST))
    }

    @Test
    fun goingBackFromTheTextPageDropsItsState() {
        assertEquals(Screen.TEXT, PageStates.droppedOnMove(Screen.TEXT, Screen.TRANSITION))
    }

    @Test
    fun openingTheTextPageKeepsTheFeedsState() {
        assertNull(PageStates.droppedOnMove(Screen.TRANSITION, Screen.TEXT))
    }

    @Test
    fun backPopsOnlyPushedPages() {
        assertEquals(Screen.HOME, Screen.LIST.parent)
        assertEquals(Screen.TRANSITION, Screen.TEXT.parent)
        for (root in listOf(
            Screen.HOME,
            Screen.FEED,
            Screen.SHEETS,
            Screen.SHEETS_ISLAND,
            Screen.TRANSITION,
            Screen.LIVE_UPDATE,
            Screen.CONTROLS,
        )) {
            assertNull(root.parent)
        }
    }

    @Test
    fun noMoveDropsNothing() {
        assertNull(PageStates.droppedOnMove(Screen.HOME, Screen.HOME))
        assertNull(PageStates.droppedOnMove(Screen.LIST, Screen.LIST))
    }
}
