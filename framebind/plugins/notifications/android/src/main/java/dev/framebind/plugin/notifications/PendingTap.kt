package dev.framebind.plugin.notifications

/** [id] 0 to 23; [place] is a u32. */
internal data class Tap(val id: Int, val place: Long) {
    companion object {
        fun of(id: Int, place: Long): Tap? =
            if (id in 0 until NoticeRequests.MAX_NOTIFICATIONS && place in 0..MAX_PLACE) {
                Tap(id, place)
            } else {
                null
            }

        private const val MAX_PLACE = 0xFFFF_FFFFL
    }
}

/**
 * Carries a tap from [NotificationTapActivity] to the app. Keeps the newest in memory until the app
 * listens and delivers each once. One per process, as a tap can come before there is a plugin. No
 * listener is called under the lock.
 */
internal class PendingTap {
    private val lock = Any()
    private var waiting: Tap? = null
    private var listener: ((Tap) -> Boolean)? = null
    private var isGiving = false

    fun tell(tap: Tap) {
        synchronized(lock) { waiting = tap }
        giveWaiting()
    }

    /**
     * [listener] returns whether it took the tap; after false it gets none until it listens again.
     */
    fun listen(listener: (Tap) -> Boolean) {
        synchronized(lock) { this.listener = listener }
        giveWaiting()
    }

    /** Unless another listener has taken its place. */
    fun unlisten(listener: (Tap) -> Boolean) {
        synchronized(lock) { if (this.listener === listener) this.listener = null }
    }

    private fun giveWaiting() {
        while (true) {
            val (tap, listener) = next() ?: return
            var isTaken = false
            try {
                isTaken = listener(tap)
            } finally {
                given(tap, listener, isTaken)
            }
        }
    }

    private fun next(): Pair<Tap, (Tap) -> Boolean>? = synchronized(lock) {
        val to = listener
        val tap = waiting
        if (isGiving || to == null || tap == null) return null
        waiting = null
        isGiving = true
        tap to to
    }

    /** Kept again if not taken, unless a newer one waits. */
    private fun given(tap: Tap, to: (Tap) -> Boolean, isTaken: Boolean) {
        synchronized(lock) {
            isGiving = false
            if (isTaken) return
            if (waiting == null) waiting = tap
            if (listener === to) listener = null
        }
    }

    companion object {
        val process = PendingTap()
    }
}
