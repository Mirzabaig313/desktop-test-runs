package dev.framebind.nativetwin

/**
 * The frame logic of [SpringDriver], with no `Choreographer` so the JVM tests can run it: when
 * a spring starts, how far each frame steps it, and whether to ask for another frame.
 *
 * Timing as framebind-core's frame clock (animation/mod.rs): a motion started while an input event
 * is handled counts from that event's time, so its first frame already moves; started with no
 * event ([NONE]) its first frame steps by 0. A frame time before the previous one steps by 0,
 * and a step is at most 64 ms.
 */
class SpringRun(
    val spring: Spring,
    private val onFrame: (Spring) -> Unit,
    private val onSettled: () -> Unit,
) {
    var running = false
        private set
    private var lastNanos = NONE

    /**
     * Starts it, counting from [sinceNanos] (or [NONE]). Returns whether a frame must be asked
     * for.
     */
    fun start(sinceNanos: Long): Boolean {
        if (running) return false
        running = true
        lastNanos = sinceNanos
        return true
    }

    /** Stops it where it is, without `onSettled`. Returns whether it was running. */
    fun cancel(): Boolean {
        if (!running) return false
        running = false
        return true
    }

    /** One frame at [frameTimeNanos]. Returns whether another frame is wanted. */
    fun frame(frameTimeNanos: Long): Boolean {
        if (!running) return false
        val dt =
            if (lastNanos == NONE) 0L else (frameTimeNanos - lastNanos).coerceIn(0L, MAX_STEP_NS)
        lastNanos = frameTimeNanos
        val moving = spring.step(dt / 1e9f)
        onFrame(spring)
        // onFrame may have cancelled it (a swipe that committed): no further frame then.
        if (!running) return false
        if (moving) return true
        running = false
        onSettled()
        return false
    }

    companion object {
        /** No start time: the first frame steps by 0. */
        const val NONE = Long.MIN_VALUE
        const val MAX_STEP_NS = 64_000_000L
    }
}
