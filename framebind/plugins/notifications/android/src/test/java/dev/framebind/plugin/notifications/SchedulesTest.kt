package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.LockScreen
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import dev.framebind.host.plugin.Visibility
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** Scheduled notifications: the alarm, the receiver's part, and an alarm beside a removal. */
class SchedulesTest {
    private fun rig() = Rig().attach()

    @Test
    fun aScheduleSetsOneAlarm() {
        val rig = rig()
        val notice = notice("Backup", place = 4)
        assertEquals(listOf(0), rig.replyOf(rig.schedule(3, notice, afterMs = 90_000)))
        assertEquals(setOf(3), rig.phone.alarmIds())
        assertEquals(90_000L, rig.phone.alarm(3).afterMs)
        assertArrayEquals(RequestWriter.show(3, notice), rig.phone.alarm(3).message)
        assertTrue(rig.phone.ids().isEmpty())
        assertTrue("answered at once", rig.host.scheduledDelays.isEmpty())
    }

    @Test
    fun aScheduleLeavesWhatIsOnScreen() {
        val rig = rig()
        rig.show(3, notice("On screen"))
        rig.schedule(3, notice("Later"))
        assertEquals("On screen", rig.phone.plan(3).title)
        assertEquals(setOf(3), rig.phone.alarmIds())
    }

    @Test
    fun aSecondScheduleReplacesTheFirst() {
        val rig = rig()
        rig.schedule(3, notice("First"))
        val first = rig.phone.alarm(3)
        rig.schedule(3, notice("Second"))
        assertNotEquals(first.mark, rig.phone.alarm(3).mark)
        // The first had fired already, and the system still has it in hand.
        rig.fire(first)
        assertTrue(rig.phone.ids().isEmpty())
        rig.fire(rig.phone.due(3))
        assertEquals("Second", rig.phone.plan(3).title)
    }

    @Test
    fun aShowCancelsTheAlarmOfItsId() {
        val rig = rig()
        rig.schedule(3, notice("Later"))
        rig.schedule(4, notice("Other"))
        val alarm = rig.phone.alarm(3)
        rig.show(3, notice("Now"))
        assertEquals(setOf(4), rig.phone.alarmIds())
        rig.fire(alarm)
        assertEquals("Now", rig.phone.plan(3).title)
    }

    @Test
    fun aShowPostsNothingWhileItsAlarmStays() {
        val rig = rig()
        rig.schedule(3, notice("Later"))
        rig.phone.duringAlarmCancel = { throw SecurityException("no") }
        rig.assertFailed(rig.show(3, notice("Now")), "SecurityException")
        assertTrue(rig.phone.ids().isEmpty())
        rig.fire(rig.phone.due(3))
        assertTrue("its mark is gone", rig.phone.ids().isEmpty())
    }

    @Test
    fun aRefusedScheduleLeavesTheOlderOne() {
        val rig = rig()
        rig.schedule(3, notice("First"))
        rig.phone.enabled = false
        assertEquals(listOf(1), rig.replyOf(rig.schedule(3, notice("Second"))))
        rig.phone.enabled = true
        rig.fire(rig.phone.due(3))
        assertEquals("First", rig.phone.plan(3).title)
    }

    @Test
    fun aScheduleThatFailsShowsNothing() {
        val rig = rig()
        rig.schedule(3, notice("First"))
        val first = rig.phone.alarm(3)
        rig.phone.duringAlarmSet = { throw SecurityException("no") }
        rig.assertFailed(rig.schedule(3, notice("Second")), "SecurityException")
        rig.fire(first)
        assertTrue(rig.phone.ids().isEmpty() && rig.phone.alarmIds().isEmpty())
        assertTrue("its alarm goes with the next try", rig.notices.isOwed())
        rig.notices.settleOwed()
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun aScheduleWithNoMarkOnTheDiskFails() {
        val rig = rig()
        rig.phone.disk.isFull = true
        rig.assertFailed(rig.schedule(3), "IllegalStateException")
        assertTrue(rig.phone.alarmIds().isEmpty())
    }

    @Test
    fun aScheduleFirstMakesTheRemovalItsIdOwes() {
        val rig = rig()
        rig.show(3, notice("Old"))
        rig.phone.duringCancel = { throw SecurityException("no") }
        rig.clear()
        rig.assertFailed(rig.schedule(3, notice("Later")), "SecurityException")
        assertTrue(rig.phone.alarmIds().isEmpty())
        rig.phone.duringCancel = {}
        rig.schedule(3, notice("Later"))
        rig.fire(rig.phone.due(3))
        rig.notices.settleOwed()
        assertEquals("Later", rig.phone.plan(3).title)
    }

    @Test
    fun theCopyOfTheTextsIsZeroFilled() {
        val rig = rig()
        val request = NoticeRequests.readSchedule(RequestWriter.schedule(3, 60_000, notice()))
        rig.fire(FakeAlarm(1, 0, request.message))
        rig.notices.alarmFired(1, request.message) {}
        assertTrue(PluginTesting.isZeroFilled(request.message))
    }

    @Test
    fun anAlarmPostsWithTheScheduledLockMode() {
        val rig = rig()
        rig.schedule(1, notice("Hidden one"))
        rig.schedule(2, notice("Two", lockScreen = LockScreen.UnlessUserHides("Public")))
        rig.schedule(3, notice("Three", lockScreen = LockScreen.Shown, place = 8))
        // The app was closed: another process gets the alarms, with no plugin in it.
        val later = Rig(rig.phone)
        for (id in 1..3) later.fire(rig.phone.due(id))
        assertEquals(Visibility.Secret, rig.phone.plan(1).visibility)
        assertEquals(Visibility.Private, rig.phone.plan(2).visibility)
        assertEquals("Public", rig.phone.plan(2).publicTitle)
        assertEquals(Visibility.Public, rig.phone.plan(3).visibility)
        assertEquals(8L, rig.phone.plan(3).place)
    }

    @Test
    fun anAlarmIsDroppedWhenNotificationsAreOff() {
        val rig = rig()
        rig.schedule(1)
        rig.schedule(2)
        rig.phone.enabled = false
        rig.fire(rig.phone.due(1))
        rig.phone.enabled = true
        rig.phone.offChannels += "framebind.notifications.default"
        rig.fire(rig.phone.due(2))
        assertTrue(rig.phone.ids().isEmpty())
    }

    @Test
    fun aBadMessageOfAnAlarmPostsNothing() {
        val rig = rig()
        rig.schedule(1)
        val mark = rig.phone.alarm(1).mark
        val good = RequestWriter.show(1, notice())
        val bad = listOf(
            ByteArray(0),
            good.copyOf(good.size - 1),
            good + 0,
            good.copyOf().also { it[0] = 2 },
            good.copyOf().also { it[good.size - 1] = 3 },
            RequestWriter.show(24, notice()),
            RequestWriter.show(1, notice(title = "Sync\u202Efinished")),
            RequestWriter.show(1, notice(title = " ")),
            RequestWriter.show(1, notice(text = "x".repeat(193))),
            RequestWriter.show(1, notice(channel = NoticeChannel("a b", "A", Importance.Normal))),
            RequestWriter.schedule(1, 60_000, notice()),
        )
        for (message in bad) rig.notices.alarmFired(mark, message) {}
        assertTrue(rig.phone.ids().isEmpty())
        rig.notices.alarmFired(mark, good) {}
        assertEquals("the last one is right", setOf(1), rig.phone.ids())
    }

    @Test
    fun anAlarmWithAnotherMarkPostsNothing() {
        val rig = rig()
        rig.schedule(1)
        val mark = rig.phone.alarm(1).mark
        for (other in listOf(ScheduleMarks.NO_MARK, mark - 1, mark + 1, -1, Long.MAX_VALUE)) {
            rig.notices.alarmFired(other, RequestWriter.show(1, notice())) {}
        }
        // The right mark of another id.
        rig.notices.alarmFired(mark, RequestWriter.show(2, notice())) {}
        assertTrue(rig.phone.ids().isEmpty())
    }

    @Test
    fun aPostThatAnAlarmCannotMakeIsDropped() {
        val rig = rig()
        rig.schedule(1)
        rig.phone.duringPost = { throw SecurityException("no") }
        rig.fire(rig.phone.due(1))
        rig.phone.duringPost = {}
        rig.show(1)
        assertEquals("its turn is given back", setOf(1), rig.phone.ids())
    }

    @Test
    fun anAlarmInHandShowsNothingAfterAClear() {
        val rig = rig()
        rig.schedule(1)
        val inHand = rig.phone.due(1)
        rig.clear()
        rig.fire(inHand)
        assertTrue(rig.phone.ids().isEmpty())
        // The process that cleared has ended, and the system starts another one for the alarm.
        Rig(rig.phone).fire(inHand)
        assertTrue(rig.phone.ids().isEmpty())
    }

    @Test
    fun aClearIsNotDoneBeforeItsMarksAreOffTheDisk() {
        val rig = rig()
        rig.schedule(1)
        val inHand = rig.phone.due(1)
        rig.phone.disk.isFull = true
        rig.assertFailed(rig.clear(), "IllegalStateException")
        assertTrue(rig.notices.isOwed())
        rig.fire(inHand)
        assertTrue("in this process it counts at once", rig.phone.ids().isEmpty())
        rig.phone.disk.isFull = false
        rig.notices.settleOwed()
        Rig(rig.phone).fire(inHand)
        assertTrue(rig.phone.ids().isEmpty())
    }

    /**
     * The receiver hangs in its post on one thread while [work] runs on another. The receiver goes
     * on once [work] waits for it, or has ended.
     */
    private fun besideAnAlarmsPost(turnWaitMs: Long, work: Rig.() -> Unit): Rig {
        val rig = Rig(turnWaitMs = turnWaitMs).attach()
        rig.schedule(1, notice("Later"))
        val alarm = rig.phone.due(1)
        val hang = Hang()
        rig.phone.duringPost = { hang.pass() }
        val receiver = thread(name = "receiver") { rig.fire(alarm) }
        hang.await()
        val call = thread(name = "plugin-bg") { rig.work() }
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(GUARD_S)
        val waits = setOf(Thread.State.TIMED_WAITING, Thread.State.TERMINATED)
        while (call.state !in waits && System.nanoTime() < end) Thread.onSpinWait()
        hang.letGo()
        for (thread in listOf(receiver, call)) {
            thread.join(TimeUnit.SECONDS.toMillis(GUARD_S))
            assertFalse("${thread.name} returns", thread.isAlive)
        }
        return rig
    }

    @Test
    fun anAlarmBesideAClearLeavesNothing() {
        val rig = besideAnAlarmsPost(TimeUnit.SECONDS.toMillis(GUARD_S)) { clear() }
        assertTrue(rig.phone.ids().isEmpty())
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun anAlarmThatOutlastsAClearLeavesNothing() {
        // The clear does not wait here: it fails, and the receiver removes what it posted.
        var failed: PluginCall? = null
        val rig = besideAnAlarmsPost(turnWaitMs = 0) { failed = clear() }
        rig.assertFailed(failed!!, "IllegalStateException")
        assertTrue(rig.phone.ids().isEmpty())
        rig.notices.settleOwed()
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun aShowBesideAnAlarmComesLast() {
        val rig = besideAnAlarmsPost(TimeUnit.SECONDS.toMillis(GUARD_S)) {
            show(1, notice("Now"))
        }
        assertEquals("Now", rig.phone.plan(1).title)
    }

    @Test
    fun anAlarmTakesNoTurnFromAShow() {
        val rig = rig()
        rig.schedule(1)
        val alarm = rig.phone.alarm(1)
        val hang = Hang()
        rig.phone.duringPost = { hang.pass() }
        val show = thread(name = "plugin-bg") { rig.show(1, notice("Now")) }
        hang.await()
        rig.fire(alarm)
        rig.notices.owe(listOf(1))
        assertThrows(IllegalStateException::class.java) { rig.notices.settleOwed() }
        assertFalse("nobody else is at work on it", "cancel 1" in rig.phone.log)
        hang.letGo()
        show.join(TimeUnit.SECONDS.toMillis(GUARD_S))
        assertFalse("the show returns", show.isAlive)
    }

    @Test
    fun anAlarmDuringAClearPostsNothing() {
        val rig = rig()
        rig.schedule(1)
        val alarm = rig.phone.alarm(1)
        rig.phone.duringAlarmCancel = { rig.fire(alarm) }
        rig.clear()
        assertFalse("post 1" in rig.phone.log)
        assertTrue(rig.phone.ids().isEmpty())
    }

    @Test
    fun anAlarmWaitsForAnUnrelatedTurn() {
        val rig = Rig(turnWaitMs = TimeUnit.SECONDS.toMillis(GUARD_S)).attach()
        rig.schedule(1, notice("Later"))
        val alarm = rig.phone.due(1)
        val hang = Hang()
        // A retry that found nothing to do here, for one.
        val other = thread(name = "other") { rig.removals.inTurn(1) { hang.pass() } }
        hang.await()
        val receiver = thread(name = "receiver") { rig.fire(alarm) }
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(GUARD_S)
        val waits = setOf(Thread.State.TIMED_WAITING, Thread.State.TERMINATED)
        while (receiver.state !in waits && System.nanoTime() < end) Thread.onSpinWait()
        hang.letGo()
        for (thread in listOf(other, receiver)) {
            thread.join(TimeUnit.SECONDS.toMillis(GUARD_S))
            assertFalse("${thread.name} returns", thread.isAlive)
        }
        assertEquals(setOf(1), rig.phone.ids())
    }

    @Test
    fun anAlarmSetByACallThatFailedShowsNothing() {
        val rig = rig()
        rig.phone.afterAlarmSet = { throw SecurityException("no") }
        rig.assertFailed(rig.schedule(1), "SecurityException")
        rig.phone.afterAlarmSet = {}
        rig.fire(rig.phone.due(1))
        assertTrue(rig.phone.ids().isEmpty())
    }

    @Test
    fun aShowOwesItsMarkUntilTheDiskHasIt() {
        val rig = rig()
        rig.schedule(1)
        val inHand = rig.phone.due(1)
        rig.phone.disk.isFull = true
        rig.show(1, notice("Now"))
        assertTrue("a new process would still find it", rig.notices.isOwed())
        rig.phone.disk.isFull = false
        rig.timer.runDue()
        assertFalse(rig.notices.isOwed())
        Rig(rig.phone).fire(inHand)
        assertEquals("Now", rig.phone.plan(1).title)
    }

    @Test
    fun theArrayGivenToTheAlarmIsZeroFilled() {
        val rig = rig()
        rig.schedule(1)
        assertTrue(PluginTesting.isZeroFilled(rig.phone.alarmsMessage!!))
        val systems = rig.phone.alarm(1).message
        assertFalse("the system has its own", PluginTesting.isZeroFilled(systems))
    }

    /** A clear notes what it owes and then reads the marks; an alarm posts between the two. */
    @Test
    fun anAlarmThatPostsAsAClearBeginsIsTaken() {
        val rig = rig()
        rig.schedule(1)
        val alarm = rig.phone.due(1)
        rig.removals.owe(listOf(1))
        rig.fire(alarm)
        assertTrue(rig.phone.ids().isEmpty())
    }

    /** The client drops an update past 5 a second, and one after a clear is none. */
    @Test
    fun manyAlarmsAtOnceAllShowAfterAClear() {
        val rig = rig()
        // Twice, so that the client has updates to count.
        for (id in (0..23) + (0..23)) {
            rig.show(id)
            rig.phone.service.advance(1_250)
        }
        rig.clear()
        for (id in 0..23) rig.schedule(id, notice("Later"))
        for (id in 0..23) rig.fire(rig.phone.due(id))
        assertEquals((0..23).toSet(), rig.phone.ids())
    }
}
