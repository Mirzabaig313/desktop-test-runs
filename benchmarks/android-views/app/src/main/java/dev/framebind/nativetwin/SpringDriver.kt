package dev.framebind.nativetwin

import android.view.Choreographer

class SpringDriver(
    spring: Spring,
    onFrame: (Spring) -> Unit,
    onSettled: () -> Unit = {},
) : Choreographer.FrameCallback {
    private val run = SpringRun(spring, onFrame, onSettled)
    private val choreographer = Choreographer.getInstance()

    val spring: Spring get() = run.spring
    val running: Boolean get() = run.running

    fun start(sinceNanos: Long) {
        if (run.start(sinceNanos)) choreographer.postFrameCallback(this)
    }

    fun cancel() {
        if (run.cancel()) choreographer.removeFrameCallback(this)
    }

    override fun doFrame(frameTimeNanos: Long) {
        if (run.frame(frameTimeNanos)) choreographer.postFrameCallback(this)
    }
}
