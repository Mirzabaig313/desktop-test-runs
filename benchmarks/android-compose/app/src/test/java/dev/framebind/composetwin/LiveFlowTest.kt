package dev.framebind.composetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What the Live update page decides before a post and after its answer, against the Live Updates
 * plugin's `show`, `end`, `endAll` and `onDetach`: which reads Android gets and in what order,
 * the removed rule, the one-show-in-flight rule, the ids a cancel names, and when "Advance every
 * second" goes off. The notification calls are a recording fake and the timers a list the test
 * runs by hand, so nothing waits and nothing touches Android.
 */
class LiveFlowTest {
    private class FakeNotifications : LiveNotifications {
        val calls = mutableListOf<String>()
        val posted = mutableListOf<LivePlan>()
        var enabled = true
        var promotedAllowed = true
        var channelOff = false
        var held = mutableListOf<ActiveLive>()
        var onPost: () -> Unit = {}
        var failPost = false

        override fun areEnabled(): Boolean = enabled.also { calls += "areEnabled" }

        override fun canPostPromoted(): Boolean = promotedAllowed.also { calls += "canPostPromoted" }

        override fun ensureChannel() {
            calls += "ensureChannel"
        }

        override fun channelIsOff(): Boolean = channelOff.also { calls += "channelIsOff" }

        override fun active(): List<ActiveLive> = held.toList().also { calls += "active" }

        override fun post(id: Int, plan: LivePlan) {
            calls += "post($id)"
            if (failPost) throw IllegalStateException("post failed")
            posted += plan
            held.removeAll { it.id == id }
            held += ActiveLive(id, promoted = false)
            onPost()
        }

        override fun cancel(id: Int) {
            calls += "cancel($id)"
            held.removeAll { it.id == id }
        }

        override fun cancelAll() {
            calls += "cancelAll"
        }
    }

    private class Rig(level: Int = 36) {
        val notifications = FakeNotifications()
        val jobs = ArrayDeque<Pair<Long, Runnable>>()
        val states = mutableListOf<String>()
        val autos = mutableListOf<Boolean>()
        var lock = LockChoice.HIDDEN
        var timerFree = true
        val flow = LiveFlow(
            notifications,
            level,
            { lock },
            { delay, job -> timerFree.also { if (it) jobs.addLast(delay to job) } },
            { states += it },
            { autos += it },
        )

        /** Runs the timer that fires first. */
        fun fire() = jobs.removeFirst().second.run()

        fun fireAll(limit: Int = 200) {
            var left = limit
            while (jobs.isNotEmpty() && left-- > 0) fire()
        }

        fun lastState() = states.last()

        fun lastAuto() = autos.last()

        /** The calls since [mark]. */
        fun callsSince(mark: Int) = notifications.calls.drop(mark)
    }

    @Test
    fun api36ShowReadsInThePluginsOrder() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        assertEquals(
            listOf(
                "ensureChannel", "active", "areEnabled", "channelIsOff", "post(1)",
                "canPostPromoted",
            ),
            rig.notifications.calls,
        )
        assertEquals(listOf("starting"), rig.states)
        assertEquals(listOf(1_000L), rig.jobs.map { it.first })
    }

    @Test
    fun theAnswerLandsAfterTheInterval() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        assertEquals("shown, promotion requested", rig.lastState())
    }

    @Test
    fun api35ShowNeverAsksForPromotion() {
        val rig = Rig(35)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        assertEquals(
            listOf("ensureChannel", "active", "areEnabled", "channelIsOff", "post(1)"),
            rig.notifications.calls,
        )
        rig.fire()
        assertEquals("shown, promotion unsupported", rig.lastState())
    }

    @Test
    fun aPromotedCopyNeedsNoPromotionRead() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        rig.notifications.held = mutableListOf(ActiveLive(1, promoted = true))
        val mark = rig.notifications.calls.size
        rig.flow.advance(LockChoice.HIDDEN)
        assertEquals(
            listOf("ensureChannel", "active", "areEnabled", "channelIsOff", "post(1)"),
            rig.callsSince(mark),
        )
        rig.fire()
        assertEquals("shown, promoted", rig.lastState())
    }

    @Test
    fun aRefusedShowStillReadsPromotion() {
        val rig = Rig(36)
        rig.notifications.enabled = false
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        assertEquals(
            listOf("ensureChannel", "active", "areEnabled", "canPostPromoted"),
            rig.notifications.calls,
        )
        rig.fire()
        assertEquals("refused: notifications off", rig.lastState())
        assertTrue(rig.notifications.posted.isEmpty())
    }

    @Test
    fun channelOffIsRefusedAfterTheSameReads() {
        val rig = Rig(36)
        rig.notifications.channelOff = true
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        assertEquals(
            listOf("ensureChannel", "active", "areEnabled", "channelIsOff", "canPostPromoted"),
            rig.notifications.calls,
        )
        rig.fire()
        assertEquals("refused: channel off", rig.lastState())
    }

    @Test
    fun aGoneNotificationIsRemovedAndReadsPromotion() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        rig.notifications.held.clear()
        val mark = rig.notifications.calls.size
        rig.flow.advance(LockChoice.HIDDEN)
        assertEquals(listOf("ensureChannel", "active", "canPostPromoted"), rig.callsSince(mark))
        assertEquals(1, rig.notifications.posted.size)
        rig.fire()
        assertEquals("removed from the shade", rig.lastState())
    }

    @Test
    fun aRemovedLiveUpdateIsNeverPostedAgain() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        rig.notifications.held.clear()
        rig.flow.advance(LockChoice.HIDDEN)
        rig.fire()
        val mark = rig.notifications.calls.size
        rig.flow.advance(LockChoice.HIDDEN)
        rig.flow.advance(LockChoice.HIDDEN)
        assertEquals(emptyList<String>(), rig.callsSince(mark))
        assertEquals(1, rig.notifications.posted.size)
    }

    @Test
    fun firstShowIsNotRemovedWhenNoneHeld() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        assertEquals(1, rig.notifications.posted.size)
    }

    @Test
    fun oneShowIsInFlightAtATime() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        repeat(3) { rig.flow.advance(LockChoice.HIDDEN) }
        assertEquals(1, rig.notifications.posted.size)
        assertEquals(1, rig.jobs.size)
    }

    @Test
    fun theAnswerPostsOnlyTheLatestWaitingShow() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        repeat(3) { rig.flow.advance(LockChoice.HIDDEN) }
        rig.fire()
        assertEquals(2, rig.notifications.posted.size)
        assertEquals("30%", rig.notifications.posted.last().chipText)
        assertEquals(1, rig.jobs.size)
    }

    @Test
    fun theAnswerOfAnEndedShowIsDropped() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.end()
        val states = rig.states.size
        rig.fire()
        assertEquals(states, rig.states.size)
        assertEquals("ended", rig.lastState())
    }

    @Test
    fun anAnswerAfterEndAllKeepsEnded() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.endAll()
        rig.fire()
        assertEquals("ended", rig.lastState())
    }

    @Test
    fun aCountdownTakesNoStep() {
        val rig = Rig(36)
        rig.flow.start(Sample.COUNTDOWN, LockChoice.HIDDEN)
        rig.fire()
        val mark = rig.notifications.calls.size
        rig.flow.advance(LockChoice.HIDDEN)
        assertEquals(emptyList<String>(), rig.callsSince(mark))
    }

    @Test
    fun theLockChoiceReachesEachPost() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.PUBLIC_TITLE)
        rig.fire()
        rig.flow.advance(LockChoice.SHOWN)
        assertEquals(
            listOf(LiveVisibility.PRIVATE, LiveVisibility.PUBLIC),
            rig.notifications.posted.map { it.visibility },
        )
    }

    @Test
    fun aThrowingPostIsRefusedAsFailed() {
        val rig = Rig(36)
        rig.notifications.failPost = true
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        assertEquals("refused: failed", rig.lastState())
    }

    @Test
    fun withNoTimerTheAnswerLandsAtOnce() {
        val rig = Rig(36)
        rig.timerFree = false
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        assertEquals("shown, promotion requested", rig.lastState())
    }

    @Test
    fun endCancelsTheKnownIdWithNoRead() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        val mark = rig.notifications.calls.size
        rig.flow.end()
        assertEquals(listOf("cancel(1)"), rig.callsSince(mark))
        assertEquals("ended", rig.lastState())
    }

    @Test
    fun endAllCancelsKnownIdWithNoRead() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        val mark = rig.notifications.calls.size
        rig.flow.endAll()
        assertEquals(listOf("cancel(1)"), rig.callsSince(mark))
        assertEquals("ended", rig.lastState())
    }

    @Test
    fun endAllReachesAShowStillInFlight() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.notifications.held.clear()
        rig.flow.endAll()
        assertEquals("cancel(1)", rig.notifications.calls.last())
    }

    @Test
    fun endAllLeavesNothingForALaterCancel() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.endAll()
        val mark = rig.notifications.calls.size
        rig.flow.end()
        rig.flow.endAll()
        rig.flow.close()
        assertEquals(emptyList<String>(), rig.callsSince(mark))
    }

    @Test
    fun anEndedLiveUpdateTakesNoMoreShows() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.endAll()
        val mark = rig.notifications.calls.size
        rig.flow.advance(LockChoice.HIDDEN)
        assertEquals(emptyList<String>(), rig.callsSince(mark))
    }

    @Test
    fun closeCancelsTheKnownIdWithNoRead() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        val mark = rig.notifications.calls.size
        rig.flow.close()
        rig.flow.close()
        assertEquals(listOf("cancel(1)"), rig.callsSince(mark))
    }

    @Test
    fun closeBeforeAnyShowCancelsNothing() {
        val rig = Rig(36)
        rig.flow.close()
        assertEquals(emptyList<String>(), rig.notifications.calls)
    }

    @Test
    fun aCloseDuringAPostCancelsAfterIt() {
        val rig = Rig(36)
        rig.notifications.onPost = { rig.flow.close() }
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        val calls = rig.notifications.calls
        assertEquals("cancel(1)", calls[calls.indexOf("post(1)") + 1])
        assertEquals(2, calls.count { it == "cancel(1)" })
        assertTrue(rig.notifications.held.isEmpty())
    }

    @Test
    fun aNewStartCancelsTheOldLiveUpdate() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        val mark = rig.notifications.calls.size
        rig.flow.start(Sample.JOURNEY, LockChoice.HIDDEN)
        assertEquals("cancel(1)", rig.callsSince(mark).first())
        assertEquals("post(2)", rig.callsSince(mark).first { it.startsWith("post") })
    }

    @Test
    fun aRefusedStartEndsTheOldLiveUpdate() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        val mark = rig.notifications.calls.size
        rig.flow.refuse("refused: notifications off")
        assertEquals(listOf("cancel(1)"), rig.callsSince(mark))
        assertEquals("refused: notifications off", rig.lastState())
    }

    @Test
    fun autoStopsAtOnceOnEnd() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.startAuto()
        rig.flow.end()
        assertFalse(rig.lastAuto())
        val mark = rig.notifications.calls.size
        rig.fireAll()
        assertEquals(emptyList<String>(), rig.callsSince(mark))
    }

    @Test
    fun autoStopsAtOnceOnEndAll() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.startAuto()
        rig.flow.endAll()
        assertFalse(rig.lastAuto())
        val mark = rig.notifications.calls.size
        rig.fireAll()
        assertEquals(emptyList<String>(), rig.callsSince(mark))
    }

    @Test
    fun autoStopsAtOnceOnARefusedStart() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.startAuto()
        rig.flow.refuse("refused: notifications off")
        assertFalse(rig.lastAuto())
    }

    @Test
    fun autoStopsWhenTheAnswerIsRefused() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        rig.flow.startAuto()
        rig.notifications.enabled = false
        rig.fire()
        assertTrue(rig.autos.isEmpty())
        rig.fire()
        assertEquals("refused: notifications off", rig.lastState())
        assertFalse(rig.lastAuto())
        val mark = rig.notifications.calls.size
        rig.fireAll()
        assertEquals(emptyList<String>(), rig.callsSince(mark))
    }

    @Test
    fun autoStopsWhenTheAnswerIsRemoved() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        rig.flow.startAuto()
        rig.notifications.held.clear()
        rig.fire()
        rig.fire()
        assertEquals("removed from the shade", rig.lastState())
        assertFalse(rig.lastAuto())
    }

    @Test
    fun autoStepsEverySecondUntilTheBarEnds() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.startAuto()
        // 100 steps of 1% schedule more than fireAll's default guard of 200 jobs.
        rig.fireAll(limit = 1_000)
        // The start and 100 steps of 1%.
        assertEquals(101, rig.notifications.posted.size)
        assertEquals("100%", rig.notifications.posted.last().chipText)
        assertFalse(rig.lastAuto())
        assertTrue(rig.jobs.isEmpty())
    }

    @Test
    fun autoTakesTheLockChoiceOfEachStep() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.flow.startAuto()
        rig.lock = LockChoice.SHOWN
        rig.fire()
        rig.fire()
        assertEquals(LiveVisibility.PUBLIC, rig.notifications.posted.last().visibility)
    }

    @Test
    fun autoStaysOffWithNoLiveUpdate() {
        val rig = Rig(36)
        rig.flow.startAuto()
        assertEquals(listOf(false), rig.autos)
        assertTrue(rig.jobs.isEmpty())
    }

    @Test
    fun autoStaysOffForACountdown() {
        val rig = Rig(36)
        rig.flow.start(Sample.COUNTDOWN, LockChoice.HIDDEN)
        rig.flow.startAuto()
        assertEquals(listOf(false), rig.autos)
    }

    @Test
    fun autoStaysOffWhenNoTimerIsFree() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.timerFree = false
        rig.flow.startAuto()
        assertEquals(listOf(false), rig.autos)
    }

    @Test
    fun stoppedRunTakesNoStepWhenTimerFires() {
        val rig = Rig(36)
        rig.flow.start(Sample.PROGRESS, LockChoice.HIDDEN)
        rig.fire()
        rig.flow.startAuto()
        rig.flow.stopAuto()
        val mark = rig.notifications.calls.size
        rig.fireAll()
        assertEquals(emptyList<String>(), rig.callsSince(mark))
    }
}
