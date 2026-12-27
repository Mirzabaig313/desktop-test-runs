package dev.framebind.plugin.liveupdate

import dev.framebind.host.plugin.FakeNotificationService
import dev.framebind.host.plugin.FakeNotifyingApp
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PostGate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Shows that wait at the app's gate, what overtakes them, and a phone with no room for more. */
class LiveGateTest {
    /** A rig with the live updates 1 to [count] on screen, whose next post waits. */
    private fun busy(count: Long = 1): Rig {
        val rig = Rig(isGateInline = false).attach()
        for (id in 1..count) rig.show(id)
        rig.gate.fill()
        rig.host.runScheduled()
        return rig
    }

    private fun Rig.show(id: Long, title: String = "Uploading", countdownMs: Long? = null) =
        call(LiveWire.SHOW, showPayload(id, content(title, countdownMs = countdownMs)))

    private fun Rig.end(id: Long) = call(LiveWire.END, MessageWriter().u32(id).finish())

    private fun Rig.title(id: Int) = notifications.held.getValue(id).title

    @Test
    fun aShowThatWaitsIsAnsweredAfterItsPost() {
        val rig = busy()
        val call = rig.show(1, "New")
        assertEquals("Uploading", rig.title(1))
        assertTrue("no answer before the post", rig.host.scheduledDelays.isEmpty())
        rig.gate.run()
        assertEquals("New", rig.title(1))
        assertEquals(listOf(1_000L), rig.host.scheduledDelays)
        rig.host.runScheduled()
        assertEquals(LiveWire.OUTCOME_SHOWN, rig.replyBytes(call.id)[0].toInt())
    }

    /** On the gate's thread what is thrown would end the app. */
    @Test
    fun aFullScheduleThrowsNothingAtTheGate() {
        val rig = Rig(scheduleLimit = 0, isGateInline = false).attach()
        rig.gate.fill()
        val call = rig.show(1)
        rig.gate.run()
        assertEquals(LiveWire.OUTCOME_SHOWN, rig.replyBytes(call.id)[0].toInt())
    }

    @Test
    fun anEndOvertakesAShow() {
        for (method in listOf(LiveWire.END, LiveWire.END_ALL)) {
            val rig = busy()
            val shows = listOf(rig.show(1, "New"), rig.show(2))
            val end = if (method == LiveWire.END) {
                rig.end(1)
                rig.end(2)
            } else {
                rig.call(method)
            }
            val done = listOf<PluginAnswer>(PluginAnswer.Reply(ByteArray(0)))
            assertEquals("it waits for no post", done, rig.answersOf(end.id))
            rig.gate.run()
            assertTrue(rig.notifications.held.isEmpty())
            assertEquals(1, rig.notifications.posts.size)
            rig.host.runScheduled()
            for (show in shows) {
                assertEquals(LiveWire.OUTCOME_REMOVED, rig.replyBytes(show.id)[0].toInt())
            }
        }
    }

    @Test
    fun aDetachDropsWhatWaits() {
        val rig = busy()
        rig.show(1, "New")
        rig.show(2)
        rig.plugin.onDetach()
        rig.gate.run()
        assertTrue(rig.notifications.held.isEmpty())
        assertEquals(1, rig.notifications.posts.size)
    }

    /** Both activities number their live updates from the start. */
    @Test
    fun anOldActivitysEndLeavesANewersShow() {
        val old = busy()
        val next = old.again()
        next.show(1, "New")
        old.plugin.onDetach()
        next.gate.run()
        assertEquals("New", next.title(1))
        next.host.runScheduled()
        next.plugin.onDetach()
        assertTrue(next.notifications.held.isEmpty())
    }

    @Test
    fun anOldActivitysLateShowTakesNoOwnership() {
        val rig = Rig().attach()
        rig.show(1, "New")
        rig.removals.post(1, "old", { true }, { error("not posted") }) {}
        rig.plugin.onDetach()
        assertTrue("the end of its owner takes it", rig.notifications.held.isEmpty())
    }

    @Test
    fun oneDismissedDuringTheWaitStaysAway() {
        val rig = busy()
        val call = rig.show(1, "New")
        rig.notifications.dismiss(1)
        rig.gate.run()
        assertTrue(rig.notifications.held.isEmpty())
        rig.host.runScheduled()
        assertEquals(LiveWire.OUTCOME_REMOVED, rig.replyBytes(call.id)[0].toInt())
    }

    @Test
    fun aCountdownIsNotLateByItsWait() {
        val rig = busy()
        rig.show(1, countdownMs = 60_000)
        rig.gate.run()
        val left = rig.notifications.held.getValue(1).countdownMs
        assertEquals(60_000 - PostGate.MIN_GAP_MS, left)
        assertEquals(0L, NotificationPlan.of(content(countdownMs = 100), 36, 250).countdownMs)
    }

    /** Android 11 has 25 of an app, whoever posted them. */
    @Test
    fun withoutRoomANewOneFails() {
        val app = FakeNotifyingApp(maxShown = 2)
        val phone = FakeNotifications(FakeNotificationService(app = app))
        val rig = Rig(notifications = phone).attach()
        FakeNotificationService<String>(app = app).seed(1, "a notification")
        rig.show(1)
        val second = rig.show(2)
        val failed = listOf<PluginAnswer>(PluginAnswer.Error(-1, "NoRoomException"))
        assertEquals(failed, rig.answersOf(second.id))
        rig.show(1, "New")
        assertEquals("one that is there still changes", "New", rig.title(1))
        assertEquals("nothing was given to Android in vain", 0, app.shed)
        // Rust ends what failed, and the id is free again.
        rig.end(2)
        rig.end(1)
        rig.show(3)
        assertEquals(setOf(3), rig.notifications.held.keys)
    }
}
