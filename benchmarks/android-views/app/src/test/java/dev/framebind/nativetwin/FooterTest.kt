package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Test

/** The footer line in the gallery host's format (framebind-android host/mod.rs `stats_text`). */
class FooterTest {
    @Test
    fun stats_text_matches_the_old_gallery_format() {
        assertEquals("ui 0.31 ms · gpu 0.12 ms", FooterText.format(310, 120))
        assertEquals("ui 1.23 ms · gpu -- ms", FooterText.format(1_234, FooterText.UNKNOWN))
        assertEquals("ui 12.05 ms · gpu 0.00 ms", FooterText.format(12_054, 0))
        assertEquals("ui -- ms · gpu -- ms", FooterText.PLACEHOLDER)
    }

    @Test
    fun rounds_as_rust_formats_the_gallery_line() {
        // `format!("{:.2}", f64::from(us) / 1000.0)` in the gallery host, printed by rustc 1.99:
        // the f64's exact value rounded, an exact tie to even.
        val rust = mapOf(
            125 to "0.12", 375 to "0.38", 625 to "0.62", 875 to "0.88", 12_055 to "12.05",
            1_005 to "1.00", 2_345 to "2.35", 15 to "0.01", 5 to "0.01", 995 to "0.99",
            999_995 to "1000.00", 1_234 to "1.23", 310 to "0.31",
        )
        for ((us, ms) in rust) {
            assertEquals(
                "$us µs",
                "ui $ms ms · gpu -- ms",
                FooterText.format(us, FooterText.UNKNOWN),
            )
        }
    }

    @Test
    fun due_at_most_once_a_second() {
        val gate = FooterGate()
        assertEquals(true, gate.due(1_000_000_000L))
        assertEquals(false, gate.due(1_500_000_000L))
        assertEquals(true, gate.due(2_000_000_000L))
    }
}
