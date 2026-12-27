package dev.framebind.host

import android.view.MotionEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Which frame callback [FrameScheduling] posts, cancels and removes, through a fake poster: the
 * JVM has no `Choreographer`, and nothing here loads `RustBridge`.
 */
class FrameSchedulingTest {
    private class FakePoster(var rustCanPost: Boolean = true) : FramePoster {
        /** What was asked of the poster, in order. */
        val calls = mutableListOf<String>()

        override fun postRust(): Boolean {
            calls += "postRust"
            return rustCanPost
        }

        override fun cancelRust() {
            calls += "cancelRust"
        }

        override fun postJava() {
            calls += "postJava"
        }

        override fun postJavaDelayed(delayMs: Long) {
            calls += "postJavaDelayed($delayMs)"
        }

        override fun removeJava() {
            calls += "removeJava"
        }
    }

    private fun scheduling(rust: Boolean, poster: FakePoster) =
        FrameScheduling(poster).also { it.rustVsync = rust }

    @Test
    fun aFramePostsThroughRustWhenRustRunsTheVsync() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(hasSurface = true)
        assertEquals(listOf("postRust"), poster.calls)
    }

    @Test
    fun aSecondRequestWhileTheVsyncPostWaitsPostsNothing() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(true)
        frames.requestFrame(true)
        assertEquals(listOf("postRust"), poster.calls)
    }

    @Test
    fun aFramePostsThroughJavaWhenRustCannotPost() {
        val poster = FakePoster(rustCanPost = false)
        val frames = scheduling(true, poster)
        frames.requestFrame(true)
        // The failed Rust post leaves no Rust callback to cancel on stop.
        frames.stop()
        assertEquals(listOf("postRust", "postJava", "removeJava"), poster.calls)
    }

    @Test
    fun noFrameIsPostedWithoutASurface() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(hasSurface = false)
        frames.requestDeadlineFrame(hasHost = true, hasSurface = false) { 5L }
        assertEquals(emptyList<String>(), poster.calls)
    }

    @Test
    fun aCancelThenAPostPostsAgain() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(true)
        frames.stop()
        frames.requestFrame(true)
        assertEquals(
            listOf("postRust", "cancelRust", "removeJava", "postRust"),
            poster.calls,
        )
    }

    @Test
    fun aFrameThatRanLetsTheNextOneBePosted() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(true)
        frames.onFrame(1L)
        frames.requestFrame(true)
        assertEquals(listOf("postRust", "postRust"), poster.calls)
        // The first callback ran, so a stop cancels the second only.
        frames.stop()
        assertEquals(listOf("postRust", "postRust", "cancelRust", "removeJava"), poster.calls)
    }

    @Test
    fun aStopAfterTheFrameRanCancelsNothing() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(true)
        frames.onFrame(1L)
        frames.stop()
        assertEquals(listOf("postRust"), poster.calls)
    }

    @Test
    fun aDeadlineRequestWhileAVsyncPostWaitsChangesNothing() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(true)
        var asked = false
        frames.requestDeadlineFrame(true, true) {
            asked = true
            5L
        }
        assertEquals("the deadline is not even read", false, asked)
        assertEquals(listOf("postRust"), poster.calls)
    }

    @Test
    fun aDeadlinePostsThroughJavaNeverRust() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestDeadlineFrame(true, true) { 7L }
        assertEquals(listOf("postJavaDelayed(7)"), poster.calls)
    }

    @Test
    fun aVsyncRequestReplacesAPendingDeadlineFrame() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestDeadlineFrame(true, true) { 7L }
        frames.requestFrame(true)
        assertEquals(listOf("postJavaDelayed(7)", "removeJava", "postRust"), poster.calls)
    }

    @Test
    fun aDeadlineRequestMovesOrRemovesThePendingDeadlineFrame() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestDeadlineFrame(true, true) { 7L }
        frames.requestDeadlineFrame(true, true) { 9L }
        frames.requestDeadlineFrame(true, true) { null }
        assertEquals(
            listOf(
                "postJavaDelayed(7)",
                "removeJava",
                "postJavaDelayed(9)",
                "removeJava",
            ),
            poster.calls,
        )
        // Nothing is posted now: a stop does nothing.
        frames.stop()
        assertEquals(4, poster.calls.size)
    }

    @Test
    fun noDeadlineAndNothingPostedPostsNothing() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestDeadlineFrame(true, true) { null }
        frames.requestDeadlineFrame(hasHost = false, hasSurface = true) { 5L }
        assertEquals(emptyList<String>(), poster.calls)
    }

    @Test
    fun stopCancelsRustsPostAndRemovesJavasOnce() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestFrame(true)
        frames.stop()
        frames.stop()
        assertEquals(listOf("postRust", "cancelRust", "removeJava"), poster.calls)
    }

    @Test
    fun stopRemovesADelayedDeadlineFrameWithoutCancellingRust() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.requestDeadlineFrame(true, true) { 7L }
        frames.stop()
        assertEquals(listOf("postJavaDelayed(7)", "removeJava"), poster.calls)
    }

    @Test
    fun belowApi33NeverTakesTheRustPath() {
        val poster = FakePoster()
        val frames = scheduling(false, poster)
        frames.requestFrame(true)
        frames.onFrame(1L)
        frames.requestDeadlineFrame(true, true) { 3L }
        frames.requestFrame(true)
        frames.stop()
        assertEquals(
            listOf("postJava", "postJavaDelayed(3)", "removeJava", "postJava", "removeJava"),
            poster.calls,
        )
    }

    @Test
    fun whileAFingerIsDownEveryFrameIsJavas() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.onTouch(MotionEvent.ACTION_DOWN)
        frames.requestFrame(true)
        frames.onFrame(1L)
        frames.requestFrame(true)
        frames.stop()
        assertEquals(listOf("postJava", "postJava", "removeJava"), poster.calls)
    }

    @Test
    fun afterTheFingerLiftsTheNextFrameIsRusts() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.onTouch(MotionEvent.ACTION_DOWN)
        frames.requestFrame(true)
        frames.onTouch(MotionEvent.ACTION_UP)
        // The one that waits is drawn first; it is not posted a second time.
        frames.requestFrame(true)
        frames.onFrame(1L)
        frames.requestFrame(true)
        assertEquals(listOf("postJava", "postRust"), poster.calls)
    }

    @Test
    fun aSecondFingerLeavesTheFramesWithJavaUntilTheLastLifts() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        val route = { action: Int ->
            poster.calls.clear()
            frames.onTouch(action)
            frames.requestFrame(true)
            frames.onFrame(++clock)
            poster.calls.single()
        }
        assertEquals("postJava", route(MotionEvent.ACTION_DOWN))
        assertEquals("postJava", route(MotionEvent.ACTION_POINTER_DOWN))
        assertEquals("postJava", route(MotionEvent.ACTION_MOVE))
        assertEquals("postJava", route(MotionEvent.ACTION_POINTER_UP))
        assertEquals("postRust", route(MotionEvent.ACTION_UP))
        assertEquals("postJava", route(MotionEvent.ACTION_DOWN))
        assertEquals("postRust", route(MotionEvent.ACTION_CANCEL))
    }

    private var clock = 0L

    @Test
    fun aTimerDuringADragGivesWayToTheMove() {
        val poster = FakePoster()
        val frames = scheduling(true, poster)
        frames.onTouch(MotionEvent.ACTION_DOWN)
        frames.requestDeadlineFrame(true, true) { 3L }
        frames.requestFrame(true)
        // The move's frame waits: the timer is asked for again after it.
        frames.requestDeadlineFrame(true, true) { 2L }
        assertEquals(listOf("postJavaDelayed(3)", "removeJava", "postJava"), poster.calls)
    }

    /**
     * What the JVM cannot run, read from the source: `HostActivity` tells the scheduling of the
     * finger before the event goes to Rust (whose answer posts the frame), and keeps a timed
     * frame's present time before it draws.
     */
    @Test
    fun theActivityFollowsTheFingerBeforeRustAndKeepsTheTimeBeforeTheFrame() {
        val activity =
            RepositoryFile("android/host/src/main/java/dev/framebind/host/HostActivity.kt").text
        val inOrder = { head: String, first: String, second: String ->
            val start = activity.indexOf(head)
            assertTrue("HostActivity has no $head", start >= 0)
            val body = activity.substring(start, activity.indexOf("\n    }\n", start))
            assertTrue("$first before $second", body.indexOf(first) in 0 until body.indexOf(second))
        }
        inOrder(
            "override fun onTouchEvent(", "frames.onTouch(event.actionMasked)",
            "RustBridge.nativeTouch(",
        )
        inOrder("private fun timedFrame(", "RustBridge.nativeVsyncTimes(", "doFrame(")
    }

    @Test
    fun oneVsyncHasOneFrame() {
        val frames = scheduling(true, FakePoster())
        assertEquals(true, frames.onFrame(5L))
        assertEquals(false, frames.onFrame(5L))
        assertEquals(false, frames.onFrame(4L))
        assertEquals(true, frames.onFrame(6L))
    }

    @Test
    fun theNextPresentTimeIsTheEarliestLaterOne() {
        val times = longArrayOf(8, 24, 16, 32)
        assertEquals(24L, nextPresent(16, times.size) { times[it] })
        assertEquals(16L, nextPresent(8, times.size) { times[it] })
        assertEquals("none is later", 0L, nextPresent(32, times.size) { times[it] })
        assertEquals("no timeline", 0L, nextPresent(8, 0) { error("not asked") })
    }

    /** Which of the two choreographers ran first in a vsync, and what Java's delivered in it. */
    private class Vsync(val rustFirst: Boolean, val move: Boolean)

    /** A vsync for each word, as in the traces of 2026-12-27: `j` Java, `n` Rust, `*` a move. */
    private fun vsyncs(order: String) =
        order.split(" ").map { Vsync(rustFirst = it.startsWith("n"), move = it.endsWith("*")) }

    /**
     * The two choreographers of one thread and an app that draws when a move changed it. Java's
     * runs the vsync's input, then the frame posted by then; Rust's runs a frame that was
     * posted before the vsync. Vsync `n` has the frame time `n`, from 1.
     */
    private class Drag(rust: Boolean) : FramePoster {
        val frames = FrameScheduling(this).also { it.rustVsync = rust }
        val drawn = mutableListOf<Int>()
        var changed = false
        var posts = 0
        private var rustPosted = false
        private var javaPosted = false

        override fun postRust(): Boolean {
            rustPosted = true
            posts++
            return true
        }

        override fun cancelRust() {
            rustPosted = false
        }

        override fun postJava() {
            javaPosted = true
            posts++
        }

        override fun postJavaDelayed(delayMs: Long) = error("the app has no deadline")

        override fun removeJava() {
            javaPosted = false
        }

        fun run(n: Int, vsync: Vsync) {
            val rustDue = rustPosted
            if (rustDue && vsync.rustFirst) rustFrame(n)
            if (vsync.move) {
                changed = true
                frames.requestFrame(hasSurface = true)
            }
            if (javaPosted) {
                javaPosted = false
                frame(n)
            }
            if (rustDue && !vsync.rustFirst) rustFrame(n)
        }

        private fun rustFrame(n: Int) {
            rustPosted = false
            frame(n)
        }

        private fun frame(n: Int) {
            if (!frames.onFrame(n.toLong())) return frames.requestFrame(true)
            if (changed) drawn += n
            changed = false
        }
    }

    private fun drawnWhileDragging(rust: Boolean, order: String): List<Int> {
        val drag = Drag(rust)
        drag.frames.onTouch(MotionEvent.ACTION_DOWN)
        vsyncs(order).forEachIndexed { i, vsync -> drag.run(i + 1, vsync) }
        return drag.drawn
    }

    /** The vsyncs in which [order] delivers a move. */
    private fun moves(order: String) =
        vsyncs(order).mapIndexedNotNull { i, vsync -> (i + 1).takeIf { vsync.move } }

    /**
     * The late frame at the start of a fling: the vsyncs of the four slow flings of 2026-12-27,
     * as Android ran them. A move drawn in its own vsync, a vsync whose move was held back, and
     * a move drawn one vsync late are three refreshes with no frame.
     */
    @Test
    fun aDragDrawsEachMoveInTheVsyncThatDeliversIt() {
        val slowFlings = listOf(
            "j* nj j* jn* j* nj j* nj j* jn* j j* nj",
            "j* jn* j j* nj* nj* nj j* nj* nj j* nj",
            "j* nj* nj* jn* j j* nj* nj* nj",
            "j* jn* j* nj* nj j* jn j* nj",
        )
        for (order in slowFlings) {
            assertEquals(order, moves(order), drawnWhileDragging(rust = true, order))
        }
    }

    @Test
    fun belowApi33ADragDrawsEachMoveInItsVsyncToo() {
        val order = "j* j* j j* j*"
        assertEquals(moves(order), drawnWhileDragging(rust = false, order))
    }

    /**
     * A finger that catches a glide: Rust's callback already waits and runs first, so that
     * vsync has its frame when the move comes. The move is drawn in the next vsync, not as a
     * second frame of this one.
     */
    @Test
    fun aMoveAfterTheVsyncsFrameIsDrawnInTheNextVsync() {
        val drag = Drag(rust = true)
        drag.changed = true
        drag.frames.requestFrame(true)
        drag.frames.onTouch(MotionEvent.ACTION_DOWN)
        vsyncs("nj* j").forEachIndexed { i, vsync -> drag.run(i + 1, vsync) }
        assertEquals(listOf(1, 2), drag.drawn)
    }

    @Test
    fun aFingerThatRestsOnTheScreenAsksForNoFrame() {
        val drag = Drag(rust = true)
        drag.frames.onTouch(MotionEvent.ACTION_DOWN)
        repeat(5) { drag.run(it + 1, Vsync(rustFirst = false, move = false)) }
        assertEquals(emptyList<Int>(), drag.drawn)
        assertEquals("callbacks posted", 0, drag.posts)
    }
}
