package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PushLookTest {
    @Test
    fun theDimAtFullCoverIsPointThree() {
        assertEquals(0.3f, PushLook.DIM, 0f)
    }

    @Test
    fun onlyPushedPagesPaintTheBackground() {
        assertTrue(PushLook.paintsBackground(Screen.LIST))
        assertTrue(PushLook.paintsBackground(Screen.TEXT))
        for (root in listOf(
            Screen.HOME,
            Screen.FEED,
            Screen.SHEETS,
            Screen.SHEETS_ISLAND,
            Screen.TRANSITION,
        )) {
            assertFalse(PushLook.paintsBackground(root))
        }
    }

    @Test
    fun onlyAPageWithAPushedPageOverItCanBeDimmed() {
        assertTrue(PushLook.canBeCovered(Screen.HOME))
        assertTrue(PushLook.canBeCovered(Screen.TRANSITION))
        for (page in listOf(
            Screen.LIST,
            Screen.TEXT,
            Screen.FEED,
            Screen.SHEETS,
            Screen.SHEETS_ISLAND,
        )) {
            assertFalse(PushLook.canBeCovered(page))
        }
    }

    @Test
    fun theDimFollowsTheCoverAndIsZeroUncovered() {
        assertEquals(0f, PushLook.dimAlpha(0f), 0f)
        assertEquals(77f / 255f, PushLook.dimAlpha(1f), 1e-6f)
        assertEquals(38f / 255f, PushLook.dimAlpha(0.5f), 1e-6f)
    }

    @Test
    fun theDimIsInTheGalleryEightBitSteps() {
        assertEquals(17f / 255f, PushLook.dimAlpha(0.2233f), 1e-6f)
        for (i in 0..100) {
            val steps = PushLook.dimAlpha(i / 100f) * 255f
            assertEquals(Math.round(steps).toFloat(), steps, 1e-3f)
        }
    }

    @Test
    fun aCoverOutsideZeroToOneIsClamped() {
        assertEquals(0f, PushLook.dimAlpha(-0.2f), 0f)
        assertEquals(77f / 255f, PushLook.dimAlpha(1.4f), 1e-6f)
    }

    @Test
    fun aCoverThatIsNotANumberDimsNothing() {
        assertEquals(0f, PushLook.dimAlpha(Float.NaN), 0f)
        assertEquals(0f, PushLook.dimAlpha(Float.NEGATIVE_INFINITY), 0f)
        assertEquals(0f, PushLook.dimAlpha(Float.POSITIVE_INFINITY), 0f)
    }

    @Test
    fun aPageShownAtRestIsUncoveredAndOneOutOfTheWayIsCovered() {
        assertEquals(0f, PushLook.coverOf(visible = true), 0f)
        assertEquals(1f, PushLook.coverOf(visible = false), 0f)
    }
}
