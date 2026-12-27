package dev.framebind.plugin.notifications

import android.content.ActivityNotFoundException
import dev.framebind.host.plugin.PermissionState
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.PluginTesting
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The calls: what a show posts and when it is answered, access, the settings, the abilities. */
class NoticeCallsTest {
    private val post = "android.permission.POST_NOTIFICATIONS"

    @Test
    fun aShowPostsAndAnswersAfterTheInterval() {
        val rig = Rig().attach()
        val call = rig.show(3, notice("Backup done", "Three files", place = 7))
        assertEquals("Backup done", rig.phone.plan(3).title)
        assertEquals("Three files", rig.phone.plan(3).text)
        assertEquals(7L, rig.phone.plan(3).place)
        assertTrue("answered too soon", rig.answersOf(call.id).isEmpty())
        assertEquals(listOf(1_250L), rig.host.scheduledDelays)
        rig.host.runScheduled()
        assertEquals(listOf(0), rig.replyOf(call))
    }

    @Test
    fun aShowReplacesWhatItsIdHas() {
        val rig = Rig().attach()
        rig.show(3, notice("Old"))
        rig.show(3, notice("New"))
        rig.show(4, notice("Other"))
        assertEquals(setOf(3, 4), rig.phone.ids())
        assertEquals("New", rig.phone.plan(3).title)
    }

    @Test
    fun theChannelIsMadeBeforeThePost() {
        val rig = Rig().attach()
        rig.show(0, notice(channel = NoticeChannel("sync", "Sync", Importance.Silent)))
        val wanted = listOf("cancel alarm 0", "channel framebind.notifications.sync", "post 0")
        assertEquals(wanted, rig.phone.log)
    }

    @Test
    fun notificationsOffIsAnswered() {
        val rig = Rig().attach()
        rig.phone.enabled = false
        assertEquals(listOf(1), rig.replyOf(rig.show(0)))
        assertEquals(listOf(1), rig.replyOf(rig.schedule(1)))
        assertTrue(rig.phone.ids().isEmpty() && rig.phone.alarmIds().isEmpty())
    }

    @Test
    fun aChannelTurnedOffIsAnswered() {
        val rig = Rig().attach()
        rig.phone.offChannels += "framebind.notifications.default"
        assertEquals(listOf(2), rig.replyOf(rig.show(0)))
        assertEquals(listOf(2), rig.replyOf(rig.schedule(1)))
        assertTrue(rig.phone.ids().isEmpty() && rig.phone.alarmIds().isEmpty())
    }

    @Test
    fun thePayloadIsZeroFilledBeforeThePost() {
        val rig = Rig().attach()
        val payload = RequestWriter.show(1, notice("Backup"))
        var wasWiped = false
        rig.phone.duringPost = { wasWiped = PluginTesting.isZeroFilled(payload) }
        rig.call(NoticeWire.SHOW, payload)
        assertTrue(wasWiped)
        val bad = RequestWriter.show(24, notice("Backup"))
        rig.call(NoticeWire.SHOW, bad)
        assertTrue(PluginTesting.isZeroFilled(bad))
    }

    @Test
    fun aPostThatThrowsFailsAndKeepsTheOldOne() {
        val rig = Rig().attach()
        rig.show(1, notice("Old"))
        rig.phone.duringPost = { throw SecurityException("the title") }
        rig.assertFailed(rig.show(1, notice("New")), "SecurityException")
        assertEquals("Old", rig.phone.plan(1).title)
        rig.phone.duringPost = {}
        rig.show(1, notice("New"))
        assertEquals("New", rig.phone.plan(1).title)
    }

    @Test
    fun anUnknownMethodIsSaid() {
        val rig = Rig().attach()
        for (method in listOf(0, 9, -1)) {
            val call = rig.call(method)
            assertEquals(listOf<PluginAnswer>(PluginAnswer.UnknownMethod), rig.answersOf(call.id))
        }
    }

    @Test
    fun accessBelow33ReadsTheSwitch() {
        val rig = Rig(level = 32).attach()
        for (method in listOf(NoticeWire.ACCESS, NoticeWire.REQUEST_ACCESS)) {
            rig.phone.enabled = true
            assertEquals(listOf(PermissionState.GRANTED), rig.replyOf(rig.call(method)))
            rig.phone.enabled = false
            assertEquals(listOf(PermissionState.BLOCKED), rig.replyOf(rig.call(method)))
        }
        assertTrue(rig.host.permissionStateRequests.isEmpty())
    }

    @Test
    fun accessTellsThePermissionFrom33() {
        val rig = Rig(level = 33).attach()
        for (state in listOf(PermissionState.DENIED, PermissionState.NOT_DECLARED)) {
            rig.host.setPermissionState(post, state)
            assertEquals(listOf(state), rig.replyOf(rig.call(NoticeWire.ACCESS)))
        }
        rig.host.setPermissionState(post, PermissionState.GRANTED)
        assertEquals(
            listOf(PermissionState.GRANTED), rig.replyOf(rig.call(NoticeWire.ACCESS)),
        )
        assertTrue("a read asks nobody", rig.host.permissionStateRequests.isEmpty())
    }

    @Test
    fun grantedWithNotificationsOffIsBlocked() {
        val rig = Rig().attach()
        rig.phone.enabled = false
        rig.host.setPermissionState(post, PermissionState.GRANTED)
        assertEquals(
            listOf(PermissionState.BLOCKED), rig.replyOf(rig.call(NoticeWire.ACCESS)),
        )
        val asked = rig.call(NoticeWire.REQUEST_ACCESS)
        rig.host.permissionStateRequests.poll()!!.answer(PermissionState.GRANTED)
        assertEquals(listOf(PermissionState.BLOCKED), rig.replyOf(asked))
    }

    @Test
    fun aRequestWaitsForTheDialog() {
        val rig = Rig(level = 33).attach()
        for (state in 1..4) {
            val asked = rig.call(NoticeWire.REQUEST_ACCESS)
            assertTrue(rig.answersOf(asked.id).isEmpty())
            val request = rig.host.permissionStateRequests.poll()!!
            assertEquals(post, request.permission)
            request.answer(state)
            assertEquals(listOf(state), rig.replyOf(asked))
        }
    }

    @Test
    fun theSettingsPageOpensOnTheMainThread() {
        val rig = Rig().attach()
        var opens = 0
        rig.settings = { opens++ }
        val opened = rig.call(NoticeWire.OPEN_SETTINGS)
        assertEquals(0, opens)
        rig.mainThread.removeAt(0).run()
        assertEquals(1, opens)
        assertEquals(listOf(1), rig.replyOf(opened))
    }

    @Test
    fun aMissingOrFailingPageIsSaid() {
        val rig = Rig().attach()
        rig.settings = { throw ActivityNotFoundException() }
        val missing = rig.call(NoticeWire.OPEN_SETTINGS)
        rig.mainThread.removeAt(0).run()
        assertEquals(listOf(0), rig.replyOf(missing))
        rig.settings = { throw SecurityException("a name") }
        val failed = rig.call(NoticeWire.OPEN_SETTINGS)
        rig.mainThread.removeAt(0).run()
        rig.assertFailed(failed, "SecurityException")
    }

    @Test
    fun noPageOpensAfterTheDetach() {
        val rig = Rig().attach()
        var opens = 0
        rig.settings = { opens++ }
        rig.call(NoticeWire.OPEN_SETTINGS)
        rig.plugin.onDetach()
        rig.mainThread.removeAt(0).run()
        assertEquals(0, opens)
    }

    @Test
    fun theAbilitiesFollowTheLevel() {
        val asks = Rig(level = 33).attach()
        assertEquals(listOf(1, 1, 1, 1, 1, 1), asks.replyOf(asks.call(NoticeWire.ABILITIES)))
        val none = Rig(level = 32).attach()
        assertEquals(listOf(1, 1, 1, 1, 1, 0), none.replyOf(none.call(NoticeWire.ABILITIES)))
    }

    @Test
    fun attachAndDetachRemoveNothing() {
        val rig = Rig()
        rig.phone.seed(5)
        rig.attach()
        rig.show(1)
        rig.schedule(2)
        rig.phone.clearLog()
        rig.plugin.onDetach()
        rig.again()
        Rig(rig.phone).attach()
        assertEquals(emptyList<String>(), rig.phone.log)
        assertEquals(setOf(1, 5), rig.phone.ids())
        assertEquals(setOf(2), rig.phone.alarmIds())
    }

    @Test
    fun aCallBeforeTheAttachFails() {
        val rig = Rig()
        val call = rig.clear()
        val failed = listOf<PluginAnswer>(PluginAnswer.Error(-1, "detached"))
        assertEquals(failed, rig.answersOf(call.id))
    }

    @Test
    fun thePluginDeclaresTheChannelContract() {
        val plugin = Rig().plugin
        assertEquals("framebind.notifications", plugin.channel)
        assertFalse(plugin.runsOnMain)
        assertEquals("a clear never runs before an older show", 1, plugin.concurrency)
        assertEquals(1_024, plugin.maxMessage)
        assertTrue(plugin.sensitive)
    }

    @Test
    fun theBuildConstantsMatchTheInstanceValues() {
        val plugin = Rig().plugin
        assertEquals(plugin.channel, NotificationsPlugin.CHANNEL)
        assertEquals(plugin.maxMessage, NotificationsPlugin.MAX_MESSAGE_BYTES)
        assertEquals(plugin.sensitive, NotificationsPlugin.SENSITIVE)
    }
}
