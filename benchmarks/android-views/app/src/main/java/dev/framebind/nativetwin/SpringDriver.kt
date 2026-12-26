package dev.framebind.nativetwin

import android.view.Choreographer

/**
 * Runs a [Spring] on the display's frames: one `Choreographer` frame callback per frame while
 * it moves, none once it settles or is cancelled (no frame at rest). The logic is [SpringRun];
 * [onFrame] applies the position (a render property such as `translationX`: no layout) and
 * [onSettled] runs once when it stops. Nothing is allocated per frame.
 */
class SpringDriver(
    spring: Spring,
    onFrame: (Spring) -> Unit,
    onSettled: () -> Unit = {},
) : Choreographer.FrameCallback {
    private val run = SpringRun(spring, onFrame, onSettled)
    private val choreographer = Choreographer.getInstance()

    val spring: Spring get() = run.spring
    val running: Boolean get() = run.running

    /**
     * Starts it (or keeps it running) towards the spring's current target, counting from
     * [sinceNanos]: the time of the input event that started it (`MotionEvent.getEventTime`
     * in ns, the clock `Choreographer` uses), or [SpringRun.NONE].
     */
    fun start(sinceNanos: Long) {
        if (run.start(sinceNanos)) choreographer.postFrameCallback(this)
    }

    /** Stops it where it is, without `onSettled`. */
    fun cancel() {
        if (run.cancel()) choreographer.removeFrameCallback(this)
    }

    override fun doFrame(frameTimeNanos: Long) {
        if (run.frame(frameTimeNanos)) choreographer.postFrameCallback(this)
    }
}
