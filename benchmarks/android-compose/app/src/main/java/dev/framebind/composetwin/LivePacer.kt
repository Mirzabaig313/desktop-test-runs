package dev.framebind.composetwin

/**
 * The pacing of one live update's shows, as plain values with no clock: one show in flight and the
 * latest content waiting. The caller posts what [submit] and [answered] return, and calls
 * [answered] when the update interval after a post has passed. Not thread-safe: the caller owns
 * it on one thread.
 */
class LivePacer<T : Any> {
    /** Whether a show was posted and its interval has not passed. */
    var inFlight = false
        private set

    /** The latest content held back while a show is in flight. */
    var waiting: T? = null
        private set

    /** The content to post now, or null when it waits behind the show in flight. */
    fun submit(content: T): T? {
        if (inFlight) {
            waiting = content
            return null
        }
        inFlight = true
        return content
    }

    /** The interval passed: the waiting content to post now, or null when there is none. */
    fun answered(): T? {
        val next = waiting
        waiting = null
        inFlight = next != null
        return next
    }

    /** The live update ended: drops what waits and forgets the show in flight. */
    fun clear() {
        waiting = null
        inFlight = false
    }
}
