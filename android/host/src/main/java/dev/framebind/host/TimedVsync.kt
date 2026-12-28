package dev.framebind.host

import android.annotation.TargetApi
import android.os.Build
import android.view.Choreographer

/**
 * A frame of Java's choreographer: when it is expected on the screen, and when the refresh after it
 * is, or 0 when unknown. All times are on the frame clock.
 */
internal fun interface TimedFrame {
    fun run(frameTimeNanos: Long, presentNanos: Long, nextPresentNanos: Long)
}

/**
 * Runs frames while a finger is down ([FrameScheduling]). Unlike `Choreographer.FrameCallback` it
 * gets the present times. API 33 and later only, since older phones cannot load the class.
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

/** The earliest of [count] present times after [present], or 0. */
internal inline fun nextPresent(present: Long, count: Int, at: (Int) -> Long): Long {
    var next = 0L
    for (i in 0 until count) {
        val time = at(i)
        if (time > present && (next == 0L || time < next)) next = time
    }
    return next
}
