package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FooterTextTest {
    @Test
    fun formats_like_stats_text() {
        assertEquals("ui -- ms · render -- ms · gpu -- ms", FooterText.PLACEHOLDER)
        assertEquals(
            "ui 0.31 ms · render 0.12 ms · gpu 0.09 ms",
            FooterText.format(310, 120, 90),
        )
        assertEquals(
            "ui 0.31 ms · render 0.12 ms · gpu -- ms",
            FooterText.format(310, 120, FooterText.UNKNOWN),
        )
        assertEquals(
            "ui 1.23 ms · render -- ms · gpu -- ms",
            FooterText.format(1_234, FooterText.UNKNOWN, FooterText.UNKNOWN),
        )
        assertEquals(
            "ui 0.12 ms · render 0.13 ms · gpu 0.00 ms",
            FooterText.format(125, 126, 0),
        )
    }

    @Test
    fun aNegativeGpuTimeIsUnknown() {
        assertEquals(90, FooterText.gpuMicros(90_999L))
        assertEquals(0, FooterText.gpuMicros(0L))
        assertEquals(FooterText.UNKNOWN, FooterText.gpuMicros(-1L))
    }

    @Test
    fun gate_opens_at_most_once_a_second() {
        val gate = FooterGate()
        assertTrue(gate.due(5_000_000_000L))
        assertFalse(gate.due(5_500_000_000L))
        assertFalse(gate.due(5_999_999_999L))
        assertTrue(gate.due(6_000_000_000L))
    }
}
