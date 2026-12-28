package dev.framebind.nativetwin

class SpringRun(
    val spring: Spring,
    private val onFrame: (Spring) -> Unit,
    private val onSettled: () -> Unit,
) {
    var running = false
        private set
    private var lastNanos = NONE

    fun start(sinceNanos: Long): Boolean {
        if (running) return false
        running = true
        lastNanos = sinceNanos
        return true
    }

    fun cancel(): Boolean {
        if (!running) return false
        running = false
        return true
    }

    fun frame(frameTimeNanos: Long): Boolean {
        if (!running) return false
        val dt =
            if (lastNanos == NONE) 0L else (frameTimeNanos - lastNanos).coerceIn(0L, MAX_STEP_NS)
        lastNanos = frameTimeNanos
        val moving = spring.step(dt / 1e9f)
        onFrame(spring)
        if (!running) return false
        if (moving) return true
        running = false
        onSettled()
        return false
    }

    companion object {
        const val NONE = Long.MIN_VALUE
        const val MAX_STEP_NS = 64_000_000L
    }
}
