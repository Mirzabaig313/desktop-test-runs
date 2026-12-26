package dev.framebind.host

import org.junit.Assert.assertEquals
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
        frames.onFrame()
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
        frames.onFrame()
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
        frames.onFrame()
        frames.requestDeadlineFrame(true, true) { 3L }
        frames.requestFrame(true)
        frames.stop()
        assertEquals(
            listOf("postJava", "postJavaDelayed(3)", "removeJava", "postJava", "removeJava"),
            poster.calls,
        )
    }
}
