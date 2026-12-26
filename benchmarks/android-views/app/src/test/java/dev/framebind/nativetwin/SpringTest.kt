package dev.framebind.nativetwin

import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.sqrt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SpringTest {
    private val frame = 1.0 / 120.0

    /** Frames until settled, stepping the twin's spring one 120 Hz frame at a time. */
    private fun framesToSettle(s: Spring): Int {
        var frames = 0
        do {
            frames++
            check(frames < 10_000) { "never settled" }
        } while (s.step(frame.toFloat()))
        return frames
    }

    @Test
    fun snappy_settles_like_the_core() {
        // The core's rule, computed here independently: the closed form of a critically damped
        // spring (ω = √700) from 100 units away at rest, sampled every 10 µs, settled within
        // 0.01 of the target and slower than 0.01 per second (about 0.575 s: frame 69).
        val omega = sqrt(700.0)
        var t = 0.0
        while (true) {
            val e = exp(-omega * t)
            val x = (100.0 + omega * 100.0 * t) * e
            val v = -omega * omega * 100.0 * t * e
            if (abs(x) < 0.01 && abs(v) < 0.01) break
            t += 1e-5
        }
        val expectedFrames = kotlin.math.ceil(t / frame).toInt()

        val s = Spring.snappy()
        s.position = 0f
        s.target = 100f
        val frames = framesToSettle(s)
        // Frames drawn until the frame that settles it, inclusive.
        assertTrue(
            "settled in $frames frames, core $expectedFrames",
            abs(frames - expectedFrames) <= 1,
        )
        assertEquals(100f, s.position, 0f)
        assertEquals(0f, s.velocity, 0f)
        assertTrue(s.isSettled())
    }

    @Test
    fun snappy_never_overshoots() {
        val s = Spring.snappy()
        s.target = 100f
        var max = 0f
        while (s.step(frame.toFloat())) max = maxOf(max, s.position)
        assertTrue("max $max", max <= 100f)
    }

    @Test
    fun bouncy_overshoots() {
        val s = Spring.bouncy()
        s.target = 100f
        var max = 0f
        while (s.step(frame.toFloat())) max = maxOf(max, s.position)
        assertTrue("max $max", max > 105f)
        assertEquals(100f, s.position, 0f)
    }

    @Test
    fun a_settled_spring_wants_no_frames() {
        val s = Spring.gentle()
        s.position = 5f
        s.target = 5f
        assertTrue(s.isSettled())
        assertFalse(s.step(frame.toFloat()))
    }

    @Test
    fun presets_are_the_cores() {
        assertEquals(700f, Spring.snappy().stiffness, 0f)
        assertEquals(1f, Spring.snappy().dampingRatio, 0f)
        assertEquals(300f, Spring.gentle().stiffness, 0f)
        assertEquals(0.85f, Spring.gentle().dampingRatio, 0f)
        assertEquals(400f, Spring.bouncy().stiffness, 0f)
        assertEquals(0.6f, Spring.bouncy().dampingRatio, 0f)
    }
}
