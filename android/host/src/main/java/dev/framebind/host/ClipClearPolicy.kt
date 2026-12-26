package dev.framebind.host

/** What [ClipClearPolicy] needs from the system clipboard. */
internal interface ClipboardAccess {
    /**
     * The clip's `ClipDescription.getTimestamp()`, or null when the clipboard cannot be read
     * now: Android answers null to an app without input focus, and also when no clip is set.
     */
    fun readTimestamp(): Long?

    /**
     * `ClipboardManager.clearPrimaryClip()`, which needs no focus. The system may drop it
     * without an error (a phone that limits clipboard writes to the foreground does, from the
     * background), so a call is no proof that the clip is gone.
     */
    fun clear()
}

/** What [ClipClearPolicy] needs from the alarm service: one alarm, so a `set` replaces it. */
internal interface ClearAlarm {
    /**
     * Replaces the pending alarm: due at `atElapsedMs` (`SystemClock.elapsedRealtime`), it
     * carries the clip's timestamp, which is not secret, so a process started fresh by the
     * alarm still knows the clip.
     */
    fun set(atElapsedMs: Long, timestamp: Long)

    /** Cancels the pending alarm, if there is one. */
    fun cancel()
}

/**
 * When a sensitive clip is cleared, and the state that decides it. Pure: the clipboard, the
 * alarm and the clock come in through the two interfaces and [elapsedRealtimeMs], so the JVM
 * tests run every branch. UI thread only (the alarm's receiver runs there too).
 *
 * A clip is ours when its timestamp is the one read after our copy. A clear that can read the
 * clipboard clears only our clip; one that cannot (no input focus: the app is in the
 * background) clears blindly, because waiting for a return is what this class replaces. A
 * blind clear may remove something the user copied elsewhere after the secret, and it may be
 * refused by the system without an error, so a clip this process holds stays pending after
 * it and the next [clearExpired] with focus checks the clipboard. Copying something plain in
 * this app ends the wait at once ([copyTaken]), so it is never cleared.
 */
internal class ClipClearPolicy(
    private val clipboard: ClipboardAccess,
    private val alarm: ClearAlarm,
    private val elapsedRealtimeMs: () -> Long,
    private val clearAfterMs: Long,
) {
    /** The copy's serial, or [NONE] when no sensitive clip waits to be cleared. */
    private var serial = NONE
    private var timestamp = 0L
    private var copiedAt = 0L

    /**
     * The timestamp of the clip this process last stopped waiting for (cleared, found gone,
     * or replaced): an alarm that carries it came late and has nothing to clear. Without it
     * "nothing pending" could not tell a fresh process from one that already cleared.
     */
    private var lastEnded = 0L

    /**
     * A copy the clipboard took. A sensitive one waits to be cleared, with the clip's
     * `timestamp`, or 0 when the system did not give one back: the clear is then blind, as
     * the accepted design allows. A plain one replaced whatever clip came before, ours
     * included, so nothing waits any more and the alarm goes, also one a process that died
     * left behind.
     */
    fun copyTaken(sensitive: Boolean, serial: Long, timestamp: Long) {
        if (sensitive) {
            copied(serial, if (timestamp > 0L) timestamp else UNSTAMPED)
        } else {
            if (this.serial != NONE) stopWaiting(this.timestamp) else alarm.cancel()
        }
    }

    /** A sensitive clip with `timestamp` was copied: remember it and replace the alarm. */
    fun copied(serial: Long, timestamp: Long) {
        this.serial = serial
        this.timestamp = timestamp
        copiedAt = elapsedRealtimeMs()
        alarm.set(copiedAt + clearAfterMs, timestamp)
    }

    /** The clear Rust asks for and the 60 s handler runs: clears the copy with `serial`. */
    fun clearIfOurs(serial: Long) {
        if (serial == NONE || serial != this.serial) return
        clearClip(timestamp, clipboard.readTimestamp())
    }

    /**
     * On resume and window focus: clears the pending clip once its time passed, when the
     * clipboard can be read. `windowFocused` is true from the focus callback, where a null
     * read means no clip is set (nothing is left to clear), and false on resume, which comes
     * before the window has the focus: an unreadable clipboard there waits for the focus
     * that follows, which checks the timestamp. The alarm is the backstop, and Doze can delay
     * it, so a resumed app without focus (a dialog, split screen) may keep an expired clip
     * until then.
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
     * The alarm fired, possibly in a process started for it, so `timestamp` comes from the
     * intent. Ignored when it is not a timestamp, when a later copy of this process owns the
     * clipboard (its own alarm replaced this one), or when this process already ended that
     * clip. A process that holds the clip keeps it pending after a blind clear (see
     * [clearClip]); a process the alarm started holds nothing, so a blind clear it makes that
     * the system refuses leaves the clip on the clipboard, and no later return clears it.
     */
    fun clearFromAlarm(timestamp: Long) {
        if (timestamp <= 0L && timestamp != UNSTAMPED) return
        if (serial != NONE && this.timestamp != timestamp) return
        if (serial == NONE && timestamp == lastEnded) return
        clearClip(timestamp, clipboard.readTimestamp())
    }

    /**
     * Clears the clipboard unless `current`, the timestamp read now, shows another clip (a
     * null read is blind: it clears). An [UNSTAMPED] clip cannot be told from another, so it
     * is cleared. Then stops waiting for the clip, except after a blind clear of a clip this
     * process still holds: the system may have refused it without an error (a phone that
     * limits clipboard writes to the foreground does), and a blind call cannot tell. That
     * clip stays pending with its timestamp, the alarm goes, and the next [clearExpired] with
     * focus reads the clipboard: our clip is cleared again, anything else ends the wait.
     */
    private fun clearClip(timestamp: Long, current: Long?) {
        if (current == null || timestamp == UNSTAMPED || current == timestamp) clipboard.clear()
        if (current == null && recheckable(timestamp)) alarm.cancel() else stopWaiting(timestamp)
    }

    /**
     * Whether a focused read can later recognise the pending clip: this process holds it and
     * has its timestamp. An [UNSTAMPED] clip is not, since the read could not tell it from
     * another app's clip, and a fresh process, started by the alarm, holds none.
     */
    private fun recheckable(timestamp: Long): Boolean =
        serial != NONE && timestamp > 0L && timestamp == this.timestamp

    private fun stopWaiting(timestamp: Long) {
        lastEnded = timestamp
        serial = NONE
        this.timestamp = 0L
        alarm.cancel()
    }

    companion object {
        /** No sensitive clip waiting to be cleared. Copy serials start at 1. */
        private const val NONE = -1L

        /**
         * The timestamp of a sensitive clip whose timestamp could not be read back; the alarm
         * carries it too. Real timestamps are positive.
         */
        private const val UNSTAMPED = -1L

        /** The first API level that hides a marked clip from previews, and the one we mark. */
        private const val SENSITIVE_CLIP_API = 33

        /**
         * Whether the host takes a copy. Below API 33 a sensitive copy is refused: nothing
         * there keeps a revealed secret out of clipboard history, and the host answers it as
         * it answers a clip too large for the system. A plain copy is always allowed.
         */
        fun copyAllowed(sensitive: Boolean, apiLevel: Int): Boolean =
            !sensitive || apiLevel >= SENSITIVE_CLIP_API
    }
}
