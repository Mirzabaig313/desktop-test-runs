package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The constants and rules of crates/framebind-widgets/src/swipe/mod.rs, for an end-only row. */
class SwipeDecisionTest {
    private val w = 400f
    private val d = SwipeDecision(w)

    @Test
    fun commits_past_40_percent_of_the_width() {
        assertTrue(d.commits(x = 161f, velocity = 0f))
        assertFalse(d.commits(x = 160f, velocity = 0f))
        // Flung back hard: no commit even past the share.
        assertFalse(d.commits(x = 200f, velocity = -1_500f))
    }

    @Test
    fun commits_when_fast_after_8_dp() {
        assertTrue(d.commits(x = 9f, velocity = 1_200f))
        assertFalse(d.commits(x = 9f, velocity = 1_000f))
    }

    @Test
    fun no_commit_at_7_dp() {
        assertFalse(d.commits(x = 7f, velocity = 5_000f))
    }

    @Test
    fun left_drag_is_resisted_to_15_percent() {
        assertEquals(0f, d.band(0f), 0f)
        // Rubber band: 0.55 of the finger at first, never past 15% of the width.
        val small = d.band(-1f)
        assertTrue("small $small", small < 0f && small > -0.56f)
        val far = d.band(-10_000f)
        assertTrue("far $far", far > -0.15f * w && far < -0.14f * w)
        assertFalse(d.commits(x = far, velocity = -5_000f))
    }

    @Test
    fun right_drag_follows_the_finger_up_to_the_width() {
        assertEquals(120f, d.band(120f), 0f)
        assertEquals(w, d.band(900f), 0f)
    }

    @Test
    fun velocity_is_capped_and_unlaid_rows_never_commit() {
        assertEquals(8_000f, SwipeDecision.capVelocity(20_000f), 0f)
        assertEquals(0f, SwipeDecision.capVelocity(Float.NaN), 0f)
        assertFalse(SwipeDecision(0f).commits(x = 50f, velocity = 5_000f))
    }
}
