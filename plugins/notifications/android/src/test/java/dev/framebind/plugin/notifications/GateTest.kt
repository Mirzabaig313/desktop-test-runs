package dev.framebind.plugin.notifications

import dev.framebind.host.plugin.FakeNotificationService
import dev.framebind.host.plugin.FakeNotifyingApp
import dev.framebind.host.plugin.PostGate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Posts that wait at the app's gate, what overtakes them, and a phone with no room for more. */
class GateTest {
    private fun phone(maxShown: Int = 50, isOld: Boolean = false): FakePhone {
        val app = FakeNotifyingApp(countsWhenPosted = isOld, maxShown = maxShown)
        return FakePhone(FakeNotificationService(app = app))
    }

    /** A rig whose next post waits. */
    private fun busy(phone: FakePhone = phone()): Rig =
        Rig(phone, isGateInline = false).attach().apply { gate.fill() }

    @Test
    fun aShowThatWaitsIsAnsweredAfterItsPost() {
        val rig = busy()
        val call = rig.show(1)
        assertTrue(rig.phone.ids().isEmpty())
        assertTrue("no answer before the post", rig.host.scheduledDelays.isEmpty())
        rig.gate.run()
        assertEquals(setOf(1), rig.phone.ids())
        assertEquals(listOf(1_250L), rig.host.scheduledDelays)
        rig.host.runScheduled()
        assertEquals(listOf(0), rig.replyOf(call))
    }

    @Test
    fun aClearAndARemoveOvertakeAShow() {
        for (method in listOf(Rig::clear, { rig: Rig -> rig.remove(1) })) {
            val rig = busy()
            val show = rig.show(1)
            rig.assertEmptyReply(method(rig))
            rig.gate.run()
            assertFalse("post 1" in rig.phone.log)
            assertFalse(rig.notices.isOwed())
            rig.host.runScheduled()
            assertEquals(1, rig.answersOf(show.id).size)
        }
    }

    @Test
    fun aClearThatNeverRanOvertakesAShow() {
        val rig = busy()
        rig.show(1)
        rig.unrun(NoticeWire.CLEAR)
        rig.gate.run()
        assertFalse("post 1" in rig.phone.log)
    }

    @Test
    fun aScheduleAfterAShowThatWaitsStays() {
        val rig = busy()
        rig.show(1, notice("Now"))
        rig.schedule(1, notice("Later"))
        rig.gate.run()
        assertEquals("Now", rig.phone.plan(1).title)
        rig.fire(rig.phone.due(1))
        rig.gate.run()
        assertEquals("Later", rig.phone.plan(1).title)
    }

    @Test
    fun aDetachDropsWhatWaits() {
        val rig = busy()
        rig.phone.seed(1)
        rig.show(1, notice("Late"))
        rig.plugin.onDetach()
        rig.gate.run()
        assertEquals("what was there stays", "From before", rig.phone.plan(1).title)
        assertFalse(rig.notices.isOwed())
    }

    @Test
    fun anOldActivitysShowTakesNothingNewerAway() {
        val rig = Rig(phone()).attach()
        rig.phone.seed(1)
        rig.schedule(1, notice("Newer"))
        rig.plugin.onDetach()
        rig.show(1, notice("Late"))
        assertEquals("From before", rig.phone.plan(1).title)
        assertEquals(setOf(1), rig.phone.alarmIds())
        rig.fire(rig.phone.due(1))
        assertEquals("Newer", rig.phone.plan(1).title)
    }

    @Test
    fun aRefusalIsReadAtThePost() {
        val rig = busy()
        val call = rig.show(1)
        rig.phone.enabled = false
        rig.gate.run()
        assertEquals(listOf(NoticeWire.OUTCOME_NOTIFICATIONS_OFF), rig.replyOf(call))
        assertTrue("it took no place", rig.host.scheduledDelays.isEmpty())
    }

    @Test
    fun alarmsAtOnceAllShowAndEnd() {
        for (isOld in listOf(false, true)) {
            val rig = Rig(phone(isOld = isOld), isGateInline = false).attach()
            for (id in 0..23) rig.show(id).also { rig.gate.run() }
            for (id in 0..23) rig.schedule(id, notice("Later"))
            var ends = 0
            for (id in 0..23) rig.fire(rig.phone.due(id)) { ends++ }
            rig.gate.run()
            rig.phone.service.advance(1_000)
            val titles = rig.phone.service.onScreen.values.map { it.title }
            assertEquals(List(24) { "Later" }, titles)
            assertEquals(24, ends)
            assertEquals(0, rig.phone.service.app.shed)
        }
    }

    @Test
    fun aClearOvertakesAnAlarmThatWaits() {
        val rig = busy()
        rig.schedule(1)
        var ends = 0
        rig.fire(rig.phone.due(1)) { ends++ }
        rig.assertEmptyReply(rig.clear())
        rig.gate.run()
        assertTrue(rig.phone.ids().isEmpty())
        assertEquals("its broadcast ends", 1, ends)
    }

    @Test
    fun everyAlarmEndsOnce() {
        val rig = Rig(phone()).attach()
        rig.schedule(1)
        rig.schedule(2)
        var ends = 0
        rig.notices.alarmFired(1, byteArrayOf(9)) { ends++ }
        assertEquals("a message that does not read", 1, ends)
        rig.phone.duringPost = { throw SecurityException("no") }
        rig.fire(rig.phone.due(1)) { ends++ }
        assertEquals("a post that throws", 2, ends)
        rig.phone.duringPost = { rig.removals.owe(listOf(2)) }
        rig.phone.duringCancel = { throw SecurityException("no") }
        rig.fire(rig.phone.due(2)) { ends++ }
        assertEquals("a removal that throws", 3, ends)
    }

    @Test
    fun anAlarmEndsWhenTooManyWait() {
        val rig = busy()
        rig.schedule(1)
        repeat(PostGate.MAX_WAITING_POSTS) { rig.show(2) }
        var ends = 0
        rig.fire(rig.phone.due(1)) { ends++ }
        assertEquals(1, ends)
        rig.assertFailed(rig.show(3), "IllegalStateException")
    }

    /** Android 11 has 25 of an app, whoever posted them. */
    @Test
    fun withoutRoomAShowFailsAndSaysSo() {
        val rig = Rig(phone(maxShown = 25)).attach()
        for (id in 0..23) rig.show(id)
        val app = rig.phone.service.app
        FakeNotificationService<String>(app = app).seed(1, "a live update")
        rig.remove(0)
        FakeNotificationService<String>(app = app).seed(1, "the group's summary")
        val before = rig.host.scheduledDelays.size
        val call = rig.show(0, notice("One more"))
        rig.assertFailed(call, "NoRoomException")
        assertEquals("answered at once", before, rig.host.scheduledDelays.size)
        assertEquals("nothing was given to Android", 0, app.shed)
        rig.show(5, notice("In the place of one"))
        assertEquals("In the place of one", rig.phone.plan(5).title)
        rig.remove(5)
        rig.show(0, notice("One more"))
        assertEquals("One more", rig.phone.plan(0).title)
    }

    @Test
    fun withoutRoomAnAlarmIsDropped() {
        val rig = Rig(phone(maxShown = 1)).attach()
        rig.show(0)
        rig.schedule(1)
        var ends = 0
        rig.fire(rig.phone.due(1)) { ends++ }
        assertEquals(setOf(0), rig.phone.ids())
        assertEquals(1, ends)
        assertEquals(0, rig.phone.service.app.shed)
    }
}
