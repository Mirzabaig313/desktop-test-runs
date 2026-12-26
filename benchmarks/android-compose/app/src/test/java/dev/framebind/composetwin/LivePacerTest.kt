package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The pacing of one live update's shows: one in flight, the latest waiting. Plain values: each
 * test sends the event that the interval timer raises.
 */
class LivePacerTest {
    private val pacer = LivePacer<String>()

    @Test
    fun theFirstShowGoesAtOnce() {
        assertEquals("a", pacer.submit("a"))
        assertTrue(pacer.inFlight)
    }

    @Test
    fun aShowWhileOneIsInFlightWaits() {
        pacer.submit("a")
        assertNull(pacer.submit("b"))
        assertEquals("b", pacer.waiting)
    }

    @Test
    fun theLatestContentReplacesTheWaitingOne() {
        pacer.submit("a")
        pacer.submit("b")
        pacer.submit("c")
        assertEquals("c", pacer.waiting)
    }

    @Test
    fun theAnswerSendsOnlyTheLatest() {
        pacer.submit("a")
        for (c in listOf("b", "c", "d", "e")) pacer.submit(c)
        assertEquals("e", pacer.answered())
        assertNull(pacer.waiting)
    }

    @Test
    fun waitingShowStaysInFlightAfterItsPost() {
        pacer.submit("a")
        pacer.submit("b")
        pacer.answered()
        assertTrue(pacer.inFlight)
        assertNull(pacer.submit("c"))
        assertEquals("c", pacer.answered())
    }

    @Test
    fun anAnswerWithNothingWaitingFreesThePacer() {
        pacer.submit("a")
        assertNull(pacer.answered())
        assertFalse(pacer.inFlight)
        assertEquals("b", pacer.submit("b"))
    }

    @Test
    fun anAnswerWhileIdleSendsNothing() {
        assertNull(pacer.answered())
        assertFalse(pacer.inFlight)
    }

    @Test
    fun clearDropsTheWaitingContent() {
        pacer.submit("a")
        pacer.submit("b")
        pacer.clear()
        assertNull(pacer.waiting)
        assertNull(pacer.answered())
    }

    @Test
    fun clearedPacerPostsNextShowAtOnce() {
        pacer.submit("a")
        pacer.clear()
        assertFalse(pacer.inFlight)
        assertEquals("b", pacer.submit("b"))
    }
}
