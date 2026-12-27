package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.FakeNotificationService
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginTesting
import java.util.Random
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** An end whose `cancel` throws or hangs: no notification is forgotten while it can be there. */
class LiveUpdateEndsTest {
    private companion object {
        /** A hang guard only. */
        const val GUARD_S = 10L
    }

    /** A rig with the live updates 1 to [count] on screen. */
    private fun rig(count: Long = 3): Rig {
        val rig = Rig().attach()
        for (id in 1..count) rig.show(id)
        rig.host.runScheduled()
        return rig
    }

    private fun Rig.show(id: Long) = call(LiveWire.SHOW, showPayload(id))

    private fun Rig.end(id: Long) = call(LiveWire.END, MessageWriter().u32(id).finish())

    private fun Rig.endAll() = call(LiveWire.END_ALL)

    /** The `cancel` of [ids] throws from now on. */
    private fun Rig.failCancelsOf(vararg ids: Int) {
        notifications.duringCancel = { if (it in ids) throw SecurityException("no") }
    }

    private fun Rig.held(): Set<Int> = notifications.held.keys.toSet()

    private fun Rig.assertFailed(call: PluginCall) {
        val failed = listOf<PluginAnswer>(PluginAnswer.Error(-1, "SecurityException"))
        assertEquals(failed, answersOf(call.id))
    }

    private fun Rig.assertEmptyReply(call: PluginCall) {
        val reply = listOf<PluginAnswer>(PluginAnswer.Reply(ByteArray(0)))
        assertEquals(reply, answersOf(call.id))
    }

    @Test
    fun aFailedEndKeepsItsId() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.assertFailed(rig.end(1))
        assertEquals(setOf(1, 2, 3), rig.held())
        rig.failCancelsOf()
        rig.assertEmptyReply(rig.end(1))
        assertEquals(setOf(2, 3), rig.held())
    }

    @Test
    fun aFailedCancelStopsNoOtherEnd() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.assertFailed(rig.endAll())
        assertEquals(setOf(1), rig.held())
        rig.failCancelsOf()
        rig.assertEmptyReply(rig.endAll())
        assertTrue(rig.held().isEmpty())
    }

    @Test
    fun detachCancelsWhatAnEndLeft() {
        val rig = rig()
        rig.failCancelsOf(1, 2)
        rig.end(1)
        rig.endAll()
        assertEquals(setOf(1, 2), rig.held())
        rig.failCancelsOf()
        rig.plugin.onDetach()
        assertTrue(rig.held().isEmpty())
    }

    @Test
    fun aFailedCancelStopsNoOtherAtDetach() {
        val rig = rig()
        rig.failCancelsOf(1)
        assertThrows(SecurityException::class.java) { rig.plugin.onDetach() }
        assertEquals(setOf(1), rig.held())
    }

    /** Runs [end] on its own thread, which hangs in its first `cancel`, and detaches beside it. */
    private fun detachBesideAHung(end: Rig.() -> PluginCall): Rig {
        val rig = rig()
        val isHung = CountDownLatch(1)
        val letGo = CountDownLatch(1)
        val hangs = AtomicBoolean(true)
        val wasLetGo = AtomicBoolean(false)
        rig.notifications.duringCancel = {
            if (hangs.getAndSet(false)) {
                isHung.countDown()
                wasLetGo.set(letGo.await(GUARD_S, TimeUnit.SECONDS))
            }
        }
        val background = thread(name = "plugin-bg") { rig.end() }
        assertTrue("the end runs", isHung.await(GUARD_S, TimeUnit.SECONDS))
        rig.plugin.onDetach()
        val left = rig.held()
        letGo.countDown()
        background.join(TimeUnit.SECONDS.toMillis(GUARD_S))
        assertFalse("the end returns", background.isAlive)
        assertTrue("the detach waits for no hung cancel", wasLetGo.get())
        assertEquals("left beside the hung cancel", emptySet<Int>(), left)
        return rig
    }

    @Test
    fun detachBesideAHungEndAllCancelsAll() {
        val rig = detachBesideAHung { endAll() }
        assertTrue(rig.held().isEmpty())
    }

    @Test
    fun detachBesideAHungEndCancelsAll() {
        val rig = detachBesideAHung { end(1) }
        assertTrue(rig.held().isEmpty())
    }

    @Test
    fun aFailedEndHoldsItsSlotUntilItIsGone() {
        val rig = rig(count = 4)
        rig.failCancelsOf(2)
        rig.end(2)
        val fifth = rig.show(5)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(fifth.id))
        // Its timeout passed.
        rig.notifications.dismiss(2)
        rig.show(5)
        assertEquals(setOf(1, 3, 4, 5), rig.held())
    }

    @Test
    fun anAttachForgetsWhatADetachKept() {
        val rig = rig(count = 4)
        rig.failCancelsOf(1, 2, 3, 4)
        assertThrows(SecurityException::class.java) { rig.plugin.onDetach() }
        rig.attach()
        // A known id that Android does not hold would count as removed by the user.
        for (id in 1L..4L) rig.show(id)
        assertEquals(setOf(1, 2, 3, 4), rig.held())
    }

    /** The system lists a cancelled one until its snooze ends: its slot is free all the same. */
    @Test
    fun aSnoozedOneEnds() {
        val rig = rig(count = 4)
        rig.notifications.service.snooze(2)
        rig.assertEmptyReply(rig.end(2))
        rig.show(5)
        rig.notifications.service.wake(2)
        assertEquals(setOf(1, 3, 4, 5), rig.held())
    }

    /** The client counts a cancel that threw as made, and drops the next through its manager. */
    @Test
    fun anEndAfterManyThatFailedReachesTheService() {
        for (lagMs in listOf(20L, 100)) {
            val service = FakeNotificationService<NotificationPlan>(isThrottled = true, lagMs)
            val rig = Rig(notifications = FakeNotifications(service)).attach()
            rig.show(1)
            rig.failCancelsOf(1)
            repeat(40) { rig.end(1) }
            rig.failCancelsOf()
            rig.assertEmptyReply(rig.end(1))
            service.advance(lagMs)
            assertTrue(rig.held().isEmpty())
        }
    }

    @Test
    fun anEndThatFailedIsMadeAgain() {
        val rig = rig()
        rig.failCancelsOf(1)
        rig.end(1)
        assertEquals(listOf(1_000L), rig.timer.delays)
        rig.timer.runDue()
        assertEquals("still owed", setOf(1, 2, 3), rig.held())
        rig.failCancelsOf()
        rig.timer.runDue()
        assertEquals(setOf(2, 3), rig.held())
        assertTrue(rig.timer.delays.isEmpty())
    }

    @Test
    fun aCancelThatFailedAtTheDetachIsMadeAgain() {
        val rig = rig()
        rig.failCancelsOf(2)
        assertThrows(SecurityException::class.java) { rig.plugin.onDetach() }
        assertEquals(setOf(2), rig.held())
        rig.failCancelsOf()
        rig.timer.runDue()
        assertTrue("with no activity", rig.held().isEmpty())
    }

    @Test
    fun aCancelThatFailedAtTheAttachIsMadeAgain() {
        val rig = Rig()
        rig.notifications.seed(9, NotificationPlan.of(content(), 36))
        rig.failCancelsOf(9)
        rig.attach()
        assertEquals(setOf(9), rig.held())
        rig.failCancelsOf()
        rig.timer.runDue()
        assertTrue(rig.held().isEmpty())
    }

    @Test
    fun aLateRetryLeavesTheNextActivitysShow() {
        val rig = rig()
        rig.failCancelsOf(1)
        assertThrows(SecurityException::class.java) { rig.plugin.onDetach() }
        val next = rig.again()
        rig.failCancelsOf()
        next.show(1)
        rig.timer.runDue()
        assertEquals(setOf(1), rig.held())
    }

    @Test
    fun aPostAfterADetachThatStaysIsMadeAgain() {
        val rig = rig(count = 0)
        rig.notifications.duringPost = { rig.plugin.onDetach() }
        var isLate = false
        rig.notifications.duringCancel = {
            if (isLate) throw SecurityException("no")
            isLate = true
        }
        rig.show(1)
        assertEquals(setOf(1), rig.held())
        rig.failCancelsOf()
        rig.timer.runDue()
        assertTrue(rig.held().isEmpty())
    }

    /** Both number their live updates from 1. */
    @Test
    fun anOldActivitysEndLeavesTheNewOnes() {
        val old = rig(count = 2)
        val next = old.again()
        next.show(1)
        old.plugin.onDetach()
        assertEquals(setOf(1), next.held())
        old.end(1)
        assertEquals(setOf(1), next.held())
        next.plugin.onDetach()
        assertTrue(next.held().isEmpty())
    }

    @Test
    fun anOldActivitysLatePostTakesOnlyItsOwn() {
        val rig = Rig(turnWaitMs = TimeUnit.SECONDS.toMillis(GUARD_S)).attach()
        val new = NotificationPlan.of(content(title = "New"), 36)
        val old = NotificationPlan.of(content(title = "Old"), 36)
        var other: Thread? = null
        val post = { plan: NotificationPlan ->
            { _: Long -> rig.notifications.post(1, plan).let { true } }
        }
        // The old activity ends during its post.
        val isOver = {
            if (rig.notifications.posts.isNotEmpty() && other == null) {
                val newer = thread(name = "newer") {
                    rig.removals.post(1, "new", { false }, post(new)) {}
                }
                val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(GUARD_S)
                val waits = setOf(Thread.State.TIMED_WAITING, Thread.State.TERMINATED)
                while (newer.state !in waits && System.nanoTime() < end) Thread.onSpinWait()
                other = newer
            }
            other != null
        }
        rig.removals.post(1, "old", isOver, post(old)) {}
        other!!.join(TimeUnit.SECONDS.toMillis(GUARD_S))
        assertFalse("the newer one returns", other!!.isAlive)
        rig.timer.runDue()
        assertEquals("New", rig.notifications.held.getValue(1).title)
    }

    @Test
    fun theWaitIsSetBeforeTheFirstTry() {
        val rig = rig()
        var waits = emptyList<Long>()
        rig.notifications.duringCancel = { if (waits.isEmpty()) waits = rig.timer.delays }
        rig.endAll()
        assertEquals("one that hangs has its retry", listOf(1_000L), waits)
        assertTrue("one that holds leaves none", rig.timer.delays.isEmpty())
    }

    /** Random orders over both API levels; after the last end nothing is left. */
    @Test
    fun nothingIsLeftInAnyOrder() {
        for (isThrottled in listOf(false, true)) for (lagMs in listOf(2L, 20, 100)) {
            for (kind in 0..3) for (seed in 1L..300) {
                val name = "throttled=$isThrottled lag=$lagMs kind=$kind seed=$seed"
                val phone = FakeNotifications(FakeNotificationService(isThrottled, lagMs))
                // In the last two a post waits at the gate while the rest goes on.
                val rig = Rig(notifications = phone, isGateInline = kind < 2)
                oneOrder(name, rig, kind % 2 == 1, Random(seed))
            }
        }
    }

    private fun oneOrder(
        name: String,
        first: Rig,
        fails: Boolean,
        random: Random,
    ) {
        var rig = first.attach()
        val service = rig.notifications.service
        if (fails) {
            rig.notifications.duringCancel = {
                if (random.nextInt(4) == 0) throw SecurityException("no")
            }
        }
        repeat(40) {
            val id = random.nextInt(5).toLong()
            if (random.nextInt(3) == 0) rig.gate.run()
            when (random.nextInt(9)) {
                0, 1, 2 -> rig.show(id).also { service.advance(random.nextInt(1_000).toLong()) }
                3 -> rig.end(id)
                4 -> rig.endAll()
                5 -> service.snooze(id.toInt())
                6 -> service.wake(id.toInt())
                7 -> rig.timer.runDue()
                else -> {
                    try {
                        rig.plugin.onDetach()
                    } catch (e: SecurityException) {
                        check(fails)
                    }
                    rig = rig.again()
                }
            }
        }
        rig.failCancelsOf()
        if (random.nextBoolean()) rig.endAll() else rig.plugin.onDetach()
        rig.gate.run()
        rig.timer.runDue()
        service.advance(1_000)
        assertEquals("$name: Android dropped some", 0, service.app.shed)
        (0..4).forEach(service::wake)
        assertEquals(name, emptySet<Int>(), rig.held())
        assertTrue(name, rig.timer.delays.isEmpty())
    }

    @Test
    fun anUnpostedEndThatTheRetryMadeFreesItsSlot() {
        val rig = Rig().attach()
        rig.notifications.postFailure = SecurityException("not allowed")
        for (id in 1L..4L) rig.show(id)
        rig.notifications.postFailure = null
        rig.failCancelsOf(2)
        rig.end(2)
        rig.failCancelsOf()
        rig.timer.runDue()
        rig.show(5)
        assertEquals(setOf(5), rig.held())
    }

    /** The show takes the failed end's place, so its id is in play again and no slot is free. */
    @Test
    fun aShowAfterAFailedEndIsKeptInMind() {
        val rig = rig(count = 4)
        rig.failCancelsOf(2)
        rig.end(2)
        rig.failCancelsOf()
        rig.show(2)
        val fifth = rig.show(5)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(fifth.id))
        rig.assertEmptyReply(rig.endAll())
        assertTrue(rig.held().isEmpty())
    }

    @Test
    fun anEndThatNeverRanIsMadeAtTheDetach() {
        for (method in listOf(LiveWire.END, LiveWire.END_ALL)) {
            val rig = rig()
            val payload =
                if (method == LiveWire.END) MessageWriter().u32(2).finish() else ByteArray(0)
            val call = PluginTesting.forTest(rig.plugin, 99, method, payload) { }
            PluginTesting.unrunForTest(rig.plugin, call)
            rig.plugin.onDetach()
            assertTrue(rig.held().isEmpty())
        }
    }
}
