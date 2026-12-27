package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.Visibility
import dev.framebind.host.plugin.WireVectors.hexBytes
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The show call: its answer, its pacing, the ids it admits and what it posts. */
class LiveUpdateShowTest {
    private fun rig(platformLevel: Int = 36, scheduleLimit: Int = 1_024) =
        Rig(platformLevel, scheduleLimit).attach()

    private fun Rig.show(id: Long, c: LiveContent = content()) =
        call(LiveWire.SHOW, showPayload(id, c))

    /** Runs the scheduled replies and returns the bytes of the call [id]'s reply. */
    private fun Rig.paced(id: Long): List<Int> {
        host.runScheduled()
        return replyBytes(id).map { it.toInt() }
    }

    private fun Rig.end(id: Long) =
        call(LiveWire.END, MessageWriter().u32(id).finish())

    // The pacing.

    @Test
    fun aShowAnswersAfterTheInterval() {
        val rig = rig()
        val call = rig.show(1)
        assertTrue(rig.answers.isEmpty())
        assertEquals(listOf(LiveContentModel.MIN_UPDATE_INTERVAL_MS), rig.host.scheduledDelays)
        assertEquals(listOf(0, 1), rig.paced(call.id))
    }

    @Test
    fun theNotificationIsPostedBeforeTheAnswer() {
        val rig = rig()
        rig.show(1, content(title = "Uploading"))
        assertEquals(listOf(1), rig.notifications.posts.map { it.first })
        assertEquals("Uploading", rig.notifications.posts[0].second.title)
        assertTrue(rig.answers.isEmpty())
    }

    @Test
    fun aFullScheduleAnswersAtOnce() {
        val rig = rig(scheduleLimit = 0)
        val call = rig.show(1)
        assertEquals(listOf(0, 1), rig.replyBytes(call.id).map { it.toInt() })
        assertTrue(rig.host.scheduledDelays.isEmpty())
    }

    @Test
    fun aFailedPostIsAPluginError() {
        val rig = rig()
        rig.notifications.postFailure = SecurityException("not allowed")
        val call = rig.show(1)
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Error(-1, "SecurityException")),
            rig.answersOf(call.id),
        )
        assertTrue(rig.host.scheduledDelays.isEmpty())
    }

    @Test
    fun anEndDuringAShowRunsAtOnce() {
        val rig = rig()
        val show = rig.show(1)
        val end = rig.end(1)
        assertEquals(listOf(end.id), rig.answers.map { it.first })
        assertEquals(listOf(1), rig.notifications.cancelled)
        rig.host.runScheduled()
        assertEquals(listOf(end.id, show.id), rig.answers.map { it.first })
    }

    // The payload. The bridge zero-fills a background plugin's payload when the call is answered,
    // so only a show, which is answered a second after it is read, depends on the plugin's own
    // zero-fill; every other call is answered at once.

    @Test
    fun theShowPayloadIsZeroBeforeTheAnswer() {
        val rig = rig()
        val call = rig.show(1, content(title = "SECRET", text = "SECRET"))
        assertTrue(rig.answers.isEmpty())
        assertTrue(call.payload.isNotEmpty())
        assertTrue(call.payload.all { it == 0.toByte() })
    }

    // Hostile input.

    @Test
    fun aRuleBreakingShowPostsNothing() {
        val bad = listOf(
            content(title = ""),
            content(title = "a".repeat(97)),
            content(title = "x\u202Ey"),
            content(progress = Progress.Determinate(5, 3)),
            content(countdownMs = 0),
            content(staleAfterMs = 1),
        )
        for (c in bad) {
            val rig = rig()
            val call = rig.show(1, c)
            assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(call.id))
            assertTrue(rig.notifications.posts.isEmpty())
            assertTrue(rig.host.scheduledDelays.isEmpty())
        }
    }

    @Test
    fun aRefusedShowTakesNoSlot() {
        val rig = rig()
        repeat(10) { rig.show(100L + it, content(title = "")) }
        for (id in 1L..4L) rig.show(id)
        assertEquals(4, rig.notifications.posts.size)
    }

    @Test
    fun aShowAfterDetachPostsNothing() {
        val rig = rig()
        rig.plugin.onDetach()
        val call = rig.show(1)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(call.id))
        assertTrue(rig.notifications.posts.isEmpty())
    }

    @Test
    fun aFifthIdIsABadMessage() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        val fifth = rig.show(5)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(fifth.id))
        assertEquals(4, rig.notifications.posts.size)
    }

    @Test
    fun aKnownIdIsNeverAFifthId() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        rig.host.runScheduled()
        val again = rig.show(4)
        rig.host.runScheduled()
        assertEquals(listOf(0, 1), rig.replyBytes(again.id).map { it.toInt() })
    }

    @Test
    fun anIdMissingFromAndroidFreesItsSlot() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        rig.host.runScheduled()
        // Rust gave up on the end of live update 2, and its notification timed out.
        rig.notifications.dismiss(2)
        val next = rig.show(5)
        rig.host.runScheduled()
        assertEquals(listOf(0, 1), rig.replyBytes(next.id).map { it.toInt() })
    }

    @Test
    fun aFullSetStaysFullWhileEveryIdIsHeld() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        rig.host.runScheduled()
        rig.notifications.dismiss(2)
        rig.show(5)
        rig.host.runScheduled()
        val sixth = rig.show(6)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(sixth.id))
    }

    @Test
    fun aDroppedIdNeedsAFreeSlotAgain() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        rig.host.runScheduled()
        rig.notifications.dismiss(2)
        rig.show(5)
        rig.host.runScheduled()
        // 2 was dropped from the set; Android holds 1, 3, 4 and 5, so 2 has no slot again.
        val again = rig.show(2)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(again.id))
    }

    /** Once to admit it, and once when it is posted, which can be later. */
    @Test
    fun aFifthShowReadsTheHeldOnesTwice() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        val before = rig.notifications.activeCalls
        rig.notifications.dismiss(1)
        rig.show(5)
        assertEquals(before + 2, rig.notifications.activeCalls)
    }

    @Test
    fun anUnpostedIdIsNotDroppedByTheCheck() {
        val rig = rig()
        // A failed post leaves the id here: Rust ends it later, so Android's list is not asked.
        rig.notifications.postFailure = SecurityException("not allowed")
        for (id in 1L..4L) rig.show(id)
        rig.notifications.postFailure = null
        val fifth = rig.show(5)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(fifth.id))
    }

    @Test
    fun aRefusedFirstShowFreesItsId() {
        val rig = rig()
        rig.notifications.enabled = false
        for (id in 1L..4L) rig.show(id)
        rig.host.runScheduled()
        rig.notifications.enabled = true
        val fifth = rig.show(5)
        assertEquals(LiveWire.OUTCOME_SHOWN, rig.paced(fifth.id)[0])
    }

    @Test
    fun aChannelOffFirstShowFreesItsId() {
        val rig = rig()
        rig.notifications.channelOff = true
        for (id in 1L..4L) rig.show(id)
        rig.host.runScheduled()
        rig.notifications.channelOff = false
        val fifth = rig.show(5)
        assertEquals(LiveWire.OUTCOME_SHOWN, rig.paced(fifth.id)[0])
    }

    @Test
    fun aRefusedLaterShowKeepsItsId() {
        val rig = rig()
        rig.show(1)
        rig.host.runScheduled()
        rig.notifications.enabled = false
        rig.show(1)
        rig.end(1)
        // The first copy is still posted, so its id stays until the end cancels it.
        assertEquals(listOf(1), rig.notifications.cancelled)
    }

    @Test
    fun anEndedIdFreesItsSlot() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        rig.end(2)
        val next = rig.show(5)
        rig.host.runScheduled()
        assertEquals(listOf(0, 1), rig.replyBytes(next.id).map { it.toInt() })
    }

    @Test
    fun endAllFreesEverySlot() {
        val rig = rig()
        for (id in 1L..4L) rig.show(id)
        rig.call(LiveWire.END_ALL)
        assertEquals(setOf(1, 2, 3, 4), rig.notifications.cancelled.toSet())
        val next = rig.show(9)
        rig.host.runScheduled()
        assertEquals(listOf(0, 1), rig.replyBytes(next.id).map { it.toInt() })
    }

    @Test
    fun anUnknownEndSucceedsEmpty() {
        val rig = rig()
        val call = rig.end(77)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Reply(ByteArray(0))), rig.answersOf(call.id))
        assertTrue(rig.notifications.cancelled.isEmpty())
    }

    @Test
    fun aKnownEndCancelsOnce() {
        val rig = rig()
        rig.show(3)
        val call = rig.end(3)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Reply(ByteArray(0))), rig.answersOf(call.id))
        assertEquals(listOf(3), rig.notifications.cancelled)
        rig.end(3)
        assertEquals(listOf(3), rig.notifications.cancelled)
    }

    @Test
    fun anEndWithABadBodyIsRefused() {
        val rig = rig()
        for (bad in listOf(ByteArray(0), byteArrayOf(1, 0, 0), hexBytes("0100000000"))) {
            val call = rig.call(LiveWire.END, bad)
            assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(call.id))
        }
    }

    @Test
    fun anUnknownMethodIsSaidSo() {
        val rig = rig()
        for (method in listOf(0, 8, 99, -1)) {
            val call = rig.call(method)
            assertEquals(listOf<PluginAnswer>(PluginAnswer.UnknownMethod), rig.answersOf(call.id))
        }
    }

    @Test
    fun aCallBeforeAttachIsAPluginError() {
        val rig = Rig()
        val call = rig.call(LiveWire.SHOW, showPayload(1))
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Error(-1, "detached")),
            rig.answersOf(call.id),
        )
        assertTrue(rig.notifications.posts.isEmpty())
    }

    // Ids.

    @Test
    fun theLargestIdWrapsConsistently() {
        val rig = rig()
        rig.show(4_294_967_295L)
        assertEquals(listOf(-1), rig.notifications.posts.map { it.first })
        rig.end(4_294_967_295L)
        assertEquals(listOf(-1), rig.notifications.cancelled)
    }

    // What a show reads from the phone.

    @Test
    fun aShowReadsTheHeldNotificationsOnce() {
        val rig = rig()
        rig.show(1)
        assertEquals(1, rig.notifications.activeCalls)
        rig.show(1)
        assertEquals(2, rig.notifications.activeCalls)
    }

    @Test
    fun theFirstShowMakesTheChannel() {
        val rig = rig()
        rig.show(1)
        assertEquals(listOf<String?>(null), rig.notifications.channelCalls)
    }

    @Test
    fun aRemovedIdAnswersRemovedAndPostsNothing() {
        val rig = rig()
        val first = rig.show(1)
        rig.host.runScheduled()
        assertEquals(0, rig.replyBytes(first.id)[0].toInt())
        rig.notifications.dismiss(1)
        val second = rig.show(1)
        assertEquals(1, rig.notifications.posts.size)
        assertEquals(LiveWire.OUTCOME_REMOVED, rig.paced(second.id)[0])
    }

    @Test
    fun aRefusedIdIsNotRemovedLater() {
        val rig = rig()
        rig.notifications.enabled = false
        rig.show(1)
        rig.host.runScheduled()
        rig.notifications.enabled = true
        val second = rig.show(1)
        assertEquals(LiveWire.OUTCOME_SHOWN, rig.paced(second.id)[0])
        assertEquals(1, rig.notifications.posts.size)
    }

    @Test
    fun notificationsOffPostNothing() {
        val rig = rig()
        rig.notifications.enabled = false
        val call = rig.show(1)
        assertEquals(LiveWire.OUTCOME_NOTIFICATIONS_OFF, rig.paced(call.id)[0])
        assertTrue(rig.notifications.posts.isEmpty())
    }

    @Test
    fun aChannelTurnedOffPostsNothing() {
        val rig = rig()
        rig.notifications.channelOff = true
        val call = rig.show(1)
        assertEquals(LiveWire.OUTCOME_CHANNEL_OFF, rig.paced(call.id)[0])
        assertTrue(rig.notifications.posts.isEmpty())
    }

    @Test
    fun aPromotedPreviousCopyIsPromoted() {
        val rig = rig()
        rig.show(1)
        rig.host.runScheduled()
        rig.notifications.promoted += 1
        val second = rig.show(1)
        assertEquals(listOf(0, 0), rig.paced(second.id))
    }

    @Test
    fun aFirstShowIsRequestedNotPromoted() {
        val rig = rig()
        val call = rig.show(1)
        assertEquals(listOf(0, LiveWire.PROMOTION_REQUESTED), rig.paced(call.id))
    }

    @Test
    fun promotionTurnedOffIsNotAllowed() {
        val rig = rig()
        rig.notifications.canPromote = false
        val call = rig.show(1)
        assertEquals(listOf(0, LiveWire.PROMOTION_NOT_ALLOWED), rig.paced(call.id))
    }

    @Test
    fun belowApi36PromotionIsUnsupported() {
        for (platformLevel in listOf(30, 33, 35)) {
            val rig = rig(platformLevel)
            val call = rig.show(1)
            assertEquals(listOf(0, LiveWire.PROMOTION_UNSUPPORTED), rig.paced(call.id))
        }
    }

    // What a show posts.

    @Test
    fun theTimeoutFollowsTheContent() {
        val rig = rig()
        rig.show(1)
        rig.show(2, content(countdownMs = 600_000))
        assertEquals(120_000L, rig.notifications.posts[0].second.timeoutMs)
        assertEquals(
            600_000L + LiveContentModel.COUNTDOWN_GRACE_MS,
            rig.notifications.posts[1].second.timeoutMs,
        )
    }

    @Test
    fun theLockScreenModeReachesThePlan() {
        val rig = rig()
        rig.show(1)
        rig.show(2, content(lockScreen = LockScreen.Shown))
        assertEquals(Visibility.Secret, rig.notifications.posts[0].second.visibility)
        assertEquals(Visibility.Public, rig.notifications.posts[1].second.visibility)
    }

    @Test
    fun thePlanFollowsThePlatformLevel() {
        val old = rig(34)
        old.show(1, content(chipText = "40%"))
        assertFalse(old.notifications.posts[0].second.requestPromotion)
        val current = rig(36)
        current.show(1, content(chipText = "40%"))
        assertTrue(current.notifications.posts[0].second.requestPromotion)
    }

    @Test
    fun aDetachDuringAShowLeavesNothing() {
        val rig = rig()
        rig.notifications.duringPost = { rig.plugin.onDetach() }
        rig.show(1)
        assertTrue(rig.notifications.held.isEmpty())
        assertTrue(1 in rig.notifications.cancelled)
    }

    @Test
    fun theReplyIsTwoBytes() {
        val rig = rig()
        val call = rig.show(1)
        rig.host.runScheduled()
        assertArrayEquals(byteArrayOf(0, 1), rig.replyBytes(call.id))
    }
}
