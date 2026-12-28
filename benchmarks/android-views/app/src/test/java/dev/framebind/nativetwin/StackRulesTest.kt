package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StackRulesTest {
    @Test
    fun back_is_consumed_while_a_page_is_above_the_root() {
        assertFalse(StackRules.consumesBack(depth = 1))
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
        assertEquals(4_950_000_000L, StackRules.since(StackRules.Start.TAP, 4_950_000_000L))
        assertEquals(1_000_000_000L, StackRules.since(StackRules.Start.TAP, 1_000_000_000L))
        assertEquals(SpringRun.NONE, StackRules.since(StackRules.Start.TAP, SpringRun.NONE))
    }

    @Test
    fun back_has_no_event_time() {
        assertEquals(SpringRun.NONE, StackRules.since(StackRules.Start.BACK, 4_950_000_000L))
    }

    @Test
    fun a_click_with_no_touch_up_of_its_own_has_no_event_time() {
        val up = LastUp()
        assertEquals(SpringRun.NONE, up.since(StackRules.Start.TAP))
        up.record(4_950_000_000L)
        assertEquals(4_950_000_000L, up.since(StackRules.Start.TAP))
        up.clear()
        assertEquals(SpringRun.NONE, up.since(StackRules.Start.TAP))
        up.record(6_000_000_000L)
        assertEquals(SpringRun.NONE, up.since(StackRules.Start.BACK))
    }
}
