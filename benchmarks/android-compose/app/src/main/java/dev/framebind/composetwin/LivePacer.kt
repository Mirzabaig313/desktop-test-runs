package dev.framebind.composetwin

class LivePacer<T : Any> {
    var inFlight = false
        private set

    var waiting: T? = null
        private set

    fun submit(content: T): T? {
        if (inFlight) {
            waiting = content
            return null
        }
        inFlight = true
        return content
    }

    fun answered(): T? {
        val next = waiting
        waiting = null
        inFlight = next != null
        return next
    }

    fun clear() {
        waiting = null
        inFlight = false
    }
}
