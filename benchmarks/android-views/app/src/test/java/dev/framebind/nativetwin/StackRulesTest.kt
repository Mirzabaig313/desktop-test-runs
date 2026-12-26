package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StackRulesTest {
    @Test
    fun back_is_consumed_while_a_page_is_above_the_root() {
        assertFalse(StackRules.consumesBack(depth = 1))
        // Also while that page is already popping: a second Back must not close the app.
        assertTrue(StackRules.consumesBack(depth = 2))
        assertTrue(StackRules.consumesBack(depth = 3))
    }

    @Test
    fun cover_follows_the_top_page() {
        assertEquals(1f, StackRules.cover(x = 0f, width = 400f), 0f)
        assertEquals(0.5f, StackRules.cover(x = 200f, width = 400f), 0f)
        assertEquals(0f, StackRules.cover(x = 400f, width = 400f), 0f)
        assertEquals(0f, StackRules.cover(x = 50f, width = 0f), 0f)
    }

    @Test
    fun a_tap_counts_from_the_last_touch_up_whatever_its_age() {
        // As framebind-core's Ticker::start: the dispatch time, with no age limit (a slow page
        // build does not turn it into a 0 step; the 64 ms stall cap still applies per frame).
        assertEquals(4_950_000_000L, StackRules.since(StackRules.Start.TAP, 4_950_000_000L))
        assertEquals(1_000_000_000L, StackRules.since(StackRules.Start.TAP, 1_000_000_000L))
        assertEquals(SpringRun.NONE, StackRules.since(StackRules.Start.TAP, SpringRun.NONE))
    }

    @Test
    fun back_has_no_event_time() {
        // The gallery's App::back sets no dispatch time: its pop's first frame steps by 0.
        assertEquals(SpringRun.NONE, StackRules.since(StackRules.Start.BACK, 4_950_000_000L))
    }

    @Test
    fun a_click_with_no_touch_up_of_its_own_has_no_event_time() {
        val up = LastUp()
        assertEquals(SpringRun.NONE, up.since(StackRules.Start.TAP))
        up.record(4_950_000_000L)
        // The touch's own click (run before the clear) counts from its Up.
        assertEquals(4_950_000_000L, up.since(StackRules.Start.TAP))
        // Cleared once that touch's click has run: a later keyboard or accessibility click has
        // no Up of its own, so it steps by 0 on its first frame, as the gallery's.
        up.clear()
        assertEquals(SpringRun.NONE, up.since(StackRules.Start.TAP))
        up.record(6_000_000_000L)
        assertEquals(SpringRun.NONE, up.since(StackRules.Start.BACK))
    }
}
