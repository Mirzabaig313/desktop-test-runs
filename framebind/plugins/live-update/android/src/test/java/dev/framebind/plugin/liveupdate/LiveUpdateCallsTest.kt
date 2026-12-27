package dev.framebind.plugin.liveupdate

import android.content.ActivityNotFoundException
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.PluginAnswer
import dev.framebind.host.plugin.WireVectors.hexBytes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The calls other than a show, the permission and the settings page, and the lifecycle. */
class LiveUpdateCallsTest {
    private fun rig(platformLevel: Int = 36) = Rig(platformLevel).attach()

    private fun Rig.bytes(id: Long) = replyBytes(id).map { it.toInt() and 0xff }

    private fun accessReply(notifications: Boolean, promotion: Int, platformLevel: Long) =
        LiveWire.accessReply(notifications, promotion, platformLevel).map { it.toInt() and 0xff }

    // access.

    @Test
    fun accessSaysWhatTheNotificationsAndPromotionAre() {
        val rig = rig(36)
        val call = rig.call(LiveWire.ACCESS)
        assertEquals(accessReply(true, LiveWire.PROMOTION_ACCESS_ALLOWED, 36), rig.bytes(call.id))
    }

    @Test
    fun accessReportsNotificationsOffAndNotAllowed() {
        val rig = rig(36)
        rig.notifications.enabled = false
        rig.notifications.canPromote = false
        val call = rig.call(LiveWire.ACCESS)
        val expected = accessReply(false, LiveWire.PROMOTION_ACCESS_NOT_ALLOWED, 36)
        assertEquals(expected, rig.bytes(call.id))
    }

    @Test
    fun accessBelowApi36SaysUnsupported() {
        val rig = rig(33)
        val call = rig.call(LiveWire.ACCESS)
        val expected = accessReply(true, LiveWire.PROMOTION_ACCESS_UNSUPPORTED, 33)
        assertEquals(expected, rig.bytes(call.id))
    }

    @Test
    fun accessWithABodyIsABadMessage() {
        val rig = rig()
        val call = rig.call(LiveWire.ACCESS, byteArrayOf(0))
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(call.id))
    }

    // request_notifications.

    @Test
    fun requestNotificationsAsksFromApi33() {
        for (platformLevel in listOf(33, 34, 36)) {
            val rig = rig(platformLevel)
            val call = rig.call(LiveWire.REQUEST_NOTIFICATIONS)
            assertTrue(rig.answers.isEmpty())
            val request = checkNotNull(rig.host.permissionRequests.poll())
            assertEquals("android.permission.POST_NOTIFICATIONS", request.permission)
            assertTrue(rig.host.permissionRequests.isEmpty())
            request.answer(true)
            val promotion =
                if (platformLevel >= 36) {
                    LiveWire.PROMOTION_ACCESS_ALLOWED
                } else {
                    LiveWire.PROMOTION_ACCESS_UNSUPPORTED
                }
            assertEquals(accessReply(true, promotion, platformLevel.toLong()), rig.bytes(call.id))
        }
    }

    @Test
    fun aRefusedPermissionAnswersNotificationsFalse() {
        val rig = rig(34)
        rig.notifications.enabled = false
        val call = rig.call(LiveWire.REQUEST_NOTIFICATIONS)
        checkNotNull(rig.host.permissionRequests.poll()).answer(false)
        val expected = accessReply(false, LiveWire.PROMOTION_ACCESS_UNSUPPORTED, 34)
        assertEquals(expected, rig.bytes(call.id))
    }

    @Test
    fun aGrantWithNotificationsOffIsFalse() {
        val rig = rig(34)
        rig.notifications.enabled = false
        val call = rig.call(LiveWire.REQUEST_NOTIFICATIONS)
        checkNotNull(rig.host.permissionRequests.poll()).answer(true)
        val expected = accessReply(false, LiveWire.PROMOTION_ACCESS_UNSUPPORTED, 34)
        assertEquals(expected, rig.bytes(call.id))
    }

    @Test
    fun requestNotificationsBelowApi33AsksNothing() {
        for (platformLevel in listOf(30, 31, 32)) {
            val rig = rig(platformLevel)
            val call = rig.call(LiveWire.REQUEST_NOTIFICATIONS)
            assertTrue(rig.host.permissionRequests.isEmpty())
            assertEquals(
                accessReply(true, LiveWire.PROMOTION_ACCESS_UNSUPPORTED, platformLevel.toLong()),
                rig.bytes(call.id),
            )
        }
    }

    @Test
    fun requestNotificationsRefusesABody() {
        val rig = rig()
        val call = rig.call(LiveWire.REQUEST_NOTIFICATIONS, byteArrayOf(0, 0))
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(call.id))
        assertTrue(rig.host.permissionRequests.isEmpty())
    }

    // open_promotion_settings.

    @Test
    fun theSettingsPageOpensOnMain() {
        val rig = rig(36)
        val call = rig.call(LiveWire.OPEN_PROMOTION_SETTINGS)
        assertEquals(0, rig.settings.opens)
        assertTrue(rig.answers.isEmpty())
        assertEquals(1, rig.mainThread.pending)
        rig.mainThread.runAll()
        assertEquals(1, rig.settings.opens)
        assertEquals(listOf(1), rig.bytes(call.id))
    }

    @Test
    fun aMissingSettingsPageAnswersFalse() {
        val rig = rig(36)
        rig.settings.action = { throw ActivityNotFoundException() }
        val call = rig.call(LiveWire.OPEN_PROMOTION_SETTINGS)
        rig.mainThread.runAll()
        assertEquals(listOf(0), rig.bytes(call.id))
    }

    @Test
    fun belowApi36NoSettingsPageOpens() {
        val rig = rig(35)
        val call = rig.call(LiveWire.OPEN_PROMOTION_SETTINGS)
        assertEquals(listOf(0), rig.bytes(call.id))
        assertEquals(0, rig.mainThread.pending)
        assertEquals(0, rig.settings.opens)
    }

    @Test
    fun otherSettingsFailuresArePluginErrors() {
        val rig = rig(36)
        rig.settings.action = { throw SecurityException("no") }
        val call = rig.call(LiveWire.OPEN_PROMOTION_SETTINGS)
        rig.mainThread.runAll()
        assertEquals(
            listOf<PluginAnswer>(PluginAnswer.Error(-1, "SecurityException")),
            rig.answersOf(call.id),
        )
    }

    @Test
    fun theSettingsPageIsNotOpenedAfterDetach() {
        val rig = rig(36)
        val call = rig.call(LiveWire.OPEN_PROMOTION_SETTINGS)
        rig.plugin.onDetach()
        rig.mainThread.runAll()
        assertEquals(0, rig.settings.opens)
        assertTrue(rig.answersOf(call.id).isEmpty())
    }

    @Test
    fun openPromotionSettingsRefusesABody() {
        val rig = rig(36)
        val call = rig.call(LiveWire.OPEN_PROMOTION_SETTINGS, byteArrayOf(1))
        assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(call.id))
        assertEquals(0, rig.mainThread.pending)
    }

    // set_channel_name.

    @Test
    fun aChannelNameReachesTheChannel() {
        val rig = rig()
        val call = rig.call(LiveWire.SET_CHANNEL_NAME, MessageWriter().str("Uploads").finish())
        assertEquals(listOf<String?>("Uploads"), rig.notifications.channelCalls)
        assertEquals(listOf<PluginAnswer>(PluginAnswer.Reply(ByteArray(0))), rig.answersOf(call.id))
    }

    @Test
    fun aBadChannelNameChangesNothing() {
        val bad = listOf(
            MessageWriter().str("").finish(),
            MessageWriter().str("a".repeat(97)).finish(),
            MessageWriter().str("a\u202Eb").finish(),
            hexBytes("02000000c080"),
            hexBytes("03000000eda080"),
            MessageWriter().str("Uploads").finish() + byteArrayOf(0),
            ByteArray(0),
        )
        for (payload in bad) {
            val rig = rig()
            val call = rig.call(LiveWire.SET_CHANNEL_NAME, payload)
            assertEquals(listOf<PluginAnswer>(PluginAnswer.BadMessage), rig.answersOf(call.id))
            assertTrue(rig.notifications.channelCalls.isEmpty())
        }
    }

    // The lifecycle.

    @Test
    fun attachRemovesWhatAFormerProcessLeft() {
        val rig = Rig()
        rig.notifications.seed(9, NotificationPlan.of(content(), 36))
        rig.attach()
        assertEquals(listOf(9), rig.notifications.cancelled)
        assertTrue(rig.notifications.held.isEmpty())
    }

    @Test
    fun detachCancelsEveryPostedId() {
        val rig = rig()
        for (id in 1L..3L) rig.call(LiveWire.SHOW, showPayload(id))
        rig.plugin.onDetach()
        assertEquals(setOf(1, 2, 3), rig.notifications.cancelled.toSet())
        assertTrue(rig.notifications.held.isEmpty())
    }

    @Test
    fun detachCancelsNothingWhenNothingWasPosted() {
        val rig = rig()
        rig.plugin.onDetach()
        assertTrue(rig.notifications.cancelled.isEmpty())
    }

    @Test
    fun thePluginDeclaresTheChannelContract() {
        val plugin = rig().plugin
        assertEquals("framebind.live_update", plugin.channel)
        assertFalse(plugin.runsOnMain)
        assertEquals(1, plugin.concurrency)
        assertEquals(1_024, plugin.maxMessage)
        assertTrue(plugin.sensitive)
    }

    @Test
    fun theBuildConstantsMatchTheInstanceValues() {
        val plugin = rig().plugin
        assertEquals("framebind.live_update", LiveUpdatePlugin.CHANNEL)
        assertEquals(1_024, LiveUpdatePlugin.MAX_MESSAGE_BYTES)
        assertTrue(LiveUpdatePlugin.SENSITIVE)
        assertEquals(LiveUpdatePlugin.CHANNEL, plugin.channel)
        assertEquals(LiveUpdatePlugin.MAX_MESSAGE_BYTES, plugin.maxMessage)
        assertEquals(LiveUpdatePlugin.SENSITIVE, plugin.sensitive)
    }
}
