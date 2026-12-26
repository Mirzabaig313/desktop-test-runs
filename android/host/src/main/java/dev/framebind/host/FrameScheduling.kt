package dev.framebind.host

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

    /** `Choreographer.postFrameCallback`: the next vsync. */
    fun postJava()

    /** `Choreographer.postFrameCallbackDelayed`: a frame [delayMs] from now. */
    fun postJavaDelayed(delayMs: Long)

    /** `Choreographer.removeFrameCallback`. */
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
 */
internal class FrameScheduling(private val poster: FramePoster) {
    /**
     * Rust runs the vsync callbacks of this host: set once `nativeVsyncStart` succeeded, never
     * below API 33.
     */
    var rustVsync = false

    private var frameScheduled = false

    /** The posted frame callback waits for a timer deadline rather than the next vsync. */
    private var frameDelayed = false

    /** The posted frame callback is Rust's (a vsync post), not Java's. */
    private var rustPosted = false

    /**
     * Posts one frame callback for the next vsync, through Rust where [rustVsync] says so and
     * Rust can post, else through Java. A callback still pending here is a delayed Java one: it
     * is replaced. Nothing without a surface, or while a vsync callback already waits.
     */
    fun requestFrame(hasSurface: Boolean) {
        if (!hasSurface || (frameScheduled && !frameDelayed)) return
        if (frameScheduled) poster.removeJava()
        frameScheduled = true
        frameDelayed = false
        if (rustVsync && poster.postRust()) {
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

    /** A frame callback ran: nothing is posted any more. */
    fun onFrame() {
        frameScheduled = false
        frameDelayed = false
        rustPosted = false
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
