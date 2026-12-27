package dev.framebind.host

import android.annotation.TargetApi
import android.os.Build
import android.view.Choreographer

/**
 * One frame of Java's choreographer with its present times, all on the frame clock: when the
 * vsync's frame is expected on the screen, and when the next refresh's is (0 for none known).
 */
internal fun interface TimedFrame {
    fun run(frameTimeNanos: Long, presentNanos: Long, nextPresentNanos: Long)
}

/**
 * Java's vsync callback (`Choreographer.VsyncCallback`, API 33) for the frames of a finger's
 * drag: it runs after the input of the same vsync ([FrameScheduling]) and, unlike
 * `Choreographer.FrameCallback`, has the frame's present times. Made once per activity, and
 * only on API 33 and later: older phones never load the class. A frame allocates nothing.
 */
@TargetApi(Build.VERSION_CODES.TIRAMISU)
internal class TimedVsync(private val frame: TimedFrame) : Choreographer.VsyncCallback {
    fun post() = Choreographer.getInstance().postVsyncCallback(this)

    fun remove() = Choreographer.getInstance().removeVsyncCallback(this)

    override fun onVsync(data: Choreographer.FrameData) {
        val present = data.preferredFrameTimeline.expectedPresentationTimeNanos
        val timelines = data.frameTimelines
        val next = nextPresent(present, timelines.size) {
            timelines[it].expectedPresentationTimeNanos
        }
        frame.run(data.frameTimeNanos, present, next)
    }
}

/** The earliest of [count] present times after [present], or 0 when none is later. */
internal inline fun nextPresent(present: Long, count: Int, at: (Int) -> Long): Long {
    var next = 0L
    for (i in 0 until count) {
        val time = at(i)
        if (time > present && (next == 0L || time < next)) next = time
    }
    return next
}
