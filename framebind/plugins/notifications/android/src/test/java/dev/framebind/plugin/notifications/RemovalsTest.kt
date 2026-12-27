package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.FakeNotificationService
import dev.framebind.host.plugin.PluginCall
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** `remove` and `clear`: nothing is forgotten while it can be there. */
class RemovalsTest {
    /** The shown ones 1 to 3 and the scheduled ones 3 to 5, with every answer sent. */
    private fun rig(turnWaitMs: Long = 0): Rig {
        val rig = Rig(turnWaitMs = turnWaitMs).attach()
        for (id in 1..3) rig.show(id)
        for (id in 3..5) rig.schedule(id)
        rig.host.runScheduled()
        rig.phone.clearLog()
        return rig
    }

    private fun Rig.assertNothingLeft() {
        assertEquals(emptySet<Int>(), phone.ids())
        assertEquals(emptySet<Int>(), phone.alarmIds())
        assertFalse(notices.isOwed())
    }

    private fun Rig.failCancelsOf(vararg ids: Int) {
        phone.duringCancel = { if (it in ids) throw SecurityException("no") }
    }

    private fun Rig.failAlarmCancelsOf(vararg ids: Int) {
        phone.duringAlarmCancel = { if (it in ids) throw SecurityException("no") }
    }

    /** Runs [work] on a thread that a test waits for with a bound. */
    private fun beside(work: () -> Unit) = thread(name = "plugin-bg", block = work)

    private fun Thread.awaitEnd() {
        join(TimeUnit.SECONDS.toMillis(GUARD_S))
        assertFalse("it returns", isAlive)
    }

    @Test
    fun aRemoveTakesBothOfItsIdOnly() {
        val rig = rig()
        rig.assertEmptyReply(rig.remove(3))
        assertEquals(setOf(1, 2), rig.phone.ids())
        assertEquals(setOf(4, 5), rig.phone.alarmIds())
    }

    @Test
    fun clearCancelsEveryAlarmAndPost() {
        val rig = rig()
        rig.assertEmptyReply(rig.clear())
        rig.assertNothingLeft()
    }

    @Test
    fun clearReachesWhatAnEarlierRunLeft() {
        val before = rig()
        val rig = Rig(before.phone).attach()
        before.phone.seed(0, 23)
        rig.assertEmptyReply(rig.clear())
        rig.assertNothingLeft()
    }

    @Test
    fun aRemoveReachesWhatAnEarlierRunLeft() {
        val before = rig()
        val rig = Rig(before.phone).attach()
        rig.assertEmptyReply(rig.remove(3))
        assertEquals(setOf(1, 2), rig.phone.ids())
        assertEquals(setOf(4, 5), rig.phone.alarmIds())
    }

    @Test
    fun aFailedCancelKeepsItsId() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.assertFailed(rig.remove(1), "SecurityException")
        assertTrue(rig.notices.isOwed())
        rig.failCancelsOf()
        rig.notices.settleOwed()
        assertEquals(setOf(2, 3), rig.phone.ids())
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun aFailedAlarmCancelKeepsItsId() {
        val rig = rig()
        rig.failAlarmCancelsOf(4)
        rig.assertFailed(rig.remove(4), "SecurityException")
        assertTrue(rig.notices.isOwed())
        rig.failAlarmCancelsOf()
        rig.notices.settleOwed()
        assertEquals(setOf(3, 5), rig.phone.alarmIds())
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun aFailedCancelStopsNoOtherRemoval() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.failAlarmCancelsOf(3)
        rig.assertFailed(rig.clear(), "SecurityException")
        assertEquals(setOf(1), rig.phone.ids())
        assertEquals(setOf(3), rig.phone.alarmIds())
        rig.failCancelsOf()
        rig.failAlarmCancelsOf()
        rig.assertEmptyReply(rig.clear())
        rig.assertNothingLeft()
    }

    /** The system lists a cancelled one until its snooze ends, so its list proves nothing. */
    @Test
    fun aClearTakesASnoozedOneToo() {
        val rig = rig()
        rig.phone.service.snooze(2)
        rig.assertEmptyReply(rig.clear())
        assertEquals(setOf(2), rig.phone.held())
        assertFalse(rig.notices.isOwed())
        assertEquals(listOf(0), rig.replyOf(rig.schedule(2)))
        rig.clear()
        rig.phone.service.wake(2)
        rig.assertNothingLeft()
    }

    /**
     * The activity ends while a show is on its way to the service and a clear waits behind it. The
     * detach's cancel comes too early. The client would drop a second one through the same manager,
     * after so many clears, and the list does not have the post yet.
     */
    @Test
    fun aClearReachesAPostTheServiceHasNotSeen() {
        for (lagMs in listOf(0L, 20, 100)) {
            val rig = Rig(FakePhone(FakeNotificationService(isThrottled = true, lagMs))).attach()
            repeat(4) { rig.assertEmptyReply(rig.clear()) }
            rig.phone.duringPost = {
                rig.unrun(NoticeWire.CLEAR)
                rig.plugin.onDetach()
            }
            rig.show(1)
            rig.phone.service.advance(lagMs)
            assertEquals(emptySet<Int>(), rig.phone.ids() + rig.phone.alarmIds())
            // The detach leaves the marks to the retry, which writes them off the main thread.
            rig.timer.runDue()
            rig.assertNothingLeft()
            assertTrue("nothing waits any more", rig.timer.delays.isEmpty())
        }
    }

    @Test
    fun detachFinishesAFailedClear() {
        val rig = rig()
        rig.failCancelsOf(1, 2)
        rig.failAlarmCancelsOf(4)
        rig.clear()
        rig.failCancelsOf()
        rig.failAlarmCancelsOf()
        rig.plugin.onDetach()
        assertTrue(rig.phone.ids().isEmpty() && rig.phone.alarmIds().isEmpty())
    }

    @Test
    fun aFailureAtTheDetachStopsNoOther() {
        val rig = rig()
        rig.failCancelsOf(1, 2)
        rig.failAlarmCancelsOf(4)
        rig.clear()
        rig.failCancelsOf(1)
        assertThrows(SecurityException::class.java) { rig.plugin.onDetach() }
        assertEquals(setOf(1), rig.phone.ids())
        rig.failCancelsOf()
        rig.failAlarmCancelsOf()
        assertEquals("the retry needs no activity", 1, rig.timer.delays.size)
        rig.timer.runDue()
        rig.assertNothingLeft()
        assertTrue(rig.timer.delays.isEmpty())
    }

    @Test
    fun aLaterActivitysShowIsLeftAlone() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.clear()
        assertThrows(SecurityException::class.java) { rig.plugin.onDetach() }
        rig.failCancelsOf()
        val next = rig.again()
        next.show(1, notice("After"))
        rig.timer.runDue()
        assertEquals("After", rig.phone.plan(1).title)
    }

    /**
     * An old activity ends during its [work] on 1, and [newer] runs then until it waits for the
     * turn or has ended.
     */
    private fun besideALateCall(work: Rig.(() -> Boolean) -> Unit, newer: Rig.() -> Unit): Rig {
        val rig = Rig(turnWaitMs = TimeUnit.SECONDS.toMillis(GUARD_S)).attach()
        var isFirst = true
        rig.work {
            val isMade = rig.phone.log.any { it == "post 1" || it == "alarm 1" }
            if (isMade && isFirst) {
                isFirst = false
                val other = beside { rig.newer() }
                val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(GUARD_S)
                val waits = setOf(Thread.State.TIMED_WAITING, Thread.State.TERMINATED)
                while (other.state !in waits && System.nanoTime() < end) Thread.onSpinWait()
                others += other
            }
            isMade
        }
        others.forEach { it.awaitEnd() }
        rig.timer.runDue()
        return rig
    }

    private val others = ArrayList<Thread>()

    @Test
    fun anOldActivitysLateShowTakesOnlyItsOwn() {
        val old = PostPlan.of(notice("Old"))
        val rig = besideALateCall({ isOver -> notices.show(1, old, isOver) { _, _ -> } }) {
            show(1, notice("New"))
        }
        assertEquals("New", rig.phone.plan(1).title)
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun anOldActivitysLateScheduleTakesOnlyItsOwn() {
        val request = NoticeRequests.readSchedule(RequestWriter.schedule(1, 60_000, notice("Old")))
        val plan = PostPlan.of(request.notice)
        val rig = besideALateCall({ isOver ->
            notices.schedule(1, 60_000, plan, request.message, isOver)
        }) { schedule(1, notice("New")) }
        rig.fire(rig.phone.due(1))
        assertEquals("New", rig.phone.plan(1).title)
    }

    @Test
    fun aBrokenMarksFileStopsNoRemoval() {
        val rig = rig()
        rig.phone.disk.isBroken = true
        rig.assertFailed(rig.clear(), "IllegalStateException")
        assertEquals(emptySet<Int>(), rig.phone.ids() + rig.phone.alarmIds())
        assertTrue("the marks still count", rig.notices.isOwed())
        assertEquals(listOf(1_000L), rig.timer.delays)
        rig.phone.disk.isBroken = false
        rig.timer.runDue()
        rig.assertNothingLeft()
        assertEquals(setOf("last"), rig.phone.disk.stored.keys)
    }

    /** A detach beside it finds the debts, although the file is still being read. */
    @Test
    fun theDebtsAreThereBeforeTheMarksAreRead() {
        val rig = rig()
        rig.phone.disk.isBroken = true
        rig.unrun(NoticeWire.CLEAR)
        rig.plugin.onDetach()
        assertEquals(emptySet<Int>(), rig.phone.ids() + rig.phone.alarmIds())
    }

    @Test
    fun aClearThatNeverRanIsMadeAtTheDetach() {
        val rig = rig()
        rig.unrun(NoticeWire.CLEAR)
        assertEquals("noted only", emptyList<String>(), rig.phone.log)
        rig.plugin.onDetach()
        assertEquals(emptySet<Int>(), rig.phone.ids() + rig.phone.alarmIds())
        rig.timer.runDue()
        rig.assertNothingLeft()
    }

    @Test
    fun aRemoveThatNeverRanIsMadeAtTheDetach() {
        val rig = rig()
        rig.unrun(NoticeWire.REMOVE, RequestWriter.remove(3))
        rig.plugin.onDetach()
        assertEquals(setOf(1, 2), rig.phone.ids())
        assertEquals(setOf(4, 5), rig.phone.alarmIds())
    }

    @Test
    fun anythingElseThatNeverRanIsDropped() {
        val rig = rig()
        rig.unrun(NoticeWire.SHOW, RequestWriter.show(9, notice()))
        rig.unrun(NoticeWire.SCHEDULE, RequestWriter.schedule(9, 60_000, notice()))
        rig.unrun(NoticeWire.REMOVE, RequestWriter.remove(24))
        rig.unrun(NoticeWire.REMOVE, ByteArray(3))
        rig.unrun(NoticeWire.CLEAR, ByteArray(1))
        rig.plugin.onDetach()
        assertEquals(emptyList<String>(), rig.phone.log)
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun aFailedRemovalIsMadeAgain() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.failAlarmCancelsOf(4)
        rig.clear()
        assertEquals(listOf(1_000L), rig.timer.delays)
        rig.timer.runDue()
        assertEquals("still owed", listOf(2_000L), rig.timer.delays)
        rig.failCancelsOf()
        rig.failAlarmCancelsOf()
        rig.timer.runDue()
        rig.assertNothingLeft()
        assertTrue("nothing waits any more", rig.timer.delays.isEmpty())
    }

    @Test
    fun theWaitIsSetBeforeTheFirstTry() {
        val rig = rig()
        var waits = emptyList<Long>()
        rig.phone.duringAlarmCancel = { if (waits.isEmpty()) waits = rig.timer.delays }
        rig.clear()
        assertEquals("one that hangs has its retry", listOf(1_000L), waits)
        assertTrue("one that holds leaves none", rig.timer.delays.isEmpty())
    }

    /** Runs [work] beside a detach that finds it hanging, and returns once both have ended. */
    private fun detachBeside(rig: Rig, hang: Hang, work: Rig.() -> PluginCall) {
        val background = beside { rig.work() }
        hang.await()
        rig.plugin.onDetach()
        val left = rig.phone.ids() + rig.phone.alarmIds()
        hang.letGo()
        background.awaitEnd()
        assertEquals("left beside the one that hangs", emptySet<Int>(), left)
    }

    @Test
    fun detachBesideAHungClearFinishesIt() {
        val rig = rig()
        val hang = Hang()
        rig.phone.duringCancel = { hang.pass() }
        detachBeside(rig, hang) { clear() }
        rig.assertNothingLeft()
    }

    @Test
    fun detachBesideAHungAlarmCancelFinishesIt() {
        val rig = rig()
        val hang = Hang()
        rig.phone.duringAlarmCancel = { hang.pass() }
        detachBeside(rig, hang) { clear() }
        rig.assertNothingLeft()
    }

    /** A post or an alarm that [work] makes lands after the detach. */
    private fun landsAfterTheDetach(rig: Rig, hang: Hang, work: Rig.() -> PluginCall) {
        val background = beside { rig.work() }
        hang.await()
        rig.plugin.onDetach()
        hang.letGo()
        background.awaitEnd()
        assertEquals(emptySet<Int>(), rig.phone.ids() + rig.phone.alarmIds())
    }

    @Test
    fun aPostThatOverlapsADetachCleansUp() {
        val rig = Rig().attach()
        val hang = Hang()
        rig.phone.duringPost = { hang.pass() }
        landsAfterTheDetach(rig, hang) { show(1) }
    }

    @Test
    fun anAlarmThatOverlapsADetachCleansUp() {
        val rig = Rig().attach()
        val hang = Hang()
        rig.phone.duringAlarmSet = { hang.pass() }
        landsAfterTheDetach(rig, hang) { schedule(1) }
    }

    @Test
    fun aRetryBesideAHungCancelRemovesTheOthers() {
        val rig = rig()
        val hang = Hang()
        rig.phone.duringAlarmCancel = { hang.pass() }
        val background = beside { rig.clear() }
        hang.await()
        assertThrows(IllegalStateException::class.java) { rig.notices.settleOwed() }
        assertEquals("all but the one that hangs", emptySet<Int>(), rig.phone.ids() - 0)
        assertEquals(emptySet<Int>(), rig.phone.alarmIds())
        hang.letGo()
        background.awaitEnd()
        rig.assertNothingLeft()
    }

    @Test
    fun aLaterTryLeavesWhatWasShownSince() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.clear()
        rig.failCancelsOf()
        rig.show(1, notice("After the clear"))
        assertFalse(rig.notices.isOwed())
        rig.notices.settleOwed()
        assertEquals("After the clear", rig.phone.plan(1).title)
    }

    @Test
    fun aRefusedShowLeavesTheDebt() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.clear()
        rig.failCancelsOf()
        rig.phone.enabled = false
        rig.show(1)
        rig.notices.settleOwed()
        rig.assertNothingLeft()
    }

    @Test
    fun aShowWaitsForARemovalOfItsId() {
        val rig = rig(turnWaitMs = TimeUnit.SECONDS.toMillis(GUARD_S))
        rig.failCancelsOf(1)
        rig.clear()
        val hang = Hang()
        rig.phone.duringCancel = { hang.pass() }
        val retry = beside { rig.notices.settleOwed() }
        hang.await()
        val show = beside { rig.show(1, notice("New")) }
        hang.letGo()
        retry.awaitEnd()
        show.awaitEnd()
        assertEquals("New", rig.phone.plan(1).title)
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun aShowFailsBesideARemovalThatHangs() {
        val rig = rig()
        val hang = Hang()
        rig.phone.duringCancel = { hang.pass() }
        rig.notices.owe(listOf(1))
        val retry = beside { rig.notices.settleOwed() }
        hang.await()
        rig.assertFailed(rig.show(1, notice("New")), "IllegalStateException")
        hang.letGo()
        retry.awaitEnd()
        assertFalse(1 in rig.phone.ids())
    }
}
