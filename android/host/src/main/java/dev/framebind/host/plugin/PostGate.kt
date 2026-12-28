package dev.framebind.host.plugin

import android.os.Process
import android.os.SystemClock
import kotlin.concurrent.thread
import kotlin.math.ceil

/** A post on its way through [PostGate]. */
interface GatedPost {
    /** Any thread. True when nobody wants the post any more. It then waits no longer. */
    fun isMoot(): Boolean

    /**
     * Posts, on the caller's thread or later on the gate's. [waitedMs] is the time since it was
     * given to the gate. False when nothing was posted.
     */
    fun post(waitedMs: Long): Boolean

    /** Runs on the same thread right after [post], unless that threw. */
    fun ended()
}

interface GateTime {
    /** The time since the phone started, in ms. */
    fun nowMs(): Long

    fun sleep(ms: Long)
}

private object PhoneTime : GateTime {
    override fun nowMs() = SystemClock.elapsedRealtime()

    override fun sleep(ms: Long) = Thread.sleep(ms)
}

/**
 * Spaces the notifications of a process, for all plugins that post.
 *
 * Android silently drops updates while it estimates that the app posts more than 5 a second. New
 * notifications count too, though only updates are dropped. The gate keeps to 4 a second.
 *
 * A post goes out at once when that rate allows it. After ten quiet seconds seven can. Otherwise it
 * waits its turn, at most [MIN_GAP_MS] for each one before it and for itself, and the thread
 * [THREAD_NAME] posts it while the caller goes on. The thread exists only while something waits.
 *
 * It does not see what the app posts itself or from another process. A post that hangs in Android
 * holds up the ones after it.
 *
 * Use [process]. Another gate is for tests only, since Android counts for the whole app.
 */
class PostGate(
    private val time: GateTime,
    startedMs: Long,
    private val startThread: (() -> Unit) -> Unit = { work ->
        thread(isDaemon = true, name = THREAD_NAME, block = work)
    },
) {
    private class Waiting(val post: GatedPost, val sinceMs: Long)

    private val lock = Any()
    private val pace = PostPace(startedMs)
    private val waiting = ArrayList<Waiting>()

    /** A thread posts or waits to, and takes what comes meanwhile. */
    private var isAtWork = false

    /**
     * Not on the main thread. Makes [post], now or later. What it throws on this thread is thrown
     * here.
     *
     * @throws IllegalStateException when [MAX_WAITING_POSTS] already wait.
     */
    fun enter(post: GatedPost) {
        val new = Waiting(post, time.nowMs())
        val isFree = synchronized(lock) {
            val isFree = !isAtWork && waiting.isEmpty() && pace.waitMs(new.sinceMs) == 0L
            if (!isFree) {
                check(waiting.size < MAX_WAITING_POSTS) { "too many notifications wait" }
                waiting += new
            }
            if (isAtWork) return
            isAtWork = true
            isFree
        }
        if (!isFree) return goOn()
        try {
            make(new)
        } finally {
            goOn()
        }
    }

    private fun make(next: Waiting) {
        var isPosted = true
        try {
            isPosted = next.post.post(time.nowMs() - next.sinceMs)
        } finally {
            // One that threw may have reached Android.
            if (isPosted) synchronized(lock) { pace.posted(time.nowMs()) }
        }
        next.post.ended()
    }

    /** A thread takes over what waits. */
    private fun goOn() {
        synchronized(lock) {
            if (waiting.isEmpty()) {
                isAtWork = false
                return
            }
        }
        var hasStarted = false
        try {
            startThread(::makeAll)
            hasStarted = true
        } finally {
            // The next post tries again.
            if (!hasStarted) synchronized(lock) { isAtWork = false }
        }
    }

    private fun makeAll() {
        var isDone = false
        try {
            while (!isDone) {
                val next = next()
                if (next != null) make(next)
                isDone = next == null && synchronized(lock) {
                    waiting.isEmpty().also { if (it) isAtWork = false }
                }
            }
        } finally {
            if (!isDone) goOn()
        }
    }

    /** The next post, after a wait for its time. Null when none waits. */
    private fun next(): Waiting? {
        while (true) {
            val all = synchronized(lock) { waiting.toList() }
            // With no lock held, since this runs the plugin's code.
            val moot = all.firstOrNull { it.post.isMoot() }
            val waitMs = synchronized(lock) {
                if (moot != null || all.isEmpty()) 0 else pace.waitMs(time.nowMs())
            }
            if (waitMs == 0L) {
                val next = moot ?: all.firstOrNull() ?: return null
                synchronized(lock) { waiting -= next }
                return next
            }
            time.sleep(waitMs)
        }
    }

    companion object {
        /** Four posts a second. */
        const val MIN_GAP_MS = 250L

        const val MAX_WAITING_POSTS = 64

        const val THREAD_NAME = "framebind-notification-post"

        /** The app's one gate. */
        val process: PostGate by lazy { PostGate(PhoneTime, Process.getStartElapsedRealtime()) }
    }
}

/**
 * Computes Android's own estimate, `gap = 0.7 * gap + 0.3 * time since the last post`, and lets a
 * post through while the gap stays at [PostGate.MIN_GAP_MS] or more. Android's limit is 200 ms. The
 * rest is a reserve, needed most up to Android 14:
 * - A call can reach Android's service some ms later than the one before it.
 * - Up to Android 14 a post counts only once it is on the screen, up to 200 ms later.
 * - Up to Android 14 the summary that Android adds to a group counts too, and the past weighs 0.8.
 *
 * It starts as if an earlier process had posted at the limit until [startedMs], since Android keeps
 * counting. One thread at a time.
 */
private class PostPace(startedMs: Long) {
    private var gapMs = PostGate.MIN_GAP_MS.toDouble()
    private var lastMs = startedMs

    fun waitMs(nowMs: Long): Long {
        val sinceMs = (PostGate.MIN_GAP_MS - PAST * gapMs) / (1 - PAST)
        return maxOf(ceil(sinceMs - ROUNDING_MS).toLong() - (nowMs - lastMs), 0)
    }

    fun posted(nowMs: Long) {
        gapMs = PAST * gapMs + (1 - PAST) * (nowMs - lastMs)
        lastMs = nowMs
    }

    private companion object {
        /** The weight of the previous estimate. */
        const val PAST = 0.7

        /** Keeps rounding errors from adding 1 ms to a wait. */
        const val ROUNDING_MS = 0.001
    }
}
