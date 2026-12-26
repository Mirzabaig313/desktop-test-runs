package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The island dialog's sequencing: enter, latch, fade in, settled, fade out, shrink, gone, and the
 * turn from every phase. Plain values, no coroutines and no clock: each test sends the events
 * that the animations raise.
 */
class IslandSequenceTest {
    private val seq = IslandSequence()

    /** An enter that has latched and finished: the dialog is settled. */
    private fun settle() {
        seq.open()
        seq.onContentShowing()
        seq.onContentFullyIn()
        seq.onSpringSettled()
    }

    @Test
    fun aNewSequenceIsGone() {
        assertEquals(IslandPhase.GONE, seq.phase)
        assertFalse(seq.visible)
    }

    @Test
    fun openStartsTheEnterTowardsOne() {
        seq.open()
        assertEquals(IslandPhase.ENTERING, seq.phase)
        assertEquals(1f, seq.springTarget, 0f)
        assertTrue(seq.visible)
    }

    @Test
    fun theActionsStartDisabledAndShielded() {
        seq.open()
        assertFalse(seq.actionsEnabled)
        assertTrue(seq.shieldUp)
    }

    @Test
    fun theContentShowingLatchesTheActions() {
        seq.open()
        seq.onContentShowing()
        assertTrue(seq.actionsEnabled)
    }

    @Test
    fun theLatchLiftsTheShieldOnlyWhileEntering() {
        seq.open()
        seq.onContentShowing()
        assertFalse(seq.shieldUp)
    }

    @Test
    fun settleNeedsTheSpringAndTheContent() {
        seq.open()
        seq.onContentShowing()
        seq.onSpringSettled()
        assertEquals(IslandPhase.ENTERING, seq.phase)
        seq.onContentFullyIn()
        assertEquals(IslandPhase.SETTLED, seq.phase)
    }

    @Test
    fun settleNeedsTheSpringToo() {
        seq.open()
        seq.onContentShowing()
        seq.onContentFullyIn()
        assertEquals(IslandPhase.ENTERING, seq.phase)
    }

    @Test
    fun aSettledDialogDrawsItself() {
        settle()
        assertTrue(seq.settled)
    }

    @Test
    fun aDialogThatIsEnteringIsNotSettled() {
        seq.open()
        assertFalse(seq.settled)
    }

    @Test
    fun closeFromSettledFadesTheContentOut() {
        settle()
        seq.close(contentLevel = 1f)
        assertEquals(IslandPhase.CLOSING_FADE, seq.phase)
        assertFalse(seq.settled)
    }

    @Test
    fun springTargetStaysOneInTheFade() {
        settle()
        seq.close(contentLevel = 1f)
        assertEquals(1f, seq.springTarget, 0f)
    }

    @Test
    fun theActionsStayEnabledDuringTheFadeOut() {
        settle()
        seq.close(contentLevel = 1f)
        assertTrue(seq.actionsEnabled)
    }

    @Test
    fun aClickDoesNothingWhileTheDialogLeaves() {
        settle()
        assertTrue(seq.actionsAcceptClicks)
        seq.close(contentLevel = 1f)
        assertFalse(seq.actionsAcceptClicks)
    }

    @Test
    fun theShieldGoesUpWhileTheDialogLeaves() {
        settle()
        assertFalse(seq.shieldUp)
        seq.close(contentLevel = 1f)
        assertTrue(seq.shieldUp)
    }

    @Test
    fun theFadeEndingShrinksTheShapeTowardsZero() {
        settle()
        seq.close(contentLevel = 1f)
        seq.onContentFadedOut()
        assertEquals(IslandPhase.SHRINKING, seq.phase)
        assertEquals(0f, seq.springTarget, 0f)
    }

    @Test
    fun theLatchClearsOnlyAfterTheFade() {
        settle()
        seq.close(contentLevel = 1f)
        assertTrue(seq.actionsEnabled)
        seq.onContentFadedOut()
        assertFalse(seq.actionsEnabled)
    }

    @Test
    fun theShapeReachingThePillEndsTheExit() {
        settle()
        seq.close(contentLevel = 1f)
        seq.onContentFadedOut()
        seq.onShapeAtPill()
        assertEquals(IslandPhase.GONE, seq.phase)
        assertFalse(seq.visible)
    }

    @Test
    fun enterCloseHoldsTheSpringAtOne() {
        seq.open()
        seq.onContentShowing()
        seq.close(contentLevel = 0.5f)
        assertEquals(IslandPhase.CLOSING_FADE, seq.phase)
        assertEquals(1f, seq.springTarget, 0f)
    }

    @Test
    fun theFadeEndsWithoutWaitingForTheSpring() {
        seq.open()
        seq.onContentShowing()
        seq.close(contentLevel = 0.5f)
        // The spring never reports settled: the fade alone moves the target to 0.
        seq.onContentFadedOut()
        assertEquals(IslandPhase.SHRINKING, seq.phase)
        assertEquals(0f, seq.springTarget, 0f)
    }

    @Test
    fun closeBeforeTheContentShowsShrinksAtOnce() {
        seq.open()
        seq.close(contentLevel = 0f)
        assertEquals(IslandPhase.SHRINKING, seq.phase)
        assertEquals(0f, seq.springTarget, 0f)
    }

    @Test
    fun earlyCloseKeepsTheActionsOff() {
        seq.open()
        seq.close(contentLevel = 0f)
        assertFalse(seq.actionsEnabled)
        assertTrue(seq.shieldUp)
    }

    @Test
    fun closeWhenGoneDoesNothing() {
        seq.close(contentLevel = 0f)
        assertEquals(IslandPhase.GONE, seq.phase)
    }

    @Test
    fun aSecondCloseChangesNothing() {
        settle()
        seq.close(contentLevel = 1f)
        seq.close(contentLevel = 0.4f)
        assertEquals(IslandPhase.CLOSING_FADE, seq.phase)
        assertEquals(1f, seq.springTarget, 0f)
    }

    @Test
    fun openWhileShrinkingTurnsTheSpringBack() {
        seq.open()
        seq.close(contentLevel = 0f)
        seq.open()
        assertEquals(IslandPhase.ENTERING, seq.phase)
        assertEquals(1f, seq.springTarget, 0f)
    }

    @Test
    fun openWhileShrinkingKeepsTheActionsOff() {
        settle()
        seq.close(contentLevel = 1f)
        seq.onContentFadedOut()
        seq.open()
        assertFalse(seq.actionsEnabled)
    }

    @Test
    fun openInTheFadeFadesContentBackIn() {
        settle()
        seq.close(contentLevel = 0.6f)
        seq.open()
        assertEquals(IslandPhase.ENTERING, seq.phase)
        assertEquals(1f, seq.contentTarget, 0f)
    }

    @Test
    fun openDuringTheFadeOutKeepsTheLatch() {
        settle()
        seq.close(contentLevel = 0.6f)
        seq.open()
        assertTrue(seq.actionsEnabled)
        assertFalse(seq.shieldUp)
    }

    @Test
    fun aTurnedRoundEnterSettlesAgain() {
        settle()
        seq.close(contentLevel = 0.6f)
        seq.open()
        seq.onContentFullyIn()
        seq.onSpringSettled()
        assertEquals(IslandPhase.SETTLED, seq.phase)
    }

    @Test
    fun openWhileEnteringChangesNothing() {
        seq.open()
        seq.onContentShowing()
        seq.open()
        assertEquals(IslandPhase.ENTERING, seq.phase)
        assertTrue(seq.actionsEnabled)
    }

    @Test
    fun openWhileSettledChangesNothing() {
        settle()
        seq.open()
        assertEquals(IslandPhase.SETTLED, seq.phase)
    }

    @Test
    fun theContentTargetFollowsTheDirection() {
        seq.open()
        assertEquals(0f, seq.contentTarget, 0f)
        seq.onContentShowing()
        assertEquals(1f, seq.contentTarget, 0f)
        seq.close(contentLevel = 0.5f)
        assertEquals(0f, seq.contentTarget, 0f)
    }

    @Test
    fun eventsOutOfOrderAreIgnored() {
        seq.onContentShowing()
        seq.onSpringSettled()
        seq.onContentFadedOut()
        seq.onShapeAtPill()
        assertEquals(IslandPhase.GONE, seq.phase)
        assertFalse(seq.actionsEnabled)
    }

    @Test
    fun pillEventIsIgnoredWhileEntering() {
        seq.open()
        seq.onShapeAtPill()
        assertEquals(IslandPhase.ENTERING, seq.phase)
    }

    @Test
    fun aGoneSequenceOpensAgainFromScratch() {
        settle()
        seq.close(contentLevel = 1f)
        seq.onContentFadedOut()
        seq.onShapeAtPill()
        seq.open()
        assertEquals(IslandPhase.ENTERING, seq.phase)
        assertFalse(seq.actionsEnabled)
        assertFalse(seq.settled)
    }
}
