package dev.framebind.host

internal interface ClipboardAccess {
    /** Null when no clip is set, or when the app has no focus and cannot read the clipboard. */
    fun readTimestamp(): Long?

    /** Works without the focus. Some phones ignore a clear from the background without an error. */
    fun clear()
}

/** One alarm: a new [set] replaces it. */
internal interface ClearAlarm {
    /**
     * Due at [atElapsedMs] on `SystemClock.elapsedRealtime`. The alarm carries the clip's
     * timestamp, so that a process started by it knows the clip.
     */
    fun set(atElapsedMs: Long, timestamp: Long)

    fun cancel()
}

/**
 * Decides when a sensitive clip is cleared. UI thread only.
 *
 * A clip is ours when it has the timestamp that was read after our copy. Without the focus the
 * timestamp cannot be read, and the clear is blind. It may then remove something that the user
 * copied elsewhere since, or be ignored by the system. The clip therefore stays pending until a
 * read with the focus has checked it.
 */
internal class ClipClearPolicy(
    private val clipboard: ClipboardAccess,
    private val alarm: ClearAlarm,
    private val elapsedRealtimeMs: () -> Long,
    private val clearAfterMs: Long,
) {
    /** The copy's serial, or [NONE] while no sensitive clip waits. */
    private var serial = NONE
    private var timestamp = 0L
    private var copiedAt = 0L

    /**
     * The timestamp of the clip that this process stopped waiting for last. A late alarm for it has
     * nothing to clear.
     */
    private var lastEnded = 0L

    /**
     * The clipboard took a copy. [timestamp] is 0 when the system did not give one back. A plain
     * copy replaced any earlier clip, so nothing waits any more, and an alarm left by a process
     * that died is cancelled too.
     */
    fun copyTaken(sensitive: Boolean, serial: Long, timestamp: Long) {
        if (sensitive) {
            copied(serial, if (timestamp > 0L) timestamp else UNSTAMPED)
        } else {
            if (this.serial != NONE) stopWaiting(this.timestamp) else alarm.cancel()
        }
    }

    fun copied(serial: Long, timestamp: Long) {
        this.serial = serial
        this.timestamp = timestamp
        copiedAt = elapsedRealtimeMs()
        alarm.set(copiedAt + clearAfterMs, timestamp)
    }

    /** Clears the clip of the copy with [serial]. */
    fun clearIfOurs(serial: Long) {
        if (serial == NONE || serial != this.serial) return
        clearClip(timestamp, clipboard.readTimestamp())
    }

    /**
     * Clears the pending clip once its time has passed. Without the focus ([windowFocused] false)
     * an unreadable clipboard waits for the focus. With it, null means that no clip is set.
     *
     * Doze can delay the alarm, so an app that is resumed without the focus, as in split screen,
     * may keep an expired clip for longer.
     */
    fun clearExpired(windowFocused: Boolean) {
        if (serial == NONE || elapsedRealtimeMs() - copiedAt < clearAfterMs) return
        val current = clipboard.readTimestamp()
        when {
            current != null -> clearClip(timestamp, current)
            windowFocused -> stopWaiting(timestamp)
        }
    }

    /**
     * The alarm fired, possibly in a process started for it. Ignored when a later copy waits, or
     * when this process already ended that clip. In a new process a blind clear that the system
     * ignores is not tried again.
     */
    fun clearFromAlarm(timestamp: Long) {
        if (timestamp <= 0L && timestamp != UNSTAMPED) return
        if (serial != NONE && this.timestamp != timestamp) return
        if (serial == NONE && timestamp == lastEnded) return
        clearClip(timestamp, clipboard.readTimestamp())
    }

    /**
     * Clears the clipboard unless [current], the timestamp read now, shows another clip. Null is a
     * blind clear, after which a clip that can be checked later stays pending.
     */
    private fun clearClip(timestamp: Long, current: Long?) {
        if (current == null || timestamp == UNSTAMPED || current == timestamp) clipboard.clear()
        if (current == null && recheckable(timestamp)) alarm.cancel() else stopWaiting(timestamp)
    }

    /** Whether a later read with the focus can recognise the clip. */
    private fun recheckable(timestamp: Long): Boolean =
        serial != NONE && timestamp > 0L && timestamp == this.timestamp

    private fun stopWaiting(timestamp: Long) {
        lastEnded = timestamp
        serial = NONE
        this.timestamp = 0L
        alarm.cancel()
    }

    companion object {
        /** Copy serials start at 1. */
        private const val NONE = -1L

        /** A sensitive clip whose timestamp could not be read back. Real ones are positive. */
        private const val UNSTAMPED = -1L

        /** The first API level that hides a marked clip from previews. */
        private const val SENSITIVE_CLIP_API = 33

        /**
         * Below API 33 nothing keeps a secret out of the clipboard's history, so a sensitive copy
         * is refused.
         */
        fun copyAllowed(sensitive: Boolean, apiLevel: Int): Boolean =
            !sensitive || apiLevel >= SENSITIVE_CLIP_API
    }
}
