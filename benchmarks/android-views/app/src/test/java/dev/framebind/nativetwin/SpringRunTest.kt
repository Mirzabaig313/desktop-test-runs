package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The frame logic of [SpringDriver], without `Choreographer`. */
class SpringRunTest {
    private val frameNs = 8_333_333L
    private var frames = 0
    private var settled = 0

    private fun run(onFrame: (SpringRun, Spring) -> Unit = { _, _ -> }): SpringRun {
        lateinit var r: SpringRun
        r = SpringRun(Spring.snappy(), { s -> frames++; onFrame(r, s) }, { settled++ })
        r.spring.target = 100f
        return r
    }

    @Test
    fun first_frame_moves_from_the_input_time() {
        val r = run()
        assertTrue(r.start(sinceNanos = 1_000_000_000L))
        assertTrue(r.frame(1_000_000_000L + frameNs))
        assertTrue("moved ${r.spring.position}", r.spring.position > 0f)
    }

    @Test
    fun without_an_input_time_the_first_frame_steps_by_zero() {
        val r = run()
        r.start(SpringRun.NONE)
        assertTrue(r.frame(5_000_000_000L))
        assertEquals(0f, r.spring.position, 0f)
        assertTrue(r.frame(5_000_000_000L + frameNs))
        assertTrue(r.spring.position > 0f)
    }

    @Test
    fun a_frame_time_before_the_start_steps_by_zero_and_a_stall_is_capped() {
        val r = run()
        r.start(2_000_000_000L)
        r.frame(1_990_000_000L)
        assertEquals(0f, r.spring.position, 0f)
        val capped = run()
        capped.start(0L)
        capped.frame(10_000_000_000L)
        val oneCap = run()
        oneCap.start(0L)
        oneCap.frame(SpringRun.MAX_STEP_NS)
        assertEquals(oneCap.spring.position, capped.spring.position, 0f)
    }

    @Test
    fun cancelled_inside_on_frame_asks_for_no_more_frames() {
        val r = run { run, _ -> run.cancel() }
        r.start(0L)
        assertFalse(r.frame(frameNs))
        assertFalse(r.running)
        assertEquals(0, settled)
    }

    @Test
    fun settles_once_and_then_wants_no_frames() {
        val r = run()
        r.start(0L)
        var t = 0L
        var guard = 0
        do {
            t += frameNs
            guard++
        } while (r.frame(t) && guard < 1_000)
        assertEquals(1, settled)
        assertFalse(r.running)
        assertEquals(100f, r.spring.position, 0f)
        assertFalse(r.frame(t + frameNs))
        assertEquals(1, settled)
    }

    @Test
    fun start_while_running_asks_for_nothing_new() {
        val r = run()
        assertTrue(r.start(0L))
        assertFalse(r.start(0L))
        assertTrue(r.cancel())
        assertFalse(r.cancel())
    }
}
