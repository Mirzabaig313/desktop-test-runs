package dev.framebind.host

/** The animation clock in whole ms; a primitive return, so reading it boxes nothing. */
fun interface MsClock {
    /** The time now, in ms (`AnimationUtils.currentAnimationTimeMillis` in the app). */
    fun nowMs(): Long
}

/**
 * The flings the Rust core asked the platform's scroller to run (spec §3.6, §4): at most
 * [MAX_FLINGS] at once, each in a slot with its id, its scroller, its start time and its last
 * report. Scrollers are made by [newScroller] on first use and kept for the next fling, never
 * more than [MAX_FLINGS], until the density changes ([useDensity]). Nothing here asks for a
 * frame: the frames come from the scroll view's ticker, and [sample] runs in them. Holds no
 * Android class, so plain JUnit tests it. UI thread only.
 */
class PlatformFlings(private val newScroller: () -> FlingScroller, private val clock: MsClock) {
    private val ids = IntArray(MAX_FLINGS)
    private val used = BooleanArray(MAX_FLINGS)
    private val scrollers = arrayOfNulls<FlingScroller>(MAX_FLINGS)
    /**
     * The clock's ms read just before the fling started; the scroller's own start is not
     * before it.
     */
    private val startMs = LongArray(MAX_FLINGS)
    /** How long before [startMs] the fling's `Up` was, in ns: 0 without a usable `Up` time. */
    private val leadNs = LongArray(MAX_FLINGS)
    private val startSpeed = FloatArray(MAX_FLINGS)
    /** The last travelled distance reported, in px: a report never goes below it. */
    private val lastTravelled = FloatArray(MAX_FLINGS)
    private var running = 0

    /** The last density given to [useDensity]; NaN before the first. */
    private var density = Float.NaN

    /** Slots whose scroller was made at an older density, dropped at the slot's next start. */
    private val stale = BooleanArray(MAX_FLINGS)

    /** Whether any fling runs, so [sample] has something to report. */
    val active: Boolean
        get() = running > 0

    /**
     * Starts fling [id] (0 to 2^24 − 1, exact in a float) at [speedPx] px/s (1 to
     * `Int.MAX_VALUE`) along [axis] ([AXIS_VERTICAL] or [AXIS_HORIZONTAL]), forwards from 0.
     * A start for an id that runs restarts it in its own slot. Reads the clock first, then
     * flings, so the recorded start is never after the scroller's own. False, and nothing
     * started, for a value out of range or when every slot is taken: the core's watchdog then
     * drops the fling.
     *
     * [releaseNs] is the finger `Up`'s event time in ns that Rust checked and sent with the
     * request (0 without one). The fling counts from it, as a platform list's curve counts from
     * its own start (spec §4.3): every report adds the travel at the current speed from the
     * `Up` to the clock's start. A time after the start, or more than [MAX_START_LEAD_NS] before
     * it, is not used.
     */
    fun start(id: Long, speedPx: Long, axis: Long, releaseNs: Long = 0L): Boolean {
        if (id !in 0L until ID_LIMIT || speedPx !in 1L..Int.MAX_VALUE.toLong()) return false
        if (axis != AXIS_VERTICAL && axis != AXIS_HORIZONTAL) return false
        val slot = slotOf(id.toInt()).let { if (it >= 0) it else freeSlot() }
        if (slot < 0) return false
        if (stale[slot]) {
            scrollers[slot] = null
            stale[slot] = false
        }
        val scroller = scrollers[slot] ?: newScroller().also { scrollers[slot] = it }
        if (!used[slot]) running++
        used[slot] = true
        ids[slot] = id.toInt()
        startMs[slot] = clock.nowMs()
        leadNs[slot] = leadOf(startMs[slot], releaseNs)
        startSpeed[slot] = speedPx.toFloat()
        lastTravelled[slot] = 0f
        // A scroller still running adds its old speed to the new fling.
        scroller.stop()
        scroller.fling(speedPx.toInt(), axis == AXIS_HORIZONTAL)
        return true
    }

    /**
     * The display's density now: at start and on each configuration change. A scroller keeps
     * the density it was made with, so a new density drops the pool: each slot makes a new
     * scroller at its next [start]. A fling that runs across the change keeps its scroller
     * until then. The first density only records it; the same density again changes nothing.
     */
    fun useDensity(density: Float) {
        if (density == this.density) return
        if (!this.density.isNaN()) stale.fill(true)
        this.density = density
    }

    /** Ends fling [id] where it is and frees its slot; an id that does not run is ignored. */
    fun stop(id: Long) {
        if (id !in 0L until ID_LIMIT) return
        val slot = slotOf(id.toInt())
        if (slot >= 0) free(slot)
    }

    /** Ends every fling (the activity goes). */
    fun stopAll() {
        for (slot in 0 until MAX_FLINGS) {
            if (used[slot]) free(slot)
        }
    }

    /**
     * One frame's reports, for the frame at [frameTimeNanos], written to [out] as
     * `[id, travelled px, speed px/s, state]` per running fling (the layout of
     * `RustBridge.nativeFlingSamples`); returns how many. Called in `doFrame`, where the
     * animation clock is pinned to the frame's whole ms, so the clock is read once here.
     *
     * Per fling: a frame not after its start leaves the scroller alone and reports the start
     * speed, with the travel at that speed from the `Up` to the frame time, or 0 without an
     * `Up` time (spec §4.3). Otherwise the scroller steps; at its final position, or once
     * it has ended, it reports [STATE_FINISHED] there and its slot is freed (spec §8.2). Else
     * it reports its position plus the travel in the frame time's part below the pinned ms
     * (spec §4.2), at most the final position and at least the last report. Allocates nothing.
     */
    fun sample(frameTimeNanos: Long, out: FloatArray): Int {
        val pinnedMs = clock.nowMs()
        val fracNs = frameTimeNanos - pinnedMs * NANOS_PER_MS
        var count = 0
        for (slot in 0 until MAX_FLINGS) {
            if (!used[slot]) continue
            val at = count * SAMPLE_FLOATS
            if (at + SAMPLE_FLOATS > out.size) break
            out[at] = ids[slot].toFloat()
            if (pinnedMs <= startMs[slot]) {
                out[at + 1] = travelBeforeStart(slot, frameTimeNanos)
                out[at + 2] = startSpeed[slot]
                out[at + 3] = STATE_MOVING
            } else {
                stepInto(slot, fracNs, out, at)
            }
            count++
        }
        return count
    }

    /** Steps [slot]'s scroller and writes its travelled, speed and state at `out[at + 1]`. */
    private fun stepInto(slot: Int, fracNs: Long, out: FloatArray, at: Int) {
        // A used slot always has its scroller (start makes it before marking the slot).
        val scroller = checkNotNull(scrollers[slot])
        val stepped = scroller.step()
        val position = scroller.position
        val final = scroller.finalPosition
        // Rust drops an entry with a negative or non-finite value; the platform gives neither.
        val speed = scroller.speed.let { if (it >= 0f && it.isFinite()) it else 0f }
        if (!stepped || position == final) {
            out[at + 1] = maxOf(final.toFloat(), lastTravelled[slot])
            out[at + 2] = speed
            out[at + 3] = STATE_FINISHED
            free(slot)
            return
        }
        var travelled = position.toFloat() + speed * leadNs[slot].toFloat() / NANOS_PER_S
        if (fracNs in 0L until NANOS_PER_MS) travelled += speed * fracNs.toFloat() / NANOS_PER_S
        travelled = minOf(travelled, final.toFloat())
        travelled = maxOf(travelled, lastTravelled[slot])
        lastTravelled[slot] = travelled
        out[at + 1] = travelled
        out[at + 2] = speed
        out[at + 3] = STATE_MOVING
    }

    /**
     * A frame not after [slot]'s start: the travel at the start speed from the `Up` to
     * [frameTimeNanos], at most the final position and at least the last report; 0 without an
     * `Up` time.
     */
    private fun travelBeforeStart(slot: Int, frameTimeNanos: Long): Float {
        val lead = leadNs[slot]
        if (lead == 0L) return 0f
        val sinceUpNs = frameTimeNanos - (startMs[slot] * NANOS_PER_MS - lead)
        if (sinceUpNs <= 0L) return lastTravelled[slot]
        // A used slot always has its scroller (start makes it before marking the slot).
        val final = checkNotNull(scrollers[slot]).finalPosition.toFloat()
        val travelled = startSpeed[slot] * sinceUpNs.toFloat() / NANOS_PER_S
        lastTravelled[slot] = maxOf(minOf(travelled, final), lastTravelled[slot])
        return lastTravelled[slot]
    }

    /** The slot that runs fling [id], or -1. */
    private fun slotOf(id: Int): Int {
        for (slot in 0 until MAX_FLINGS) {
            if (used[slot] && ids[slot] == id) return slot
        }
        return -1
    }

    /** A slot that runs nothing, or -1. */
    private fun freeSlot(): Int {
        for (slot in 0 until MAX_FLINGS) {
            if (!used[slot]) return slot
        }
        return -1
    }

    /** Ends [slot]'s fling and frees the slot; the scroller is kept for the next fling. */
    private fun free(slot: Int) {
        scrollers[slot]?.stop()
        used[slot] = false
        running--
    }

    companion object {
        /**
         * How long before the clock's start a fling's `Up` may be and still be counted from:
         * probe P2 measured the `Up` handled 1.1 to 13.8 ms after its event time. Rust checks the
         * same time against its frames first (`MAX_RELEASE_BEFORE_FRAME_NS`).
         */
        const val MAX_START_LEAD_NS = 50_000_000L

        /**
         * The lead of a fling started at [startMs] by an `Up` at [releaseNs]: from 0 to
         * [MAX_START_LEAD_NS], else 0 (no `Up` time, one after the start, or one too old).
         */
        private fun leadOf(startMs: Long, releaseNs: Long): Long {
            if (releaseNs <= 0L) return 0L
            val lead = startMs * NANOS_PER_MS - releaseNs
            return if (lead in 0L..MAX_START_LEAD_NS) lead else 0L
        }

        /**
         * `REQUEST_FLING_START`'s axis for a vertical fling; `ime::FLING_AXIS_VERTICAL` matches
         * it.
         */
        const val AXIS_VERTICAL = 0L

        /**
         * `REQUEST_FLING_START`'s axis for a horizontal fling; `ime::FLING_AXIS_HORIZONTAL`
         * matches it.
         */
        const val AXIS_HORIZONTAL = 1L

        /** The most flings at once: `framebind-core`'s `MAX_HOST_FLINGS`. */
        const val MAX_FLINGS = 8

        /** Floats per report entry: `[id, travelled px, speed px/s, state]`. */
        const val SAMPLE_FLOATS = 4

        /** The floats a frame's reports can take: the size of the array [sample] writes. */
        const val MAX_SAMPLE_FLOATS = SAMPLE_FLOATS * MAX_FLINGS

        /** A report's state: the fling moves on. */
        const val STATE_MOVING = 0f

        /** A report's state: the fling has reached its end (state 2, dropped, is not sent here). */
        const val STATE_FINISHED = 1f

        /** Every id is below this, and every whole number below it is exact in a float. */
        private const val ID_LIMIT = 1L shl 24
        private const val NANOS_PER_MS = 1_000_000L
        private const val NANOS_PER_S = 1e9f
    }
}
