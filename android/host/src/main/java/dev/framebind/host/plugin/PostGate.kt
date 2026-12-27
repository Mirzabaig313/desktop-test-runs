package dev.framebind.host.plugin

import android.os.Process
import android.os.SystemClock
import kotlin.concurrent.thread
import kotlin.math.ceil

/** One post on its way through [PostGate]. */
interface GatedPost {
    /** Any thread, with nothing held. Whether nobody wants it any more: it then waits no longer. */
    fun isMoot(): Boolean

    /**
     * On the caller's thread, or later on the gate's. Posts, [waitedMs] after it was given to the
     * gate. False when it posted nothing, so that it takes no place.
     */
    fun post(waitedMs: Long): Boolean

    /** The same thread, right after [post], unless that threw. */
    fun ended()
}

/** The time as [PostGate] takes it, behind an interface for the JVM tests. Any thread. */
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
 * The one way of a process's notifications to Android, for every plugin that posts: it spaces them,
 * so that Android drops none.
 *
 * Android drops an update without a word while its estimate of the app's rate is over 5 a second.
 * The service counts every post of the app that it takes, a new one too, though it drops updates
 * alone (`NotificationManagerService.checkDisqualifyingFeatures`, android-11.0.0_r1 to
 * android-16.0.0_r4). From Android 16 QPR2 the client has an estimate of its own over the updates
 * of one manager, which is never the higher one. [PostPace] keeps the service's estimate at 4 a
 * second or less, and says what the rest is for.
 *
 * **The rule.** A post goes at once, on the thread that brings it, when the estimate allows it and
 * nothing waits. Else it waits in the order it came, and the thread [THREAD_NAME] posts it, one at
 * a time: at most [MIN_GAP_MS] for each one before it and for itself. After ten quiet seconds seven
 * pass at once. The one that brought it goes on meanwhile, so nothing that it has to do next waits,
 * and the thread is there only while a post waits. What is moot ([GatedPost.isMoot]) is ended
 * without a place, at most [MIN_GAP_MS] later.
 *
 * A limit: it knows nothing of what the app posts by itself or from another process. A post that
 * hangs in Android holds up the ones after it.
 *
 * Tests make a gate of their own; an app has [process] alone, since Android counts for the app.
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

    /** Whether a thread posts, or waits to: it takes what comes meanwhile. */
    private var isAtWork = false

    /**
     * Not on the main thread. Has [post] made, now or later. What it throws on this thread is
     * thrown here.
     * @throws IllegalStateException when [MAX_WAITING_POSTS] wait already.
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
            // One that threw may have reached the service.
            if (isPosted) synchronized(lock) { pace.posted(time.nowMs()) }
        }
        next.post.ended()
    }

    /** By the one at work, as it ends: a thread takes over what waits. */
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

    /** The thread [THREAD_NAME]. */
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

    /** What to make now, after a wait for it; null when there may be nothing. */
    private fun next(): Waiting? {
        while (true) {
            val all = synchronized(lock) { waiting.toList() }
            // Asked with no lock held: it is the plugin's code.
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
        /** The longest a post waits once it is the next one: 4 a second. */
        const val MIN_GAP_MS = 250L

        /** The most posts that wait: more than two activities' plugins have on their way. */
        const val MAX_WAITING_POSTS = 64

        /** The thread that makes the posts that wait. */
        const val THREAD_NAME = "framebind-notification-post"

        /** The app's one gate. */
        val process: PostGate by lazy { PostGate(PhoneTime, Process.getStartElapsedRealtime()) }
    }
}

/**
 * How soon the next post may go. It computes what Android does: `gap = 0.7 * gap + 0.3 * time since
 * the last one` (`RateEstimator.java`), and lets a post through once that is at
 * [PostGate.MIN_GAP_MS] or more. Up to Android 14 the past counts 0.8: whatever keeps the first
 * estimate at 250 ms keeps that one there too, since it falls more slowly in a burst. Android's
 * limit is a gap of 200 ms. The 50 ms between are for what differs there:
 *
 * - a call reaches the service some ms later than the one before it did;
 * - up to Android 14 a post counts only when it is on the screen, up to 200 ms after the call, so
 *   the next one can be measured with a time near 0: 0.8 of 250 ms is still 200 ms;
 * - up to Android 14 the summary that Android adds to a group counts too.
 *
 * It begins as if an earlier process had posted at the limit until [startedMs], since the service
 * goes on counting. One thread at a time.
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
        /** How much of the estimate is the one before it. */
        const val PAST = 0.7

        /** Keeps a last digit of the arithmetic from making a wait 1 ms longer. */
        const val ROUNDING_MS = 0.001
    }
}
