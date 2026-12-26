package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The clipboard page's decisions: when the 60 s handler clears the clip, when the sensitive flag
 * is set, and the fixed texts a `uiautomator` dump reads.
 */
class ClipboardModelTest {
    @Test
    fun theClearIsDueAfterSixtySeconds() {
        assertEquals(60_000L, ClipboardModel.CLEAR_AFTER_MS)
    }

    @Test
    fun aReadableClipOfOursIsCleared() {
        assertTrue(ClipboardModel.shouldClear(ourStamp = 1234L, readableStamp = 1234L))
    }

    @Test
    fun aClipTheUserCopiedSinceStays() {
        assertFalse(ClipboardModel.shouldClear(ourStamp = 1234L, readableStamp = 9999L))
    }

    @Test
    fun anUnreadableClipboardIsClearedBlind() {
        // Android gives the description only to an app with input focus: in the background the
        // read is null, and a native app clears anyway.
        assertTrue(ClipboardModel.shouldClear(ourStamp = 1234L, readableStamp = null))
    }

    @Test
    fun aCopyWithoutAStampIsClearedBlind() {
        assertTrue(ClipboardModel.shouldClear(ourStamp = 0L, readableStamp = 9999L))
    }

    @Test
    fun theSensitiveFlagStartsAtApi33() {
        assertFalse(ClipboardModel.marksSensitive(32))
        assertTrue(ClipboardModel.marksSensitive(33))
        assertTrue(ClipboardModel.marksSensitive(36))
    }

    @Test
    fun theStatusLinesAreFixedText() {
        assertEquals("Clip: none", ClipboardModel.statusLine(ClipState.NONE))
        assertEquals("Clip: copied, clear due in 60 s", ClipboardModel.statusLine(ClipState.COPIED))
        assertEquals("Clip: cleared", ClipboardModel.statusLine(ClipState.CLEARED))
        assertEquals("Clip: replaced, kept", ClipboardModel.statusLine(ClipState.KEPT))
    }

    @Test
    fun theSecretIsAFixedFakeAndTheButtonHasAFixedLabel() {
        assertEquals("twin-test-secret-0000", ClipboardModel.TEST_SECRET)
        assertEquals("Copy test secret", ClipboardModel.COPY_LABEL)
    }

    @Test
    fun theStateAfterAClearDependsOnTheDecision() {
        assertEquals(ClipState.CLEARED, ClipboardModel.stateAfterTimer(cleared = true))
        assertEquals(ClipState.KEPT, ClipboardModel.stateAfterTimer(cleared = false))
    }
}
