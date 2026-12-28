package dev.framebind.host

/** The animation clock in whole milliseconds. */
fun interface MsClock {
    fun nowMs(): Long
}

/**
 * The flings that Rust asked the platform's scroller to run, at most [MAX_FLINGS] at once. It asks
 * for no frames. UI thread only.
 */
class PlatformFlings(private val newScroller: () -> FlingScroller, private val clock: MsClock) {
    private val ids = IntArray(MAX_FLINGS)
    private val used = BooleanArray(MAX_FLINGS)
    private val scrollers = arrayOfNulls<FlingScroller>(MAX_FLINGS)
    /** Read just before the fling started, so never after the scroller's own start. */
    private val startMs = LongArray(MAX_FLINGS)
    /** How long before [startMs] the finger went up, in ns, or 0 when unknown. */
    private val leadNs = LongArray(MAX_FLINGS)
    private val startSpeed = FloatArray(MAX_FLINGS)
    /** In px. A report never goes below it. */
    private val lastTravelled = FloatArray(MAX_FLINGS)
    private var running = 0

    private var density = Float.NaN

    /** Slots whose scroller was made at an older density. */
    private val stale = BooleanArray(MAX_FLINGS)

    val active: Boolean
        get() = running > 0

    /**
     * Starts fling [id] at [speedPx] px/s along [axis], or restarts it when it runs. False for a
     * value out of range or when [MAX_FLINGS] run.
     *
     * [releaseNs] is the event time of the finger's `Up`, or 0. The fling counts from it: every
     * report adds the travel between the `Up` and the scroller's start. A time after the start, or
     * more than [MAX_START_LEAD_NS] before it, is ignored.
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
        // A scroller that still runs adds its old speed to the new fling.
        scroller.stop()
        scroller.fling(speedPx.toInt(), axis == AXIS_HORIZONTAL)
        return true
    }

    /**
     * A scroller keeps the density it was made with, so after a change each slot gets a new one at
     * its next [start]. A running fling keeps its own.
     */
    fun useDensity(density: Float) {
        if (density == this.density) return
        if (!this.density.isNaN()) stale.fill(true)
        this.density = density
    }

    /** Ends fling [id] where it is. An id that does not run is ignored. */
    fun stop(id: Long) {
        if (id !in 0L until ID_LIMIT) return
        val slot = slotOf(id.toInt())
        if (slot >= 0) free(slot)
    }

    fun stopAll() {
        for (slot in 0 until MAX_FLINGS) {
            if (used[slot]) free(slot)
        }
    }

    /**
     * Writes one report for each running fling to [out], as `[id, travelled px, speed px/s,
     * state]`, and returns how many. Call it in `doFrame`, where the animation clock stands still
     * at the frame's whole millisecond.
     *
     * The scroller counts in those whole milliseconds. The rest of [frameTimeNanos] is added as
     * travel at the current speed. A fling that has ended is reported once as [STATE_FINISHED] and
     * frees its slot.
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

    private fun stepInto(slot: Int, fracNs: Long, out: FloatArray, at: Int) {
        // `start` makes the scroller before it marks the slot as used.
        val scroller = checkNotNull(scrollers[slot])
        val stepped = scroller.step()
        val position = scroller.position
        val final = scroller.finalPosition
        // Rust drops an entry with a negative or non-finite value.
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
     * The travel at the start speed from the `Up` to [frameTimeNanos], for a frame that is not
     * after the scroller's start.
     */
    private fun travelBeforeStart(slot: Int, frameTimeNanos: Long): Float {
        val lead = leadNs[slot]
        if (lead == 0L) return 0f
        val sinceUpNs = frameTimeNanos - (startMs[slot] * NANOS_PER_MS - lead)
        if (sinceUpNs <= 0L) return lastTravelled[slot]
        val final = checkNotNull(scrollers[slot]).finalPosition.toFloat()
        val travelled = startSpeed[slot] * sinceUpNs.toFloat() / NANOS_PER_S
        lastTravelled[slot] = maxOf(minOf(travelled, final), lastTravelled[slot])
        return lastTravelled[slot]
    }

    /** The slot of fling [id], or -1. */
    private fun slotOf(id: Int): Int {
        for (slot in 0 until MAX_FLINGS) {
            if (used[slot] && ids[slot] == id) return slot
        }
        return -1
    }

    /** A free slot, or -1. */
    private fun freeSlot(): Int {
        for (slot in 0 until MAX_FLINGS) {
            if (!used[slot]) return slot
        }
        return -1
    }

    /** The scroller is kept for the next fling. */
    private fun free(slot: Int) {
        scrollers[slot]?.stop()
        used[slot] = false
        running--
    }

    companion object {
        /**
         * An `Up` is usually handled within 15 ms. Rust checks the same time against its frames
         * (`MAX_RELEASE_BEFORE_FRAME_NS`).
         */
        const val MAX_START_LEAD_NS = 50_000_000L

        private fun leadOf(startMs: Long, releaseNs: Long): Long {
            if (releaseNs <= 0L) return 0L
            val lead = startMs * NANOS_PER_MS - releaseNs
            return if (lead in 0L..MAX_START_LEAD_NS) lead else 0L
        }

        /** Equal to `ime::FLING_AXIS_VERTICAL` in Rust. */
        const val AXIS_VERTICAL = 0L

        /** Equal to `ime::FLING_AXIS_HORIZONTAL` in Rust. */
        const val AXIS_HORIZONTAL = 1L

        /** Equal to `MAX_HOST_FLINGS` in `framebind-core`. */
        const val MAX_FLINGS = 8

        /** Floats in one report: `[id, travelled px, speed px/s, state]`. */
        const val SAMPLE_FLOATS = 4

        /** The size of the array that [sample] writes. */
        const val MAX_SAMPLE_FLOATS = SAMPLE_FLOATS * MAX_FLINGS

        /** The fling goes on. */
        const val STATE_MOVING = 0f

        /** The fling has reached its end. */
        const val STATE_FINISHED = 1f

        /** Every whole number below it is exact in a float. */
        private const val ID_LIMIT = 1L shl 24
        private const val NANOS_PER_MS = 1_000_000L
        private const val NANOS_PER_S = 1e9f
    }
}
