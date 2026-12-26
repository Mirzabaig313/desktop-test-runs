package dev.framebind.nativetwin

/** The page stack's plain rules ([MainActivity]), for the JVM tests. */
object StackRules {
    /**
     * Whether Back belongs to the stack: while a page is above the root, even one already
     * popping (a second Back then does nothing instead of closing the app).
     */
    fun consumesBack(depth: Int): Boolean = depth > 1

    /** How much the top page at [x] dp covers the one below, 0..1, for a stack [width] dp wide. */
    fun cover(x: Float, width: Float): Float =
        if (width <= 0f) 0f else (1f - x / width).coerceIn(0f, 1f)

    /** What started a push or pop. */
    enum class Start {
        /** A tap (a button's click): counts from the touch's Up. */
        TAP,

        /** Back (the key, the system gesture's callback): carries no event time. */
        BACK,
    }

    /**
     * The time a push or pop counts from, as framebind-core's frame clock: a tap from the last
     * touch Up's time ([lastUpNanos], whatever its age, as `Ticker::start` takes the dispatch
     * time), so its first frame moves; Back from none, so its first frame steps by 0 (the
     * gallery's `App::back` sets no dispatch time).
     */
    fun since(start: Start, lastUpNanos: Long): Long =
        if (start == Start.BACK) SpringRun.NONE else lastUpNanos
}

/**
 * The last touch Up's time, kept only until that touch's click has run. A tap's push or pop
 * counts from it; a click with no Up of its own (a keyboard Enter, an accessibility click)
 * finds it cleared and steps by 0 on its first frame, as the gallery's `key_event` and
 * `accessibility_action` set no dispatch time.
 */
class LastUp {
    var nanos = SpringRun.NONE
        private set

    fun record(upNanos: Long) {
        nanos = upNanos
    }

    fun clear() {
        nanos = SpringRun.NONE
    }

    fun since(start: StackRules.Start): Long = StackRules.since(start, nanos)
}
