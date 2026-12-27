package dev.framebind.plugin.notifications

/** A tap on a notification: its [id], 0 to 23, and its [place], a u32. Nothing else is known. */
internal data class Tap(val id: Int, val place: Long) {
    companion object {
        /** The two numbers as a tap, or null when one is out of its range. */
        fun of(id: Int, place: Long): Tap? =
            if (id in 0 until NoticeRequests.MAX_NOTIFICATIONS && place in 0..MAX_PLACE) {
                Tap(id, place)
            } else {
                null
            }

        /** The largest u32. */
        private const val MAX_PLACE = 0xFFFF_FFFFL
    }
}

/**
 * The way of a tap from [NotificationTapActivity] to the app. It keeps one tap, the newest, until
 * the app listens, and gives each away once. One that the app's side did not take, since its last
 * listener had just left, is kept for the next one. In memory only. One for the process
 * ([process]), since the tap can start it before there is a plugin.
 *
 * No listener runs under the lock. A tap that comes while another is given waits here, and the
 * thread that gives takes it next, so the newest is the last to go out.
 */
internal class PendingTap {
    private val lock = Any()
    private var waiting: Tap? = null
    private var listener: ((Tap) -> Boolean)? = null
    private var isGiving = false

    /** Any thread. */
    fun tell(tap: Tap) {
        synchronized(lock) { waiting = tap }
        giveWaiting()
    }

    /**
     * Any thread. [listener] gets the tap that waits and each one after it, and says whether it
     * took it. After a false it gets none until it listens again.
     */
    fun listen(listener: (Tap) -> Boolean) {
        synchronized(lock) { this.listener = listener }
        giveWaiting()
    }

    /** Any thread. A tap waits again, unless another listener has taken this one's place. */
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

    /** The waiting tap and who gets it, unless another thread gives. */
    private fun next(): Pair<Tap, (Tap) -> Boolean>? = synchronized(lock) {
        val to = listener
        val tap = waiting
        if (isGiving || to == null || tap == null) return null
        waiting = null
        isGiving = true
        tap to to
    }

    /** A tap that was not taken waits again, unless a newer one does. */
    private fun given(tap: Tap, to: (Tap) -> Boolean, isTaken: Boolean) {
        synchronized(lock) {
            isGiving = false
            if (isTaken) return
            if (waiting == null) waiting = tap
            if (listener === to) listener = null
        }
    }

    companion object {
        /** The one of the process. */
        val process = PendingTap()
    }
}
