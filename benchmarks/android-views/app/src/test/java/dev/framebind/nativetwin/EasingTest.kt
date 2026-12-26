package dev.framebind.nativetwin

import kotlin.math.pow
import org.junit.Assert.assertEquals
import org.junit.Test

class EasingTest {
    /**
     * A transcription of AOSP's `DecelerateInterpolator.getInterpolation`: 1 − (1 − t)² at
     * factor 1, else 1 − (1 − t)^(2·factor). Comparing the real class with [Curves.easeOut] is
     * a device check (benchmarks/README.md).
     */
    private fun decelerate(t: Float, factor: Float): Float =
        if (factor == 1f) {
            1f - (1f - t) * (1f - t)
        } else {
            (1.0 - (1.0 - t).pow(2.0 * factor)).toFloat()
        }

    private val samples = (0..100).map { it / 100f }

    @Test
    fun ease_out_matches_cubic() {
        for (t in samples) {
            val cubic = 1f - (1f - t).pow(3)
            assertEquals(cubic, Curves.easeOut(t), 1e-6f)
            // The twin's EaseOut is the platform's DecelerateInterpolator(1.5f); its formula,
            // transcribed below, must be the same cubic. The class itself only runs on a device.
            assertEquals(cubic, decelerate(t, 1.5f), 1e-6f)
        }
    }

    @Test
    fun ease_in_out_matches_cubic() {
        for (t in samples) {
            val want = if (t < 0.5f) 4f * t * t * t else 1f - (-2f * t + 2f).pow(3) / 2f
            assertEquals(want, Curves.easeInOut(t), 1e-6f)
        }
        assertEquals(0.5f, Curves.easeInOut(0.5f), 1e-6f)
    }

    @Test
    fun standard_hits_known_points() {
        // framebind-core animation/tests.rs `tween_follows_easing_curve`: cubic-bezier(0.2, 0, 0, 1)
        // solved by bisection to 1e-6.
        val known = listOf(
            0.1f to 0.15625f, 0.2f to 0.5f, 0.25f to 0.60722f, 0.4f to 0.802284f,
            0.5f to 0.877834f, 0.75f to 0.97548f, 0.9f to 0.996459f,
        )
        for ((x, y) in known) assertEquals("standard($x)", y, Curves.standard(x), 1e-3f)
        assertEquals(0f, Curves.standard(0f), 0f)
        assertEquals(1f, Curves.standard(1f), 0f)
    }

    @Test
    fun ends_are_exact_and_input_is_clamped() {
        for (f in listOf(Curves::linear, Curves::easeOut, Curves::easeInOut, Curves::standard)) {
            assertEquals(0f, f(-1f), 0f)
            assertEquals(1f, f(2f), 0f)
            assertEquals(0f, f(Float.NaN), 0f)
        }
    }
}
