package dev.framebind.nativetwin

object StackRules {
    fun consumesBack(depth: Int): Boolean = depth > 1

    fun cover(x: Float, width: Float): Float =
        if (width <= 0f) 0f else (1f - x / width).coerceIn(0f, 1f)

    enum class Start {
        TAP,

        BACK,
    }

    fun since(start: Start, lastUpNanos: Long): Long =
        if (start == Start.BACK) SpringRun.NONE else lastUpNanos
}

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
