package dev.framebind.host

import android.view.MotionEvent

internal interface FramePoster {
    /** False when Rust cannot post and the caller has to use Java. */
    fun postRust(): Boolean

    /** Rust's callback cannot be removed. It still arrives, and does nothing. */
    fun cancelRust()

    /** Runs at the next vsync, or at this one when called while its input is delivered. */
    fun postJava()

    fun postJavaDelayed(delayMs: Long)

    /** Removes what [postJava] or [postJavaDelayed] posted. */
    fun removeJava()
}

/**
 * Decides which frame callback is posted, replaced and removed. UI thread only.
 *
 * The next vsync's frame goes through Rust, where that works, because Rust keeps the frame's
 * present time. Delayed callbacks go through Java.
 *
 * While a finger is down every frame is Java's. Android delivers a finger's moves in Java's
 * `Choreographer`, before its frame callbacks. Rust's callback belongs to another choreographer and
 * may run before the move, which is then drawn one vsync late.
 */
internal class FrameScheduling(private val poster: FramePoster) {
    /** Set once `nativeVsyncStart` succeeded, never below API 33. */
    var rustVsync = false

    /** From the first pointer's down to the last one's up, or a cancel. */
    private var fingerDown = false

    /** On the frame clock. */
    private var lastFrameNanos = Long.MIN_VALUE

    private var frameScheduled = false

    /** The posted callback waits for a timer and not for the next vsync. */
    private var frameDelayed = false

    private var rustPosted = false

    /**
     * Call before the event goes to Rust, so that the frame it asks for takes the right callback.
     */
    fun onTouch(action: Int) {
        when (action) {
            MotionEvent.ACTION_DOWN -> fingerDown = true
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> fingerDown = false
        }
    }

    /**
     * Posts one callback for the next vsync, in place of a delayed one. Does nothing without a
     * surface or when one already waits.
     */
    fun requestFrame(hasSurface: Boolean) {
        if (!hasSurface || (frameScheduled && !frameDelayed)) return
        if (frameScheduled) poster.removeJava()
        frameScheduled = true
        frameDelayed = false
        if (rustVsync && !fingerDown && poster.postRust()) {
            rustPosted = true
        } else {
            poster.postJava()
        }
    }

    /**
     * Posts or moves the delayed callback for the UI's next timer. [delayMs] gives null when there
     * is none, which removes it. A vsync callback that already waits stays, since its frame asks
     * again.
     */
    fun requestDeadlineFrame(hasHost: Boolean, hasSurface: Boolean, delayMs: () -> Long?) {
        if (!hasHost || !hasSurface || (frameScheduled && !frameDelayed)) return
        val delay = delayMs()
        if (frameScheduled) {
            poster.removeJava()
            frameScheduled = false
        }
        if (delay == null) return
        frameScheduled = true
        frameDelayed = true
        poster.postJavaDelayed(delay)
    }

    /**
     * Call when a callback ran. False when this vsync already had its frame, which can happen when
     * a finger goes down and the frames change from Rust to Java. Draw nothing then, and ask for
     * the next one.
     */
    fun onFrame(frameTimeNanos: Long): Boolean {
        frameScheduled = false
        frameDelayed = false
        rustPosted = false
        if (frameTimeNanos <= lastFrameNanos) return false
        lastFrameNanos = frameTimeNanos
        return true
    }

    /** Stops every posted callback. */
    fun stop() {
        if (rustPosted) {
            poster.cancelRust()
            rustPosted = false
        }
        if (frameScheduled) {
            poster.removeJava()
            frameScheduled = false
            frameDelayed = false
        }
    }
}
