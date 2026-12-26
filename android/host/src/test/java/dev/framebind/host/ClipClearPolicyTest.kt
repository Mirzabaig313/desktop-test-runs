package dev.framebind.host

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The clipboard clear's decisions and the receiver's wiring, through fakes: the JVM has no
 * `ClipboardManager` or `AlarmManager`, and nothing here loads the `Clipboard` object.
 */
class ClipClearPolicyTest {
    private class FakeClipboard(var timestamp: Long?) : ClipboardAccess {
        var clears = 0

        override fun readTimestamp(): Long? = timestamp

        override fun clear() {
            clears++
        }
    }

    /** `AlarmManager` with one request code: a `set` replaces the alarm pending. */
    private class FakeAlarm : ClearAlarm {
        var pending: Pair<Long, Long>? = null
        var sets = 0
        var cancels = 0

        override fun set(atElapsedMs: Long, timestamp: Long) {
            sets++
            pending = atElapsedMs to timestamp
        }

        override fun cancel() {
            cancels++
            pending = null
        }
    }

    private class Setup(readable: Long?) {
        val clipboard = FakeClipboard(readable)
        val alarm = FakeAlarm()
        var now = 1_000L
        val policy = ClipClearPolicy(clipboard, alarm, { now }, CLEAR_AFTER_MS)
    }

    @Test
    fun aReadableClipOfOursIsCleared() {
        val s = Setup(readable = STAMP)
        s.policy.copied(SERIAL, STAMP)
        s.policy.clearIfOurs(SERIAL)
        assertEquals(1, s.clipboard.clears)
    }

    @Test
    fun aReadableClipOfAnotherCopyIsKept() {
        val s = Setup(readable = STAMP + 1)
        s.policy.copied(SERIAL, STAMP)
        s.policy.clearIfOurs(SERIAL)
        assertEquals(0, s.clipboard.clears)
        assertNull("our clip is gone, so its alarm goes", s.alarm.pending)
        s.now += CLEAR_AFTER_MS
        s.policy.clearExpired(windowFocused = true)
        assertEquals("nothing is pending any more", 0, s.clipboard.clears)
    }

    @Test
    fun anUnreadableClipboardIsClearedBlindly() {
        val s = Setup(readable = null)
        s.policy.copied(SERIAL, STAMP)
        s.policy.clearIfOurs(SERIAL)
        assertEquals(1, s.clipboard.clears)
    }

    @Test
    fun belowApi33ASensitiveCopyIsRefused() {
        assertFalse(ClipClearPolicy.copyAllowed(sensitive = true, apiLevel = 32))
        assertFalse(ClipClearPolicy.copyAllowed(sensitive = true, apiLevel = 30))
        assertTrue(ClipClearPolicy.copyAllowed(sensitive = true, apiLevel = 33))
        assertTrue(ClipClearPolicy.copyAllowed(sensitive = false, apiLevel = 30))
    }

    @Test
    fun aLaterCopyReplacesThePendingAlarm() {
        val s = Setup(readable = STAMP)
        s.policy.copied(SERIAL, STAMP)
        assertEquals((1_000L + CLEAR_AFTER_MS) to STAMP, s.alarm.pending)
        s.now = 5_000L
        s.policy.copied(SERIAL + 1, STAMP + 7)
        assertEquals(2, s.alarm.sets)
        assertEquals((5_000L + CLEAR_AFTER_MS) to (STAMP + 7), s.alarm.pending)
        // The first copy's serial is no longer ours: its handler finds nothing to clear.
        s.clipboard.timestamp = STAMP + 7
        s.policy.clearIfOurs(SERIAL)
        assertEquals(0, s.clipboard.clears)
    }

    @Test
    fun aClearThatRanCancelsTheAlarm() {
        val s = Setup(readable = STAMP)
        s.policy.copied(SERIAL, STAMP)
        s.policy.clearIfOurs(SERIAL)
        assertNull(s.alarm.pending)
        assertEquals(1, s.alarm.cancels)
    }

    @Test
    fun aFreshProcessClearsFromTheIntentsTimestamp() {
        val readable = Setup(readable = STAMP)
        readable.policy.clearFromAlarm(STAMP)
        assertEquals(1, readable.clipboard.clears)

        val unreadable = Setup(readable = null)
        unreadable.policy.clearFromAlarm(STAMP)
        assertEquals("blind", 1, unreadable.clipboard.clears)

        val another = Setup(readable = STAMP + 1)
        another.policy.clearFromAlarm(STAMP)
        assertEquals("a later copy of another app stays", 0, another.clipboard.clears)
    }

    @Test
    fun anAlarmWithNoTimestampClearsNothing() {
        val s = Setup(readable = null)
        s.policy.clearFromAlarm(0L)
        s.policy.clearFromAlarm(-2L)
        s.policy.clearFromAlarm(Long.MIN_VALUE)
        assertEquals(0, s.clipboard.clears)
    }

    @Test
    fun aStaleAlarmDoesNotClearALaterCopy() {
        val s = Setup(readable = null)
        s.policy.copied(SERIAL, STAMP)
        s.policy.copied(SERIAL + 1, STAMP + 7)
        s.policy.clearFromAlarm(STAMP)
        assertEquals(0, s.clipboard.clears)
        assertEquals((1_000L + CLEAR_AFTER_MS) to (STAMP + 7), s.alarm.pending)
        s.policy.clearFromAlarm(STAMP + 7)
        assertEquals(1, s.clipboard.clears)
    }

    @Test
    fun aClearForAnotherSerialDoesNothing() {
        val s = Setup(readable = null)
        s.policy.copied(SERIAL, STAMP)
        s.policy.clearIfOurs(SERIAL + 1)
        s.policy.clearIfOurs(-1L)
        assertEquals(0, s.clipboard.clears)
        assertEquals(0, s.alarm.cancels)
    }

    @Test
    fun aClipIsClearedOnlyOnceExpired() {
        val s = Setup(readable = STAMP)
        s.policy.copied(SERIAL, STAMP)
        s.now += CLEAR_AFTER_MS - 1
        s.policy.clearExpired(windowFocused = true)
        assertEquals(0, s.clipboard.clears)
        s.now += 1
        s.policy.clearExpired(windowFocused = true)
        assertEquals(1, s.clipboard.clears)
    }

    @Test
    fun anExpiredClipWaitsForFocusWhenUnreadable() {
        // Resume comes before the window has focus: the clip is cleared by timestamp on the
        // focus that follows, not blindly on the resume.
        val s = Setup(readable = null)
        s.policy.copied(SERIAL, STAMP)
        s.now += CLEAR_AFTER_MS
        s.policy.clearExpired(windowFocused = false)
        assertEquals(0, s.clipboard.clears)
        assertEquals("the alarm stays", 0, s.alarm.cancels)
        s.clipboard.timestamp = STAMP
        s.policy.clearExpired(windowFocused = true)
        assertEquals(1, s.clipboard.clears)
    }

    @Test
    fun anEmptyClipboardWithFocusEndsThePendingClear() {
        // With focus a null read means there is no clip: nothing is left to clear.
        val s = Setup(readable = null)
        s.policy.copied(SERIAL, STAMP)
        s.now += CLEAR_AFTER_MS
        s.policy.clearExpired(windowFocused = true)
        assertEquals(0, s.clipboard.clears)
        assertNull(s.alarm.pending)
        s.clipboard.timestamp = STAMP + 9
        s.policy.clearExpired(windowFocused = true)
        s.policy.clearIfOurs(SERIAL)
        assertEquals("a later clip of another app stays", 0, s.clipboard.clears)
    }

    @Test
    fun aPlainCopyCancelsThePendingClear() {
        val s = Setup(readable = STAMP)
        s.policy.copyTaken(sensitive = true, serial = SERIAL, timestamp = STAMP)
        s.policy.copyTaken(sensitive = false, serial = SERIAL + 1, timestamp = STAMP + 5)
        assertNull("the alarm goes with the secret's clip", s.alarm.pending)
        s.policy.clearIfOurs(SERIAL)
        s.now += CLEAR_AFTER_MS
        s.policy.clearExpired(windowFocused = true)
        s.policy.clearFromAlarm(STAMP)
        assertEquals("the user's plain text stays", 0, s.clipboard.clears)
    }

    @Test
    fun aPlainCopyInAFreshProcessCancelsTheAlarm() {
        val s = Setup(readable = null)
        s.policy.copyTaken(sensitive = false, serial = SERIAL, timestamp = STAMP)
        assertEquals(1, s.alarm.cancels)
        assertEquals(0, s.alarm.sets)
        assertEquals(0, s.clipboard.clears)
    }

    @Test
    fun aClearedClipIsNotClearedAgainByItsAlarm() {
        val s = Setup(readable = STAMP)
        s.policy.copied(SERIAL, STAMP)
        s.policy.clearIfOurs(SERIAL)
        assertEquals(1, s.clipboard.clears)
        s.clipboard.timestamp = null
        s.policy.clearFromAlarm(STAMP)
        assertEquals("a late alarm is ignored", 1, s.clipboard.clears)
        s.policy.clearFromAlarm(STAMP + 1)
        assertEquals("another clip's alarm still clears", 2, s.clipboard.clears)
    }

    @Test
    fun aCopyWithoutATimestampStillArms() {
        val s = Setup(readable = null)
        s.policy.copyTaken(sensitive = true, serial = SERIAL, timestamp = 0L)
        assertEquals(1, s.alarm.sets)
        assertEquals(1_000L + CLEAR_AFTER_MS, s.alarm.pending?.first)
        s.policy.clearIfOurs(SERIAL)
        assertEquals("cleared blind", 1, s.clipboard.clears)
    }

    @Test
    fun anUnstampedClipIsClearedByItsAlarm() {
        val s = Setup(readable = STAMP + 3)
        s.policy.copyTaken(sensitive = true, serial = SERIAL, timestamp = 0L)
        val carried = s.alarm.pending!!.second
        // A fresh process holds nothing but the intent's value.
        val fresh = Setup(readable = STAMP + 3)
        fresh.policy.clearFromAlarm(carried)
        assertEquals(1, fresh.clipboard.clears)
        s.policy.clearFromAlarm(carried)
        assertEquals(1, s.clipboard.clears)
    }

    /**
     * A copy whose 60 s passed and whose clear ran blind: the clipboard was unreadable and
     * `clear` was called, which a phone that limits clipboard writes to the foreground drops.
     */
    private fun blindClearRan(): Setup {
        val s = Setup(readable = null)
        s.policy.copied(SERIAL, STAMP)
        s.now += CLEAR_AFTER_MS
        s.policy.clearIfOurs(SERIAL)
        assertEquals("the blind clear is tried", 1, s.clipboard.clears)
        assertNull("the alarm goes", s.alarm.pending)
        assertEquals(1, s.alarm.cancels)
        return s
    }

    @Test
    fun aBlindClearKeepsTheClipPending() {
        val s = blindClearRan()
        s.clipboard.timestamp = STAMP
        s.policy.clearExpired(windowFocused = true)
        assertEquals("our clip is still there: cleared with focus", 2, s.clipboard.clears)
        assertEquals(2, s.alarm.cancels)
        s.policy.clearExpired(windowFocused = true)
        assertEquals("and only once", 2, s.clipboard.clears)
    }

    @Test
    fun aFocusedReadOfAnotherClipStopsWaiting() {
        val s = blindClearRan()
        s.clipboard.timestamp = STAMP + 1
        s.policy.clearExpired(windowFocused = true)
        assertEquals("the other clip stays", 1, s.clipboard.clears)
        assertEquals("waiting ended", 2, s.alarm.cancels)
        s.clipboard.timestamp = STAMP
        s.policy.clearExpired(windowFocused = true)
        assertEquals("nothing is pending any more", 1, s.clipboard.clears)
    }

    @Test
    fun aFocusedReadOfNoClipStopsWaiting() {
        val s = blindClearRan()
        s.policy.clearExpired(windowFocused = true)
        assertEquals("nothing to clear", 1, s.clipboard.clears)
        assertEquals("waiting ended", 2, s.alarm.cancels)
        s.clipboard.timestamp = STAMP
        s.policy.clearExpired(windowFocused = true)
        assertEquals("nothing is pending any more", 1, s.clipboard.clears)
    }

    @Test
    fun aBlindClearWaitsForFocusOnResume() {
        val s = blindClearRan()
        s.policy.clearExpired(windowFocused = false)
        assertEquals(1, s.clipboard.clears)
        assertEquals("no stop without a read", 1, s.alarm.cancels)
        s.clipboard.timestamp = STAMP
        s.policy.clearExpired(windowFocused = true)
        assertEquals(2, s.clipboard.clears)
    }

    @Test
    fun aBlindClearFromTheAlarmKeepsTheClipPending() {
        val s = Setup(readable = null)
        s.policy.copied(SERIAL, STAMP)
        s.now += CLEAR_AFTER_MS
        s.policy.clearFromAlarm(STAMP)
        assertEquals(1, s.clipboard.clears)
        s.clipboard.timestamp = STAMP
        s.policy.clearExpired(windowFocused = true)
        assertEquals(2, s.clipboard.clears)
    }

    @Test
    fun aBlindClearInAFreshProcessLeavesNothingPending() {
        val s = Setup(readable = null)
        s.policy.clearFromAlarm(STAMP)
        assertEquals("tried once", 1, s.clipboard.clears)
        s.clipboard.timestamp = STAMP
        s.now += CLEAR_AFTER_MS
        s.policy.clearExpired(windowFocused = true)
        assertEquals("a fresh process holds no clip to retry", 1, s.clipboard.clears)
    }

    @Test
    fun aBlindClearOfAnUnstampedClipStopsWaiting() {
        // Without a timestamp a later focused read could not tell our clip from another app's.
        val s = Setup(readable = null)
        s.policy.copyTaken(sensitive = true, serial = SERIAL, timestamp = 0L)
        s.now += CLEAR_AFTER_MS
        s.policy.clearIfOurs(SERIAL)
        assertEquals(1, s.clipboard.clears)
        s.clipboard.timestamp = STAMP + 3
        s.policy.clearExpired(windowFocused = true)
        assertEquals("another app's clip stays", 1, s.clipboard.clears)
    }

    @Test
    fun theReceiverClearsOnlyForItsOwnAction() {
        val cleared = mutableListOf<Long>()
        clearFromAlarmIntent(ACTION_CLEAR_CLIPBOARD, STAMP) { cleared += it }
        clearFromAlarmIntent("android.intent.action.BOOT_COMPLETED", STAMP) { cleared += it }
        clearFromAlarmIntent(null, STAMP) { cleared += it }
        assertEquals(listOf(STAMP), cleared)
    }

    @Test
    fun theManifestDeclaresTheReceiverNotExported() {
        val manifest = RepositoryFile("android/host/src/main/AndroidManifest.xml").text
        val document = javax.xml.parsers.DocumentBuilderFactory.newInstance()
            .apply { setNamespaceAware(true) }
            .newDocumentBuilder()
            .parse(manifest.byteInputStream())
        val receivers = document.getElementsByTagName("receiver")
        assertEquals(1, receivers.length)
        val receiver = receivers.item(0) as org.w3c.dom.Element
        val android = "http://schemas.android.com/apk/res/android"
        assertEquals(
            ClipClearReceiver::class.java.name,
            receiver.getAttributeNS(android, "name"),
        )
        assertEquals("false", receiver.getAttributeNS(android, "exported"))
        assertFalse("no intent filter", receiver.getElementsByTagName("intent-filter").length > 0)
        assertFalse(receiver.hasAttributeNS(android, "directBootAware"))
    }

    private companion object {
        const val CLEAR_AFTER_MS = 60_000L
        const val SERIAL = 7L
        const val STAMP = 1_700_000_000_000L
    }
}
