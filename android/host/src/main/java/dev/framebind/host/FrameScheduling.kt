package dev.framebind.host

import android.view.MotionEvent

/**
 * What [FrameScheduling] needs to post and remove frame callbacks: Rust's vsync callback
 * (`RustBridge.nativePostVsync`, `nativeCancelVsync`) and Java's `Choreographer`.
 */
internal interface FramePoster {
    /**
     * Posts Rust's vsync callback for the next frame. True when one is posted or already waiting;
     * false when Rust cannot post, and the caller posts through Java.
     */
    fun postRust(): Boolean

    /** The posted Rust vsync callback no longer counts: it still arrives, and does nothing. */
    fun cancelRust()

    /**
     * Java's `Choreographer`: the next vsync, or this one when it is posted while the vsync's
     * input is delivered.
     */
    fun postJava()

    /** `Choreographer.postFrameCallbackDelayed`: a frame [delayMs] from now. */
    fun postJavaDelayed(delayMs: Long)

    /** Removes what [postJava] or [postJavaDelayed] posted. */
    fun removeJava()
}

/**
 * Which frame callback is posted, and the decisions that post, replace and remove it. Pure: the
 * callbacks go through [FramePoster], so the JVM tests run every branch. UI thread only.
 *
 * With [rustVsync] (API 33 and later, once Rust's vsync callback started) a frame for the next
 * vsync is posted through Rust, which keeps the wanted present time of the frame; a delayed
 * deadline callback stays on Java's choreographer, and its frame asks for no time. Rust cannot
 * remove a posted callback, so it cancels it ([FramePoster.cancelRust]) and the callback arrives
 * and does nothing.
 *
 * While a finger is down ([fingerDown]) every frame is Java's. Android delivers a finger's moves
 * in Java's `Choreographer`, at the start of its vsync, before the callbacks it runs for frames.
 * Rust's callback is another choreographer's, with no fixed order between the two: a move that
 * came after Rust's callback, or with none posted, was drawn one vsync late, and one drawn in
 * time followed by a late one left three refreshes between two frames (D-PERF-11, update of
 * 2026-12-27).
 */
internal class FrameScheduling(private val poster: FramePoster) {
    /**
     * Rust runs the vsync callbacks of this host: set once `nativeVsyncStart` succeeded, never
     * below API 33.
     */
    var rustVsync = false

    /**
     * A finger is on the screen: from the first pointer's down to the last one's up or a cancel
     * ([onTouch]). A callback of Rust's that already waits stays posted; the frame it runs asks
     * Java for the next.
     */
    private var fingerDown = false

    /** The time of the last frame that ran, on the frame clock. */
    private var lastFrameNanos = Long.MIN_VALUE

    private var frameScheduled = false

    /** The posted frame callback waits for a timer deadline rather than the next vsync. */
    private var frameDelayed = false

    /** The posted frame callback is Rust's (a vsync post), not Java's. */
    private var rustPosted = false

    /**
     * Follows the finger from a touch event's masked action. A second finger's down and up
     * (`ACTION_POINTER_DOWN`, `ACTION_POINTER_UP`) change nothing: one is still down. Called
     * before the event goes to Rust, so the frame it asks for takes the right callback.
     */
    fun onTouch(action: Int) {
        when (action) {
            MotionEvent.ACTION_DOWN -> fingerDown = true
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> fingerDown = false
        }
    }

    /**
     * Posts one frame callback for the next vsync, through Rust where [rustVsync] says so, no
     * finger is down and Rust can post, else through Java. A callback still pending here is a
     * delayed Java one: it is replaced. Nothing without a surface, or while a vsync callback
     * already waits.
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
     * Posts (or moves) one frame callback, through Java, for the next timer deadline, or removes
     * it. [delayMs] is called only when a post is possible and gives the delay in whole
     * milliseconds, or null when the UI has no deadline. A vsync callback that already waits
     * (Rust's or Java's) is left alone: its frame asks again.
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
     * A frame callback ran for the vsync at [frameTimeNanos]: nothing is posted any more. False
     * when that vsync already had its frame, which can happen where a finger's frames change
     * from Rust's callback to Java's: the caller draws nothing and asks for the next vsync.
     */
    fun onFrame(frameTimeNanos: Long): Boolean {
        frameScheduled = false
        frameDelayed = false
        rustPosted = false
        if (frameTimeNanos <= lastFrameNanos) return false
        lastFrameNanos = frameTimeNanos
        return true
    }

    /** Stops every posted callback (no surface, or the host stops drawing). */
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
