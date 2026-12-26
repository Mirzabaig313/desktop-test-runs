package dev.framebind.host

import dev.framebind.host.PlatformFlings.Companion.AXIS_HORIZONTAL
import dev.framebind.host.PlatformFlings.Companion.AXIS_VERTICAL
import dev.framebind.host.PlatformFlings.Companion.MAX_FLINGS
import dev.framebind.host.PlatformFlings.Companion.MAX_SAMPLE_FLOATS
import dev.framebind.host.PlatformFlings.Companion.SAMPLE_FLOATS
import dev.framebind.host.PlatformFlings.Companion.STATE_FINISHED
import dev.framebind.host.PlatformFlings.Companion.STATE_MOVING
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The bookkeeping of flings run by the platform's scroller, with a fake
 * scroller and a fake clock: what each frame reports, and the slots and scrollers behind it.
 */
class PlatformFlingsTest {
    /** Every call to the fakes, in order, for the tests that check what came first. */
    private val calls = ArrayList<String>()
    private val clock = FakeClock(calls)
    private val made = ArrayList<FakeScroller>()
    private val flings = PlatformFlings({ FakeScroller(calls).also { made.add(it) } }, clock)
    private val out = FloatArray(MAX_SAMPLE_FLOATS)

    private class FakeClock(private val calls: MutableList<String>) : MsClock {
        var ms = START_MS

        override fun nowMs(): Long {
            calls.add("clock")
            return ms
        }
    }

    private class FakeScroller(private val calls: MutableList<String>) : FlingScroller {
        var flungSpeed = -1
        var flungHorizontal = false
        var flings = 0
        var steps = 0
        var stops = 0
        var running = true
        override var position = 0
        override var finalPosition = 5_000
        override var speed = 0f

        override fun fling(speedPx: Int, horizontal: Boolean) {
            calls.add("fling")
            flungSpeed = speedPx
            flungHorizontal = horizontal
            flings++
        }

        override fun step(): Boolean {
            steps++
            return running
        }

        override fun stop() {
            calls.add("stop")
            stops++
        }
    }

    /** The frame time in ns for [ms] whole ms plus [fracNs]. */
    private fun frameNs(ms: Long, fracNs: Long = 0L): Long = ms * 1_000_000L + fracNs

    /** Moves the clock to [ms] and samples the frame at [ms] + [fracNs]. */
    private fun sampleAt(ms: Long, fracNs: Long = 0L): Int {
        clock.ms = ms
        return flings.sample(frameNs(ms, fracNs), out)
    }

    private fun entry(i: Int): FloatArray =
        out.copyOfRange(i * SAMPLE_FLOATS, (i + 1) * SAMPLE_FLOATS)

    @Test
    fun aStartReadsTheClockThenFlingsTheScrollerWithTheSpeed() {
        assertTrue(flings.start(3, 13_780, AXIS_VERTICAL))
        assertTrue(flings.active)
        assertEquals(1, made.size)
        assertEquals(13_780, made[0].flungSpeed)
        assertFalse(made[0].flungHorizontal)
        assertEquals("the clock is read before the fling", 0, calls.indexOf("clock"))
        assertTrue(calls.indexOf("clock") < calls.indexOf("fling"))
    }

    @Test
    fun aHorizontalStartFlingsAlongX() {
        assertTrue(flings.start(1, 2_000, AXIS_HORIZONTAL))
        assertTrue(made[0].flungHorizontal)
        assertEquals(2_000, made[0].flungSpeed)
    }

    @Test
    fun aBadAxisIdOrSpeedStartsNothing() {
        assertFalse(flings.start(1, 2_000, 2))
        assertFalse(flings.start(1, 2_000, -1))
        assertFalse(flings.start(-1, 2_000, AXIS_VERTICAL))
        assertFalse("an id not exact in a float", flings.start(1L shl 24, 2_000, AXIS_VERTICAL))
        assertFalse(flings.start(1, 0, AXIS_VERTICAL))
        assertFalse(flings.start(1, Int.MAX_VALUE.toLong() + 1, AXIS_VERTICAL))
        assertFalse(flings.active)
        assertTrue(made.isEmpty())
        assertEquals(0, sampleAt(START_MS + 8))
    }

    @Test
    fun theScrollerIsForceFinishedBeforeEveryFling() {
        flings.start(1, 2_000, AXIS_VERTICAL)
        assertEquals(listOf("clock", "stop", "fling"), calls)
    }

    @Test
    fun aFrameNotAfterTheStartReportsZeroAndTheStartSpeedWithoutStepping() {
        flings.start(4, 6_000, AXIS_VERTICAL)
        made[0].position = 99
        made[0].speed = 1f
        assertEquals(1, sampleAt(START_MS, 500_000))
        assertArrayEquals(floatArrayOf(4f, 0f, 6_000f, STATE_MOVING), entry(0), 0f)
        assertEquals(1, sampleAt(START_MS - 1))
        assertArrayEquals(floatArrayOf(4f, 0f, 6_000f, STATE_MOVING), entry(0), 0f)
        assertEquals("the scroller is not stepped", 0, made[0].steps)
    }

    @Test
    fun theArrayLayoutIsIdTravelledSpeedState() {
        assertEquals(4, SAMPLE_FLOATS)
        assertEquals(8, MAX_FLINGS)
        assertEquals("Rust's MAX_SAMPLE_FLOATS", 32, MAX_SAMPLE_FLOATS)
        flings.start(7, 3_000, AXIS_VERTICAL)
        made[0].position = 120
        made[0].speed = 2_500f
        assertEquals(1, sampleAt(START_MS + 8))
        assertArrayEquals(floatArrayOf(7f, 120f, 2_500f, STATE_MOVING), entry(0), 0f)
        assertEquals(1, made[0].steps)
    }

    @Test
    fun theSubMsCorrectionAddsTheSpeedTimesTheFraction() {
        flings.start(1, 3_000, AXIS_VERTICAL)
        made[0].position = 100
        made[0].speed = 2_000f
        // 0.5 ms at 2,000 px/s: 1 px.
        sampleAt(START_MS + 8, 500_000)
        assertEquals(101f, entry(0)[1], 1e-4f)
        // Just under 1 ms still counts.
        made[0].position = 200
        sampleAt(START_MS + 16, 999_999)
        assertEquals(200f + 2_000f * 0.000999999f, entry(0)[1], 1e-3f)
    }

    @Test
    fun noCorrectionWhenThePinnedMsIsNotWithinOneMsBelowTheFrameTime() {
        flings.start(1, 3_000, AXIS_VERTICAL)
        made[0].position = 100
        made[0].speed = 2_000f
        clock.ms = START_MS + 8
        flings.sample(frameNs(START_MS + 9), out)
        assertEquals("1 ms after the pinned ms", 100f, entry(0)[1], 0f)
        made[0].position = 150
        clock.ms = START_MS + 16
        flings.sample(frameNs(START_MS + 15, 500_000), out)
        assertEquals("the frame time before the pinned ms", 150f, entry(0)[1], 0f)
    }

    @Test
    fun theCorrectionStopsAtTheFinalPosition() {
        flings.start(1, 3_000, AXIS_VERTICAL)
        made[0].position = 4_999
        made[0].finalPosition = 5_000
        made[0].speed = 4_000f
        sampleAt(START_MS + 8, 900_000)
        assertEquals(5_000f, entry(0)[1], 0f)
        assertEquals(STATE_MOVING, entry(0)[3], 0f)
    }

    @Test
    fun aReportIsNeverBelowTheLastOne() {
        flings.start(1, 3_000, AXIS_VERTICAL)
        made[0].position = 100
        made[0].speed = 2_000f
        sampleAt(START_MS + 8, 900_000)
        val first = entry(0)[1]
        made[0].position = 100
        made[0].speed = 0f
        sampleAt(START_MS + 9, 0)
        assertEquals(first, entry(0)[1], 0f)
    }

    @Test
    fun theFinalPositionIsFinishedWhileStepIsStillTrueAndFreesTheEntry() {
        flings.start(2, 3_000, AXIS_VERTICAL)
        made[0].position = 5_000
        made[0].finalPosition = 5_000
        made[0].speed = 51f
        made[0].running = true
        assertEquals(1, sampleAt(START_MS + 2_590, 500_000))
        assertArrayEquals(floatArrayOf(2f, 5_000f, 51f, STATE_FINISHED), entry(0), 0f)
        assertFalse(flings.active)
        assertEquals(0, sampleAt(START_MS + 2_598))
    }

    @Test
    fun aStepThatReturnsFalseIsFinishedAtTheFinalPosition() {
        flings.start(2, 3_000, AXIS_VERTICAL)
        made[0].position = 4_000
        made[0].finalPosition = 4_000
        made[0].running = false
        assertEquals(1, sampleAt(START_MS + 8))
        assertArrayEquals(floatArrayOf(2f, 4_000f, 0f, STATE_FINISHED), entry(0), 0f)
        assertFalse(flings.active)
    }

    @Test
    fun stopEndsTheFlingAndAnUnknownIdIsIgnored() {
        flings.start(1, 3_000, AXIS_VERTICAL)
        flings.start(2, 3_000, AXIS_VERTICAL)
        val stopsBefore = made[0].stops
        flings.stop(9)
        assertEquals(stopsBefore, made[0].stops)
        assertEquals(2, sampleAt(START_MS + 8))
        flings.stop(1)
        assertEquals(stopsBefore + 1, made[0].stops)
        assertEquals(1, sampleAt(START_MS + 16))
        assertEquals(2f, entry(0)[0], 0f)
    }

    @Test
    fun stopAllEndsEveryFling() {
        flings.start(1, 3_000, AXIS_VERTICAL)
        flings.start(2, 3_000, AXIS_HORIZONTAL)
        flings.stopAll()
        assertFalse(flings.active)
        assertEquals(0, sampleAt(START_MS + 8))
        assertEquals(2, made[0].stops)
        assertEquals(2, made[1].stops)
    }

    @Test
    fun atMostEightFlingsRunAtOnce() {
        for (id in 0L until MAX_FLINGS) assertTrue(flings.start(id, 1_000, AXIS_VERTICAL))
        assertFalse("a ninth", flings.start(8, 1_000, AXIS_VERTICAL))
        assertEquals(MAX_FLINGS, made.size)
        assertEquals(MAX_FLINGS, sampleAt(START_MS))
        for (i in 0 until MAX_FLINGS) assertEquals(i.toFloat(), entry(i)[0], 0f)
    }

    @Test
    fun scrollersAreReusedNotRemade() {
        flings.start(1, 3_000, AXIS_VERTICAL)
        flings.stop(1)
        flings.start(2, 4_000, AXIS_HORIZONTAL)
        assertEquals(1, made.size)
        assertEquals(2, made[0].flings)
        assertEquals(4_000, made[0].flungSpeed)
        assertTrue(made[0].flungHorizontal)
        // Finished entries free their scroller too.
        made[0].position = made[0].finalPosition
        sampleAt(START_MS + 8)
        flings.start(3, 3_000, AXIS_VERTICAL)
        assertEquals(1, made.size)
    }

    @Test
    fun aStartForARunningIdRestartsItsOwnSlot() {
        flings.start(5, 3_000, AXIS_VERTICAL)
        val scroller = made[0]
        assertTrue(flings.start(5, 1_500, AXIS_VERTICAL))
        assertEquals(1, made.size)
        assertSame(scroller, made[0])
        assertEquals(1, sampleAt(START_MS))
        assertArrayEquals(floatArrayOf(5f, 0f, 1_500f, STATE_MOVING), entry(0), 0f)
    }

    @Test
    fun aNewFlingInAReusedSlotStartsFromZeroNotTheOldDistance() {
        flings.start(1, 13_780, AXIS_VERTICAL)
        made[0].position = 4_000
        made[0].finalPosition = 6_000
        made[0].speed = 3_000f
        sampleAt(START_MS + 1_000)
        assertEquals(4_000f, entry(0)[1], 0f)
        flings.stop(1)
        flings.start(2, 3_000, AXIS_VERTICAL)
        made[0].position = 100
        made[0].speed = 0f
        sampleAt(START_MS + 1_008)
        assertEquals(1, made.size)
        assertEquals(100f, entry(0)[1], 0f)
        // A restarted id is not held at its old distance either.
        made[0].position = 3_000
        sampleAt(START_MS + 1_016)
        flings.start(2, 3_000, AXIS_VERTICAL)
        made[0].position = 50
        sampleAt(START_MS + 1_024)
        assertEquals(50f, entry(0)[1], 0f)
    }

    @Test
    fun aRestartedIdStopsLikeAnyOtherAndFreesItsSlot() {
        flings.start(5, 3_000, AXIS_VERTICAL)
        flings.start(5, 1_500, AXIS_VERTICAL)
        flings.stop(5)
        assertFalse(flings.active)
        for (id in 10L until 10L + MAX_FLINGS) assertTrue(flings.start(id, 1_000, AXIS_VERTICAL))
        flings.stopAll()
        assertFalse(flings.active)
        // And when the restarted fling finishes instead of being stopped.
        flings.start(6, 3_000, AXIS_VERTICAL)
        flings.start(6, 1_500, AXIS_VERTICAL)
        made[0].position = made[0].finalPosition
        sampleAt(START_MS + 8)
        assertFalse(flings.active)
    }

    @Test
    fun aStopForAFinishedFlingIsIgnored() {
        flings.start(3, 3_000, AXIS_VERTICAL)
        made[0].position = made[0].finalPosition
        sampleAt(START_MS + 8)
        val stops = made[0].stops
        flings.stop(3)
        assertEquals(stops, made[0].stops)
        assertFalse(flings.active)
        assertTrue(flings.start(4, 3_000, AXIS_VERTICAL))
        assertTrue(flings.active)
    }

    /** Starts and stops flings [ids], so each slot holds an idle pooled scroller. */
    private fun startAndStop(vararg ids: Long) {
        for (id in ids) assertTrue(flings.start(id, 3_000, AXIS_VERTICAL))
        for (id in ids) flings.stop(id)
    }

    @Test
    fun theFirstDensityKeepsThePooledScrollers() {
        startAndStop(1)
        flings.useDensity(2.75f)
        startAndStop(1)
        assertEquals(1, made.size)
    }

    @Test
    fun theSameDensityAgainKeepsThePooledScrollers() {
        flings.useDensity(2.75f)
        startAndStop(1)
        flings.useDensity(2.75f)
        startAndStop(1)
        assertEquals(1, made.size)
    }

    @Test
    fun aNewDensityDropsThePooledScrollersOnce() {
        flings.useDensity(2.75f)
        startAndStop(1, 2)
        flings.useDensity(3.5f)
        startAndStop(1, 2)
        assertEquals("a scroller made at the old density was reused", 4, made.size)
        assertEquals(1, made[2].flings)
        assertEquals(1, made[3].flings)
        // The new scrollers belong to the new density: they are kept from then on.
        startAndStop(1, 2)
        assertEquals(4, made.size)
    }

    @Test
    fun aFlingRunningAcrossADensityChangeKeepsItsScrollerUntilItStartsAgain() {
        flings.useDensity(2.75f)
        assertTrue(flings.start(1, 3_000, AXIS_VERTICAL))
        flings.useDensity(3.5f)
        assertEquals(1, sampleAt(START_MS + 8))
        assertEquals("the running fling lost its scroller", 1, made[0].steps)
        // A restart of the same id is a new fling: it gets a scroller at the new density.
        assertTrue(flings.start(1, 3_000, AXIS_VERTICAL))
        assertEquals(2, made.size)
        assertEquals(1, made[1].flings)
    }

    /**
     * An `Up` handled after a vsync's time but before its frame callback: the animation clock
     * then reads the start's ms, so the scroller has not moved. The frame reports the travel at
     * the start speed from the `Up`'s event time, not 0, and the scroller is not
     * stepped before its start.
     */
    @Test
    fun anUpHandledAfterTheVsyncMovesOnTheFirstFrame() {
        val upNs = frameNs(START_MS - 6)
        assertTrue(flings.start(4, 6_000, AXIS_VERTICAL, upNs))
        // The vsync was 1.6 ms before the start; its frame runs after the start.
        clock.ms = START_MS
        assertEquals(1, flings.sample(frameNs(START_MS - 2, 400_000), out))
        assertEquals(6_000f * 0.0044f, entry(0)[1], 0.01f)
        assertEquals(0, made[0].steps)
        // The next frame steps the scroller and counts from the `Up` too: never a hold.
        made[0].position = 48
        made[0].speed = 5_900f
        assertEquals(1, sampleAt(START_MS + 8))
        assertEquals(48f + 5_900f * 0.006f, entry(0)[1], 0.01f)
    }

    /**
     * An `Up` handled before the vsync: the first frame steps the scroller as before, and its
     * report adds the travel from the `Up`'s event time to the start at the current speed.
     */
    @Test
    fun anUpHandledBeforeTheVsyncStepsAsBeforeFromTheUp() {
        assertTrue(flings.start(4, 6_000, AXIS_VERTICAL, frameNs(START_MS - 3)))
        made[0].position = 30
        made[0].speed = 5_950f
        assertEquals(1, sampleAt(START_MS + 5))
        assertEquals(30f + 5_950f * 0.003f, entry(0)[1], 0.01f)
        assertEquals(1, made[0].steps)
    }

    /**
     * The `Up`'s time comes from Rust, and is used only from 0 to [MAX_START_LEAD_NS] before the
     * clock's start: a later one, an older one or none starts the fling at the clock, as before.
     */
    @Test
    fun anUpTimeOutOfBoundsIsNotUsed() {
        val tooOld = frameNs(START_MS) - PlatformFlings.MAX_START_LEAD_NS - 1
        for (upNs in longArrayOf(0L, frameNs(START_MS + 1), tooOld)) {
            flings.stopAll()
            assertTrue(flings.start(4, 6_000, AXIS_VERTICAL, upNs))
            clock.ms = START_MS
            flings.sample(frameNs(START_MS - 2, 400_000), out)
            assertEquals("Up at $upNs", 0f, entry(0)[1], 0f)
        }
        flings.stopAll()
        val oldest = frameNs(START_MS) - PlatformFlings.MAX_START_LEAD_NS
        assertTrue(flings.start(4, 6_000, AXIS_VERTICAL, oldest))
        clock.ms = START_MS
        flings.sample(frameNs(START_MS), out)
        assertEquals(6_000f * 0.05f, entry(0)[1], 0.01f)
    }

    /**
     * An `Up` in the same millisecond as the start (at its whole ms, or a fraction after it)
     * gives a lead of 0: the fling starts and steps as it does with no `Up` time.
     */
    @Test
    fun anUpInTheStartsMillisecondGivesNoLead() {
        for (upNs in longArrayOf(frameNs(START_MS), frameNs(START_MS, 300_000))) {
            flings.stopAll()
            clock.ms = START_MS
            assertTrue(flings.start(4, 6_000, AXIS_VERTICAL, upNs))
            val scroller = made.last()
            assertEquals(6_000, scroller.flungSpeed)
            scroller.position = 30
            scroller.speed = 5_950f
            assertEquals(1, sampleAt(START_MS + 5))
            assertEquals("Up at $upNs", 30f, entry(0)[1], 0f)
        }
    }

    /** The travel from the `Up` never carries a report past the final position. */
    @Test
    fun theTravelFromTheUpStopsAtTheFinalPosition() {
        assertTrue(flings.start(4, 6_000, AXIS_VERTICAL, frameNs(START_MS - 6)))
        made[0].finalPosition = 10
        clock.ms = START_MS
        flings.sample(frameNs(START_MS - 2, 400_000), out)
        assertEquals(10f, entry(0)[1], 0f)
    }

    private companion object {
        const val START_MS = 1_000L
    }
}
